use super::{github_command, Gh, GitHubError};
use reqwest::Url;
use serde_json::Value;
use std::{path::Path, process::Command, time::Duration};

/// A validated pull request URL and the API target it identifies.
pub(super) struct PullRequestUrl(Url);

impl PullRequestUrl {
    pub(super) fn parse(url: &str) -> Result<Self, GitHubError> {
        let url = Url::parse(url).map_err(|_| GitHubError::InvalidUrl)?;
        let segments: Vec<_> = url
            .path_segments()
            .ok_or(GitHubError::InvalidUrl)?
            .collect();
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || segments.len() != 4
            || segments[0].is_empty()
            || segments[1].is_empty()
            || segments[2] != "pull"
            || segments[3].parse::<u64>().unwrap_or(0) == 0
        {
            return Err(GitHubError::InvalidUrl);
        }
        Ok(Self(url))
    }

    pub(super) fn host(&self) -> &str {
        self.0.host_str().expect("validated pull request host")
    }

    fn parts(&self) -> (&str, &str) {
        self.0.path()[1..]
            .rsplit_once("/pull/")
            .expect("validated pull request path")
    }

    pub(super) fn repository(&self) -> &str {
        self.parts().0
    }

    fn number(&self) -> &str {
        self.parts().1
    }

    pub(super) fn endpoint(&self) -> String {
        let (repository, number) = self.parts();
        format!("repos/{repository}/pulls/{number}")
    }

    pub(super) fn api(&self, executable: &(impl Gh + ?Sized), project: &Path) -> Command {
        let mut command = github_command(executable, project);
        command.args(["api", "--hostname", self.host()]);
        command
    }

    pub(super) fn graphql_args(&self, command: &mut Command) {
        let (repository, number) = self.parts();
        let (owner, repo) = repository
            .split_once('/')
            .expect("validated pull request repository");
        command.args([
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("repo={repo}"),
            "-F",
            &format!("number={number}"),
        ]);
    }

    /// Accept a repository move only when GitHub resolves the requested repository
    /// to the returned one. A matching PR number alone cannot establish identity.
    pub(super) fn check<'a>(
        &self,
        executable: &(impl Gh + ?Sized),
        project: &Path,
        returned: Option<&'a str>,
        timeout: Duration,
    ) -> Result<&'a str, GitHubError> {
        let different = || GitHubError::Command("GitHub returned a different pull request".into());
        let returned = returned.ok_or_else(different)?;
        let canonical = PullRequestUrl::parse(returned).map_err(|_| different())?;
        if self.0 == canonical.0 {
            return Ok(returned);
        }
        if self.0.origin() != canonical.0.origin() || self.number() != canonical.number() {
            return Err(different());
        }
        let requested_repository = self.repository();
        let repository_path = format!("/{}", canonical.repository());
        let mut expected = canonical.0;
        expected.set_path(&repository_path);
        let mut command = self.api(executable, project);
        command.args(["--method", "GET", &format!("repos/{requested_repository}")]);
        let output = executable.output(command, timeout)?;
        let repository: Value = serde_json::from_slice(&output)?;
        let confirmed = repository["html_url"]
            .as_str()
            .and_then(|url| Url::parse(url).ok());
        if confirmed.as_ref() != Some(&expected) {
            return Err(different());
        }
        Ok(returned)
    }

    pub(super) fn check_rest_head<'a>(
        &self,
        executable: &(impl Gh + ?Sized),
        project: &Path,
        pr: &'a Value,
        expected: &str,
    ) -> Result<&'a str, GitHubError> {
        self.check_head(
            executable,
            project,
            &pr["html_url"],
            &pr["head"]["sha"],
            expected,
        )
    }

    pub(super) fn check_graphql_head<'a>(
        &self,
        executable: &(impl Gh + ?Sized),
        project: &Path,
        pr: &'a Value,
        expected: &str,
    ) -> Result<&'a str, GitHubError> {
        self.check_head(executable, project, &pr["url"], &pr["headRefOid"], expected)
    }

    fn check_head<'a>(
        &self,
        executable: &(impl Gh + ?Sized),
        project: &Path,
        returned_url: &'a Value,
        head: &Value,
        expected: &str,
    ) -> Result<&'a str, GitHubError> {
        let canonical = self.check(
            executable,
            project,
            returned_url.as_str(),
            Duration::from_secs(10),
        )?;
        if head.as_str() != Some(expected) {
            return Err(GitHubError::Command(
                "The pull request head changed. Refresh the pull request and try again.".into(),
            ));
        }
        Ok(canonical)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_decompose_repository_paths_and_reject_malformed_urls() {
        let target = PullRequestUrl::parse("https://git.example.com/pull/pull/pull/43").unwrap();
        assert_eq!(target.host(), "git.example.com");
        assert_eq!(target.repository(), "pull/pull");
        assert_eq!(target.endpoint(), "repos/pull/pull/pulls/43");
        let mut command = Command::new("gh");
        target.graphql_args(&mut command);
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert_eq!(
            args,
            vec!["-f", "owner=pull", "-f", "repo=pull", "-F", "number=43"]
        );
        for url in [
            "https://git.example.com/pull/repo/pull/43/",
            "https://git.example.com//repo/pull/43",
            "https://git.example.com/pull//pull/43",
            "https://user:secret@git.example.com/pull/repo/pull/43",
            "https://git.example.com/pull/repo/pull/43/checks",
        ] {
            assert!(matches!(
                PullRequestUrl::parse(url),
                Err(GitHubError::InvalidUrl)
            ));
        }
    }
}

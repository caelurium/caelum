use super::{github_command, Gh, GitHubError};
use reqwest::Url;
use serde_json::Value;
use std::{path::Path, process::Command, time::Duration};

pub(super) fn validate_head(head_oid: &str) -> Result<(), GitHubError> {
    if !matches!(head_oid.len(), 40 | 64) || !head_oid.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(GitHubError::InvalidHead);
    }
    Ok(())
}

/// A validated HTTPS target shared by the request and its response checks.
pub(super) struct PullRequestUrl(Url);

impl PullRequestUrl {
    pub(super) fn parse(url: &str) -> Result<Self, GitHubError> {
        let url = Url::parse(url).map_err(|_| GitHubError::InvalidUrl)?;
        let mut path = url.path_segments().ok_or(GitHubError::InvalidUrl)?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || path.next().is_none_or(str::is_empty)
            || path.next().is_none_or(str::is_empty)
            || path.next() != Some("pull")
            || path.next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0) == 0
            || path.next().is_some()
        {
            return Err(GitHubError::InvalidUrl);
        }
        Ok(Self(url))
    }

    pub(super) fn host(&self) -> &str {
        self.0.host_str().expect("validated HTTPS host")
    }

    fn parts(&self) -> (&str, &str) {
        self.0.path()[1..]
            .rsplit_once("/pull/")
            .expect("validated PR path")
    }

    pub(super) fn repository(&self) -> &str {
        self.parts().0
    }

    pub(super) fn endpoint(&self) -> String {
        let (repo, number) = self.parts();
        format!("repos/{repo}/pulls/{number}")
    }

    pub(super) fn api(&self, gh: &(impl Gh + ?Sized), project: &Path) -> Command {
        let mut command = github_command(gh, project);
        command.args(["api", "--hostname", self.host()]);
        command
    }

    pub(super) fn graphql_args(&self, command: &mut Command) {
        let (repository, number) = self.parts();
        let (owner, repo) = repository.split_once('/').expect("validated repository");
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
        gh: &(impl Gh + ?Sized),
        project: &Path,
        returned: Option<&'a str>,
        timeout: Duration,
    ) -> Result<&'a str, GitHubError> {
        let different = || GitHubError::Command("GitHub returned a different pull request".into());
        let returned = returned.ok_or_else(different)?;
        if self.0.as_str() == returned {
            return Ok(returned);
        }
        let canonical = Self::parse(returned).map_err(|_| different())?;
        if self.0 == canonical.0 {
            return Ok(returned);
        }
        if self.0.origin() != canonical.0.origin() || self.parts().1 != canonical.parts().1 {
            return Err(different());
        }
        let repository_path = format!("/{}", canonical.repository());
        let mut repository_url = canonical.0;
        repository_url.set_path(&repository_path);
        let mut command = self.api(gh, project);
        command.args(["--method", "GET", &format!("repos/{}", self.repository())]);
        let output = gh.output(command, timeout)?;
        let repository: Value = serde_json::from_slice(&output)?;
        let confirmed = repository["html_url"]
            .as_str()
            .and_then(|url| Url::parse(url).ok());
        if confirmed.as_ref() != Some(&repository_url) {
            return Err(different());
        }
        Ok(returned)
    }

    pub(super) fn check_head<'a>(
        &self,
        gh: &(impl Gh + ?Sized),
        project: &Path,
        url: Option<&'a str>,
        head: Option<&str>,
        expected: &str,
    ) -> Result<&'a str, GitHubError> {
        let canonical = self.check(gh, project, url, Duration::from_secs(10))?;
        if head != Some(expected) {
            return Err(GitHubError::Command(
                "The pull request head changed. Refresh the pull request and try again.".into(),
            ));
        }
        Ok(canonical)
    }

    pub(super) fn check_graphql_head<'a>(
        &self,
        gh: &(impl Gh + ?Sized),
        project: &Path,
        pr: &'a Value,
        expected: &str,
    ) -> Result<&'a str, GitHubError> {
        self.check_head(
            gh,
            project,
            pr["url"].as_str(),
            pr["headRefOid"].as_str(),
            expected,
        )
    }
}

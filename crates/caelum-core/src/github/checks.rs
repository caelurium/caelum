use super::{gh_executable, github_command, validate_head, Gh, GitHubError, PullRequestUrl};
use caelum_protocol::GitHubCheckLogs;
use reqwest::Url;
use std::{path::Path, time::Duration};

const MAX_LOG_BYTES: usize = 48 * 1024;

pub fn parse_actions_run(details_url: &str) -> Option<(u64, Option<u64>)> {
    let parsed = Url::parse(details_url).ok()?;
    actions_run(&parsed)
}

fn actions_run(parsed: &Url) -> Option<(u64, Option<u64>)> {
    let mut segments = parsed.path_segments()?.peekable();
    loop {
        segments.find(|&part| part == "actions")?;
        if segments.next_if_eq(&"runs").is_some() {
            break;
        }
    }
    let run_id = segments.next()?.parse().ok()?;
    let job_id = segments
        .find(|&part| matches!(part, "job" | "jobs"))
        .and_then(|_| segments.next()?.parse().ok());
    Some((run_id, job_id))
}

pub fn pull_request_check_logs(
    project_path: impl AsRef<Path>,
    url: &str,
    head_oid: &str,
    check_name: &str,
    details_url: &str,
) -> Result<GitHubCheckLogs, GitHubError> {
    check_logs(
        gh_executable(),
        project_path.as_ref(),
        url,
        head_oid,
        check_name,
        details_url,
    )
}

pub(super) fn check_logs(
    executable: &(impl Gh + ?Sized),
    project_path: &Path,
    url: &str,
    head_oid: &str,
    check_name: &str,
    details_url: &str,
) -> Result<GitHubCheckLogs, GitHubError> {
    let pr = PullRequestUrl::parse(url)?;
    validate_head(head_oid)?;
    let parsed_details = Url::parse(details_url).map_err(|_| GitHubError::InvalidUrl)?;
    if parsed_details.host_str() != Some(pr.host()) {
        return Err(GitHubError::Command(
            "Check details URL does not match the pull request host.".into(),
        ));
    }
    let (run_id, job_id) = actions_run(&parsed_details).ok_or_else(|| {
        GitHubError::Command(
            "Failure logs are only available for GitHub Actions workflow runs.".into(),
        )
    })?;
    let project = executable.project(project_path)?;
    let mut command = github_command(executable, project.path());
    command.args([
        "run",
        "view",
        &run_id.to_string(),
        "--repo",
        pr.repository(),
    ]);
    if let Some(job) = job_id {
        command.args(["--job", &job.to_string()]);
    }
    command.arg("--log-failed");
    let output = executable.output(command, Duration::from_secs(20))?;
    let raw = String::from_utf8_lossy(&output);
    let (excerpt, truncated) = tail_utf8(&raw, MAX_LOG_BYTES);
    Ok(GitHubCheckLogs {
        run_id,
        job_id,
        check_name: check_name.to_owned(),
        excerpt,
        truncated,
        url: details_url.to_owned(),
    })
}

fn tail_utf8(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_owned(), false);
    }
    let mut start = text.len() - max_bytes;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    if let Some(newline) = text[start..].find('\n') {
        start += newline + 1;
    }
    (text[start..].to_owned(), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_actions_run_and_job_urls() {
        assert_eq!(
            parse_actions_run("https://github.com/caelurium/caelum/actions/runs/123456/job/7890"),
            Some((123456, Some(7890)))
        );
        assert_eq!(
            parse_actions_run("https://github.com/caelurium/caelum/actions/runs/42"),
            Some((42, None))
        );
        assert_eq!(
            parse_actions_run("https://git.example.com/team/actions/actions/runs/42/jobs/7#step:2"),
            Some((42, Some(7)))
        );
        assert_eq!(parse_actions_run("https://ci.example.com/build/99"), None);
    }

    #[test]
    fn tail_utf8_preserves_utf8_and_line_boundaries() {
        let input = "line-1\nline-2\ncafé-line-3\n";
        let (tail, truncated) = tail_utf8(input, 16);
        assert!(truncated);
        assert_eq!(tail, "café-line-3\n");
    }
}

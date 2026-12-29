pub(super) mod feedback;
pub(super) mod write;

use super::{gh_executable, validate_head, Gh, GitHubError, PullRequestUrl};
use caelum_protocol::{GitHubPullRequestFile, GitHubPullRequestFiles};
use serde::Deserialize;
use std::{path::Path, time::Duration};

pub use feedback::pull_request_feedback;

pub(super) const PAGE_SIZE: usize = 30;
pub(super) const LAST_PAGE: u32 = 100;
const COMMENT_FIELDS: &str = "id body url createdAt author { login }";

pub fn pull_request_files(
    project_path: impl AsRef<Path>,
    url: &str,
    head_oid: &str,
    base_oid: &str,
    page: u32,
) -> Result<GitHubPullRequestFiles, GitHubError> {
    files(
        gh_executable(),
        project_path.as_ref(),
        url,
        head_oid,
        base_oid,
        page,
    )
}

pub(super) fn files(
    gh: &(impl Gh + ?Sized),
    project_path: &Path,
    url: &str,
    head_oid: &str,
    base_oid: &str,
    page: u32,
) -> Result<GitHubPullRequestFiles, GitHubError> {
    validate_head(head_oid)?;
    validate_head(base_oid)?;
    if !(1..=LAST_PAGE).contains(&page) {
        return Err(GitHubError::Command(
            "Invalid pull request files page".into(),
        ));
    }
    let target = PullRequestUrl::parse(url)?;
    let project = gh.project(project_path)?;
    let timeout = Duration::from_secs(10);
    let mut command = target.api(gh, project.path());
    command.args([
        "--method",
        "GET",
        &format!(
            "{}/files?per_page={PAGE_SIZE}&page={page}",
            target.endpoint()
        ),
    ]);
    let files: Vec<GitHubPullRequestFile> = serde_json::from_slice(&gh.output(command, timeout)?)?;
    // The files endpoint is not pinned. Check both commits after fetching the page.
    check_revision(gh, project.path(), &target, head_oid, base_oid, timeout)?;
    Ok(GitHubPullRequestFiles {
        base_oid: base_oid.to_owned(),
        next_page: (files.len() == PAGE_SIZE && page < LAST_PAGE).then_some(page + 1),
        files,
    })
}

// The REST response includes the PR body and two full repository descriptions.
// Only decode the fields needed to verify a page or submit a review.
#[derive(Deserialize)]
struct Revision {
    html_url: Option<String>,
    head: Option<CommitRef>,
    base: Option<CommitRef>,
    state: Option<String>,
}

#[derive(Deserialize)]
struct CommitRef {
    sha: Option<String>,
}

fn check_revision(
    gh: &(impl Gh + ?Sized),
    project: &Path,
    target: &PullRequestUrl,
    head: &str,
    base: &str,
    timeout: Duration,
) -> Result<Revision, GitHubError> {
    let mut command = target.api(gh, project);
    command.args(["--method", "GET", &target.endpoint()]);
    let pr: Revision = serde_json::from_slice(&gh.output(command, timeout)?)?;
    target.check_head(
        gh,
        project,
        pr.html_url.as_deref(),
        pr.head.as_ref().and_then(|r| r.sha.as_deref()),
        head,
    )?;
    check_base(pr.base.as_ref().and_then(|r| r.sha.as_deref()), base)?;
    Ok(pr)
}

fn check_base(value: Option<&str>, base: &str) -> Result<(), GitHubError> {
    if value != Some(base) {
        return Err(GitHubError::Command(
            "The pull request base changed. Refresh the pull request and try again.".into(),
        ));
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "review_tests.rs"]
mod tests;

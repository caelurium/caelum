use super::{gh_executable, github_command, validate_head, Gh, GitHubError, PullRequestUrl};
use caelum_protocol::{
    GitHubMergeMethod, GitHubMergeResult, GitHubPullRequest, GitHubPullRequestDetails,
    GitHubPullRequestSummary,
};
use std::{path::Path, process::Command, time::Duration};

/// Uses gh's existing authentication and repository/remote selection. Network
/// lookups stay separate from local Git status and never open an auth prompt.
pub fn open_pull_request(
    project_path: impl AsRef<Path>,
    branch: &str,
) -> Result<Option<GitHubPullRequest>, GitHubError> {
    query_pull_request(
        gh_executable(),
        project_path,
        branch,
        Duration::from_secs(10),
    )
}

pub(super) fn query_pull_request(
    executable: &(impl Gh + ?Sized),
    project_path: impl AsRef<Path>,
    branch: &str,
    timeout: Duration,
) -> Result<Option<GitHubPullRequest>, GitHubError> {
    let project = executable.project(project_path.as_ref())?;
    if branch.is_empty() {
        return Ok(None);
    }
    let mut command = github_command(executable, project.path());
    command
        .args(["pr", "list", "--state=open", "--limit=2"])
        .arg(format!("--head={branch}"))
        .args([
            "--json",
            "number,title,url,isDraft,baseRefName,headRefName,author,reviewDecision,createdAt,updatedAt,additions,deletions,statusCheckRollup",
        ]);
    let output = executable.output(command, timeout)?;
    #[derive(serde::Deserialize)]
    struct Listing {
        #[serde(flatten)]
        pr: GitHubPullRequest,
        #[serde(flatten)]
        summary: Option<GitHubPullRequestSummary>,
    }
    let requests: Vec<Listing> = serde_json::from_slice(&output)?;
    if requests.len() > 1 {
        return Err(GitHubError::Command(format!("Multiple open pull requests match branch '{branch}'; the session association is ambiguous")));
    }
    Ok(requests.into_iter().next().map(|mut listing| {
        listing.pr.summary = listing.summary;
        listing.pr
    }))
}

pub fn pull_request_details(
    project_path: impl AsRef<Path>,
    url: &str,
) -> Result<GitHubPullRequestDetails, GitHubError> {
    query_details(gh_executable(), project_path, url, Duration::from_secs(10))
}

pub(super) fn query_details(
    executable: &(impl Gh + ?Sized),
    project_path: impl AsRef<Path>,
    url: &str,
    timeout: Duration,
) -> Result<GitHubPullRequestDetails, GitHubError> {
    let target = PullRequestUrl::parse(url)?;
    let project = executable.project(project_path.as_ref())?;
    let mut command = github_command(executable, project.path());
    command.args(["pr", "view", url, "--json", "number,title,url,isDraft,body,state,author,labels,baseRefName,baseRefOid,headRefName,headRefOid,mergeable,mergeStateStatus,additions,deletions,changedFiles,reviewDecision,statusCheckRollup,autoMergeRequest"]);
    let output = executable.output(command, timeout)?;
    let mut details: GitHubPullRequestDetails = serde_json::from_slice(&output)?;
    if details.pull_request.url != url {
        target.check(
            executable,
            project.path(),
            Some(&details.pull_request.url),
            timeout,
        )?;
        url.clone_into(&mut details.pull_request.url);
    }
    Ok(details)
}

fn put_command(
    executable: &(impl Gh + ?Sized),
    project_path: &Path,
    url: &str,
    head_oid: &str,
    action: &str,
) -> Result<Command, GitHubError> {
    let target = PullRequestUrl::parse(url)?;
    validate_head(head_oid)?;
    let project = executable.project(project_path)?;
    let mut command = target.api(executable, project.path());
    command.args([
        "--method",
        "PUT",
        &format!("{}/{action}", target.endpoint()),
    ]);
    Ok(command)
}

pub fn merge_pull_request(
    project_path: impl AsRef<Path>,
    url: &str,
    method: GitHubMergeMethod,
    head_oid: &str,
) -> Result<(), GitHubError> {
    merge_request(
        gh_executable(),
        project_path,
        url,
        method,
        head_oid,
        Duration::from_secs(30),
    )
}

pub(super) fn merge_request(
    executable: &(impl Gh + ?Sized),
    project_path: impl AsRef<Path>,
    url: &str,
    method: GitHubMergeMethod,
    head_oid: &str,
    timeout: Duration,
) -> Result<(), GitHubError> {
    let mut command = put_command(executable, project_path.as_ref(), url, head_oid, "merge")?;
    let method = match method {
        GitHubMergeMethod::Merge => "merge",
        GitHubMergeMethod::Squash => "squash",
        GitHubMergeMethod::Rebase => "rebase",
    };
    command.args([
        "-f",
        &format!("merge_method={method}"),
        "-f",
        &format!("sha={head_oid}"),
    ]);
    let output = executable.output(command, timeout)?;
    let response: GitHubMergeResult = serde_json::from_slice(&output)?;
    if !response.merged {
        return Err(GitHubError::Command(response.message));
    }
    Ok(())
}

pub fn update_pull_request_branch(
    project_path: impl AsRef<Path>,
    url: &str,
    head_oid: &str,
) -> Result<(), GitHubError> {
    update_branch_request(
        gh_executable(),
        project_path,
        url,
        head_oid,
        Duration::from_secs(30),
    )
}

pub(super) fn update_branch_request(
    executable: &(impl Gh + ?Sized),
    project_path: impl AsRef<Path>,
    url: &str,
    head_oid: &str,
    timeout: Duration,
) -> Result<(), GitHubError> {
    let mut command = put_command(
        executable,
        project_path.as_ref(),
        url,
        head_oid,
        "update-branch",
    )?;
    command.args(["-f", &format!("expected_head_sha={head_oid}")]);
    executable.output(command, timeout)?;
    Ok(())
}

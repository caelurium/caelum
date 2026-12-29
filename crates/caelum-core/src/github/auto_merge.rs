use super::{gh_executable, validate_head, Gh, GitHubError, PullRequestUrl};
use caelum_protocol::{GitHubAutoMergeResult, GitHubMergeMethod};
use serde::Deserialize;
use serde_json::Value;
use std::{path::Path, process::Command, time::Duration};

/// `Some(method)` enables auto-merge; `None` disables it.
pub fn set_pull_request_auto_merge(
    project_path: impl AsRef<Path>,
    url: &str,
    head_oid: &str,
    method: Option<GitHubMergeMethod>,
) -> Result<GitHubAutoMergeResult, GitHubError> {
    set_auto_merge(
        gh_executable(),
        project_path.as_ref(),
        url,
        head_oid,
        method,
    )
}

pub(super) fn set_auto_merge(
    executable: &(impl Gh + ?Sized),
    project_path: &Path,
    url: &str,
    head_oid: &str,
    method: Option<GitHubMergeMethod>,
) -> Result<GitHubAutoMergeResult, GitHubError> {
    let target = PullRequestUrl::parse(url)?;
    validate_head(head_oid)?;
    let project = executable.project(project_path)?;
    let command = || {
        let mut command = target.api(executable, project.path());
        command.arg("graphql");
        command
    };
    let mut lookup = command();
    target.graphql_args(&mut lookup);
    lookup.args([
        "-f", "query=query($owner: String!, $repo: String!, $number: Int!) { repository(owner: $owner, name: $repo) { pullRequest(number: $number) { id url headRefOid state isDraft } } }",
    ]);
    let response = graphql(executable, lookup)?;
    let pr = &response["data"]["repository"]["pullRequest"];
    let canonical_url = target.check_graphql_head(executable, project.path(), pr, head_oid)?;
    if pr["state"] != "OPEN" || (method.is_some() && pr["isDraft"] != false) {
        return Err(GitHubError::Command(
            "Auto-merge requires an open pull request ready for review.".into(),
        ));
    }
    let id = pr["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| GitHubError::Command("Missing pull request ID".into()))?;
    let mut mutation = command();
    mutation.args(["-f", &format!("id={id}")]);
    let (operation, variables, input) = if let Some(method) = method {
        let method = match method {
            GitHubMergeMethod::Merge => "MERGE",
            GitHubMergeMethod::Squash => "SQUASH",
            GitHubMergeMethod::Rebase => "REBASE",
        };
        mutation.args([
            "-f",
            &format!("method={method}"),
            "-f",
            &format!("head={head_oid}"),
        ]);
        (
            "enablePullRequestAutoMerge",
            "$id: ID!, $method: PullRequestMergeMethod!, $head: GitObjectID!",
            "pullRequestId: $id, mergeMethod: $method, expectedHeadOid: $head",
        )
    } else {
        (
            "disablePullRequestAutoMerge",
            "$id: ID!",
            "pullRequestId: $id",
        )
    };

    mutation.args(["-f", &format!("query=mutation({variables}) {{ {operation}(input: {{ {input} }}) {{ pullRequest {{ url headRefOid state autoMergeRequest {{ mergeMethod }} }} }} }}")]);
    let response = graphql(executable, mutation)?;
    let pr = &response["data"][operation]["pullRequest"];
    if pr["url"].as_str() != Some(canonical_url) || pr.get("autoMergeRequest").is_none() {
        return Err(GitHubError::Command(
            "GitHub did not confirm the auto-merge change. Refresh the pull request.".into(),
        ));
    }
    let result = GitHubAutoMergeResult::deserialize(pr)?;
    if result.state != "MERGED"
        && (result.state != "OPEN"
            || result
                .auto_merge_request
                .as_ref()
                .map(|request| request.merge_method)
                != method)
    {
        return Err(GitHubError::Command(
            "GitHub did not confirm the auto-merge change. Refresh the pull request.".into(),
        ));
    }
    Ok(result)
}

fn graphql(executable: &(impl Gh + ?Sized), command: Command) -> Result<Value, GitHubError> {
    let output = executable.output(command, Duration::from_secs(30))?;
    let response: Value = serde_json::from_slice(&output)?;
    if let Some(errors) = response
        .get("errors")
        .filter(|errors| errors.as_array().is_none_or(|errors| !errors.is_empty()))
    {
        return Err(GitHubError::Command(format!(
            "Could not change auto-merge: {errors}"
        )));
    }
    Ok(response)
}

#[cfg(all(test, unix))]
#[path = "auto_merge_tests.rs"]
mod tests;

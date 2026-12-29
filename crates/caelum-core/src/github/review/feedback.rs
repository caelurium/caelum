use super::{COMMENT_FIELDS, PAGE_SIZE};
use crate::github::{gh_executable, validate_head, Gh, GitHubError, PullRequestUrl};
use caelum_protocol::{GitHubFeedbackKind, GitHubPullRequestFeedback};
use serde_json::Value;
use std::{path::Path, time::Duration};

const PAGE_INFO: &str = "pageInfo { hasNextPage endCursor }";

pub fn pull_request_feedback(
    project_path: impl AsRef<Path>,
    url: &str,
    head_oid: &str,
    kind: GitHubFeedbackKind,
    cursor: Option<&str>,
    thread_id: Option<&str>,
) -> Result<GitHubPullRequestFeedback, GitHubError> {
    query(
        gh_executable(),
        project_path.as_ref(),
        url,
        head_oid,
        kind,
        cursor,
        thread_id,
    )
}

pub(in crate::github) fn query(
    gh: &(impl Gh + ?Sized),
    project_path: &Path,
    url: &str,
    head_oid: &str,
    kind: GitHubFeedbackKind,
    cursor: Option<&str>,
    thread_id: Option<&str>,
) -> Result<GitHubPullRequestFeedback, GitHubError> {
    validate_head(head_oid)?;
    let target = PullRequestUrl::parse(url)?;
    let project = gh.project(project_path)?;
    let (field, fields) = match kind {
        GitHubFeedbackKind::Discussion | GitHubFeedbackKind::Replies => ("comments", COMMENT_FIELDS.to_owned()),
        GitHubFeedbackKind::Reviews => ("reviews", format!("{COMMENT_FIELDS} state")),
        GitHubFeedbackKind::Threads => ("reviewThreads", format!("id path line startLine originalLine diffSide isResolved isOutdated viewerCanReply viewerCanResolve viewerCanUnresolve context: comments(first: 1) {{ nodes {{ diffHunk }} }} comments(first: {PAGE_SIZE}) {{ nodes {{ {COMMENT_FIELDS} }} {PAGE_INFO} }}")),
    };
    let selection = format!(
        "{field}(first: {PAGE_SIZE}, after: $cursor) {{ nodes {{ {fields} }} {PAGE_INFO} }}"
    );
    let mut command = target.api(gh, project.path());
    command.arg("graphql");
    let replies = kind == GitHubFeedbackKind::Replies;
    let query = if replies {
        let id = thread_id
            .filter(|id| !id.is_empty())
            .ok_or_else(|| GitHubError::Command("Missing review thread ID".into()))?;
        command.args(["-f", &format!("id={id}")]);
        format!("query($id: ID!, $cursor: String) {{ node(id: $id) {{ ... on PullRequestReviewThread {{ pullRequest {{ url headRefOid }} {selection} }} }} }}")
    } else {
        target.graphql_args(&mut command);
        format!("query($owner: String!, $repo: String!, $number: Int!, $cursor: String) {{ repository(owner: $owner, name: $repo) {{ pullRequest(number: $number) {{ url headRefOid {selection} }} }} }}")
    };
    command.args(["-f", &format!("query={query}")]);
    if let Some(cursor) = cursor {
        command.args(["-f", &format!("cursor={cursor}")]);
    }
    let output = gh.output(command, Duration::from_secs(15))?;
    let mut response: Value = serde_json::from_slice(&output)?;
    if let Some(errors) = response
        .get("errors")
        .filter(|errors| errors.as_array().is_some_and(|e| !e.is_empty()))
    {
        return Err(GitHubError::Command(format!(
            "Could not load review feedback: {errors}"
        )));
    }
    let node = response
        .pointer_mut(if replies {
            "/data/node"
        } else {
            "/data/repository/pullRequest"
        })
        .ok_or_else(|| GitHubError::Command("Pull request feedback is unavailable".into()))?;
    let pr = if replies {
        &node["pullRequest"]
    } else {
        &*node
    };
    target.check_graphql_head(gh, project.path(), pr, head_oid)?;
    parse_connection(&mut node[field], kind)
}

fn parse_connection(
    connection: &mut Value,
    kind: GitHubFeedbackKind,
) -> Result<GitHubPullRequestFeedback, GitHubError> {
    let Some(Value::Array(nodes)) = connection.get_mut("nodes") else {
        return Err(GitHubError::Command(
            "Invalid pull request feedback response".into(),
        ));
    };
    let mut nodes = std::mem::take(nodes);
    let cursor = next_cursor(connection)?;
    let (comments, threads) = if kind == GitHubFeedbackKind::Threads {
        // Move comment bodies and hunks into the protocol shape in place. Only
        // the first comment carries the thread's separate diff context.
        for thread in &mut nodes {
            let next = next_cursor(&thread["comments"])?;
            let mut comments = thread["comments"]["nodes"].take();
            if let Some(first) = comments.get_mut(0).and_then(Value::as_object_mut) {
                let hunk = thread
                    .pointer_mut("/context/nodes/0/diffHunk")
                    .map(Value::take)
                    .unwrap_or_default();
                first.insert("diffHunk".into(), hunk);
            }
            thread["comments"] = comments;
            thread["nextCursor"] = next.into();
        }
        (vec![], serde_json::from_value(Value::Array(nodes))?)
    } else {
        (serde_json::from_value(Value::Array(nodes))?, vec![])
    };
    Ok(GitHubPullRequestFeedback {
        comments,
        threads,
        next_cursor: cursor,
    })
}

fn next_cursor(connection: &Value) -> Result<Option<String>, GitHubError> {
    match connection["pageInfo"]["hasNextPage"].as_bool() {
        Some(false) => Ok(None),
        Some(true) => connection["pageInfo"]["endCursor"]
            .as_str()
            .filter(|value| !value.is_empty())
            .map(|value| Some(value.to_owned()))
            .ok_or_else(|| GitHubError::Command("Missing review pagination cursor".into())),
        None => Err(GitHubError::Command(
            "Invalid review pagination response".into(),
        )),
    }
}

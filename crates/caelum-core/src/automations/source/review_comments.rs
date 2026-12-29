use std::path::Path;

use serde_json::Value;
use time::OffsetDateTime;

use super::{
    gh::{oid, positive_id, text, timestamp_ms, Client},
    Occurrence, MAX_PAGES, PAGE_SIZE,
};

const FILTER: &str = "map({id: .id, created_at: .created_at, commit_id: .commit_id, original_commit_id: .original_commit_id, pull_request_url: .pull_request_url, path: .path, user: {login: .user.login}})";

pub(super) fn poll(
    client: &Client,
    project: &Path,
    repository: &str,
    since_ms: i64,
) -> Result<Vec<Occurrence>, String> {
    let mut occurrences = Vec::new();
    let mut previous_oldest = i64::MAX;
    let since = since_parameter(since_ms)
        .map(|since| format!("&since={since}"))
        .unwrap_or_default();
    for page in 1..=MAX_PAGES {
        let endpoint = format!(
            "repos/{repository}/pulls/comments?sort=created&direction=desc&per_page={PAGE_SIZE}&page={page}{since}"
        );
        let comments: Vec<Value> = client.get_json(project, &endpoint, FILTER)?;
        if comments.len() > PAGE_SIZE {
            return Err("GitHub returned an oversized review comment page".into());
        }
        if comments.is_empty() {
            return Ok(occurrences);
        }
        let mut times = Vec::with_capacity(comments.len());
        let mut reached_watermark = false;
        for comment in &comments {
            let at_ms = timestamp_ms(
                comment
                    .get("created_at")
                    .ok_or_else(|| "GitHub returned an incomplete review comment".to_owned())?,
                "review comment creation time",
            )?;
            times.push(at_ms);
            if at_ms <= since_ms {
                reached_watermark = true;
                continue;
            }
            let id = positive_id(
                comment
                    .get("id")
                    .ok_or_else(|| "GitHub returned an incomplete review comment".to_owned())?,
                "review comment ID",
            )?;
            let number = pull_request_number(
                comment
                    .get("pull_request_url")
                    .ok_or_else(|| "GitHub returned an incomplete review comment".to_owned())?,
                repository,
            )?;
            let commit = oid(&comment["commit_id"])
                .or_else(|| oid(&comment["original_commit_id"]))
                .ok_or_else(|| {
                    format!(
                        "GitHub returned an invalid commit for review comment {id} on PR #{number}"
                    )
                })?;
            let login = text(
                comment
                    .pointer("/user/login")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                80,
            );
            let path = text(
                comment
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                160,
            );
            let url = format!("https://github.com/{repository}/pull/{number}");
            let mut context = format!("Review comment on PR #{number}");
            if !login.is_empty() {
                context.push_str(&format!(" by @{login}"));
            }
            if !path.is_empty() {
                context.push_str(&format!(" in {path}"));
            }
            context.push_str(&format!(" ({url})"));
            occurrences.push(Occurrence {
                key: format!("review-comment:{repository}:{id}"),
                at_ms,
                context,
                repository: Some(repository.to_owned()),
                pull_request: Some(number),
                base_oid: Some(commit),
            });
        }
        check_descending(&times, previous_oldest)?;
        previous_oldest = *times.last().expect("non-empty review comment page");
        if reached_watermark || comments.len() < PAGE_SIZE {
            return Ok(occurrences);
        }
    }
    Err(format!(
        "GitHub returned more than {MAX_PAGES} pages of review comments; refusing to return a partial event set"
    ))
}

fn since_parameter(since_ms: i64) -> Option<String> {
    let seconds = since_ms.div_euclid(1_000).checked_sub(1)?;
    let time = OffsetDateTime::from_unix_timestamp(seconds).ok()?;
    (1970..=9999).contains(&time.year()).then(|| {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            time.year(),
            u8::from(time.month()),
            time.day(),
            time.hour(),
            time.minute(),
            time.second()
        )
    })
}

fn check_descending(times: &[i64], previous_oldest: i64) -> Result<(), String> {
    if times.windows(2).any(|pair| pair[0] < pair[1]) {
        return Err("GitHub returned review comments in an unexpected order".into());
    }
    if times
        .first()
        .is_some_and(|newest| *newest > previous_oldest)
    {
        return Err("GitHub returned review comment pages in an unexpected order".into());
    }
    Ok(())
}

fn pull_request_number(value: &Value, repository: &str) -> Result<u64, String> {
    let raw = value
        .as_str()
        .ok_or_else(|| "GitHub returned an invalid review comment pull request".to_owned())?;
    let url = reqwest::Url::parse(raw)
        .map_err(|_| "GitHub returned an invalid review comment pull request".to_owned())?;
    let segments: Vec<_> = url
        .path_segments()
        .ok_or_else(|| "GitHub returned an invalid review comment pull request".to_owned())?
        .collect();
    let matches_repository = segments.len() == 5
        && segments[0] == "repos"
        && format!("{}/{}", segments[1], segments[2]).eq_ignore_ascii_case(repository)
        && segments[3] == "pulls";
    if url.scheme() != "https"
        || url.host_str() != Some("api.github.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches_repository
    {
        return Err("GitHub returned a review comment for another repository".into());
    }
    segments[4]
        .parse::<u64>()
        .ok()
        .filter(|number| *number > 0)
        .ok_or_else(|| "GitHub returned an invalid review comment pull request".into())
}

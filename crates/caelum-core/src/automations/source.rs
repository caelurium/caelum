//! Bounded GitHub event polling for project automations.
//!
//! Polling is complete for the window after the caller's watermark or it fails;
//! callers never receive a silently truncated event set.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use super::Trigger;

mod check_failures;
mod gh;
mod issue_labels;
mod review_comments;
#[cfg(all(test, unix))]
mod tests;

use gh::Client;

const PAGE_SIZE: usize = 100;
const MAX_PAGES: usize = 10;
const MAX_OCCURRENCES: usize = 1_000;

/// A single trigger event, stable across polls, ready for deduplication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Occurrence {
    pub key: String,
    pub at_ms: i64,
    pub context: String,
    pub repository: Option<String>,
    pub pull_request: Option<u64>,
    pub base_oid: Option<String>,
}

/// Polls events newer than `since_ms` for the project's GitHub repository.
///
/// Manual and cron triggers have no external source. Every other trigger either
/// returns its complete successful event set or an error; partial pages,
/// oversized responses and malformed remote data are never dropped.
pub(super) fn poll(
    project: &Path,
    trigger: &Trigger,
    since_ms: i64,
) -> Result<Vec<Occurrence>, String> {
    match trigger {
        Trigger::Manual | Trigger::Cron(_) => return Ok(Vec::new()),
        Trigger::CheckFailure | Trigger::ReviewComment | Trigger::IssueLabeled(_) => {}
    }
    let repository = repository(project)?;
    let client = Client::new(gh_executable());
    query(&client, project, &repository, trigger, since_ms)
}

fn query(
    client: &Client,
    project: &Path,
    repository: &str,
    trigger: &Trigger,
    since_ms: i64,
) -> Result<Vec<Occurrence>, String> {
    let occurrences = match trigger {
        Trigger::CheckFailure => check_failures::poll(client, project, repository, since_ms)?,
        Trigger::ReviewComment => review_comments::poll(client, project, repository, since_ms)?,
        Trigger::IssueLabeled(label) => {
            issue_labels::poll(client, project, repository, label, since_ms)?
        }
        Trigger::Manual | Trigger::Cron(_) => Vec::new(),
    };
    let mut by_key = BTreeMap::new();
    for occurrence in occurrences {
        by_key
            .entry(occurrence.key.clone())
            .and_modify(|current: &mut Occurrence| {
                if occurrence.at_ms > current.at_ms {
                    *current = occurrence.clone();
                }
            })
            .or_insert(occurrence);
    }
    let mut occurrences: Vec<_> = by_key.into_values().collect();
    occurrences.sort_by(|left, right| {
        left.at_ms
            .cmp(&right.at_ms)
            .then_with(|| left.key.cmp(&right.key))
    });
    if occurrences.len() > MAX_OCCURRENCES {
        return Err(format!(
            "GitHub returned more than {MAX_OCCURRENCES} automation events; refusing to return a partial event set"
        ));
    }
    Ok(occurrences)
}

fn check_descending(noun: &str, times: &[i64], previous_oldest: i64) -> Result<(), String> {
    if times.windows(2).any(|pair| pair[0] < pair[1]) {
        return Err(format!("GitHub returned {noun}s in an unexpected order"));
    }
    if times
        .first()
        .is_some_and(|newest| *newest > previous_oldest)
    {
        return Err(format!(
            "GitHub returned {noun} pages in an unexpected order"
        ));
    }
    Ok(())
}

fn repository(project: &Path) -> Result<String, String> {
    let path = project
        .to_str()
        .ok_or_else(|| "The project path is not valid UTF-8".to_owned())?;
    let origin = crate::git::GitClient::new()
        .github_origin(path)
        .map_err(|_| "A GitHub origin is required for project automation events.".to_owned())?;
    validate_repository(&origin)
}

fn validate_repository(slug: &str) -> Result<String, String> {
    let (owner, name) = slug
        .split_once('/')
        .ok_or_else(|| "The project GitHub origin is not an owner/repository".to_owned())?;
    let valid = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part.len() <= 100
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    };
    if !valid(owner) || !valid(name) {
        return Err("The project GitHub origin has an invalid owner/repository".into());
    }
    Ok(format!("{owner}/{name}"))
}

fn gh_executable() -> PathBuf {
    crate::executable::find("gh").unwrap_or_else(|| PathBuf::from("gh"))
}

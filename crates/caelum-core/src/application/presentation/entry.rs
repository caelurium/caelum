//! Canonical entry outcome and elapsed-time helpers.
use super::{entry_visible, Entry, EntryKind};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Running,
    Success,
    Failure,
    Interrupted,
    Neutral,
    Unknown,
}

pub fn outcome(status: &str, complete: bool) -> Outcome {
    let is = |labels: &[&str]| {
        labels
            .iter()
            .any(|label| status.eq_ignore_ascii_case(label))
    };
    if complete && is(&["success", "succeeded", "completed"]) {
        Outcome::Success
    } else if is(&["error", "timed_out", "action_required"])
        || status
            .as_bytes()
            .windows(4)
            .any(|s| s.eq_ignore_ascii_case(b"fail"))
    {
        Outcome::Failure
    } else if is(&["cancelled", "canceled", "interrupted"]) {
        Outcome::Interrupted
    } else if is(&["neutral", "skipped"]) {
        Outcome::Neutral
    } else if !complete
        || is(&[
            "running",
            "inprogress",
            "in_progress",
            "queued",
            "pending",
            "requested",
            "waiting",
        ])
    {
        Outcome::Running
    } else {
        Outcome::Unknown
    }
}

/// Canonical tool outcome shared by transcript cards, turn summaries and work folds.
pub fn entry_outcome(entry: &Entry) -> Outcome {
    entry_result(entry).0
}

pub(super) fn entry_result(entry: &Entry) -> (Outcome, Option<i64>) {
    let failed_exit = entry.metadata["exitCode"]
        .as_i64()
        .or_else(|| entry.metadata["exit"].as_i64())
        .filter(|exit| *exit != 0);
    let state = if failed_exit.is_some()
        || !entry.error.trim().is_empty()
        || entry.metadata["error"]
            .as_str()
            .is_some_and(|error| !error.trim().is_empty())
    {
        Outcome::Failure
    } else {
        outcome(entry.status(), entry.complete())
    };
    (state, failed_exit)
}

pub fn entry_visible_in_mode(entry: &Entry, peaceful: bool) -> bool {
    if peaceful
        && matches!(entry.kind(), EntryKind::Tool | EntryKind::Reasoning)
        && !matches!(
            entry_outcome(entry),
            Outcome::Failure | Outcome::Interrupted
        )
    {
        return false;
    }
    entry_visible(entry)
}

/// Elapsed time from the provider timestamps every tool surface already uses.
pub fn entry_duration(entry: &Entry) -> Option<u64> {
    entry.metadata["durationMs"].as_u64().or_else(|| {
        entry
            .started_at
            .zip(entry.metadata["ended"].as_u64())
            .map(|(start, end)| end.saturating_sub(start))
    })
}

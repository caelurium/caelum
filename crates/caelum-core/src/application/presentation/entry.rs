//! Canonical entry outcome and elapsed-time helpers.
use super::{outcome, Entry, Outcome};

pub(super) fn failed_exit(entry: &Entry) -> Option<i64> {
    entry.metadata["exitCode"]
        .as_i64()
        .or(entry.metadata["exit"].as_i64())
        .filter(|exit| *exit != 0)
}

/// Canonical tool outcome shared by transcript cards, turn summaries and work folds.
pub fn entry_outcome(entry: &Entry) -> Outcome {
    if !entry.error.trim().is_empty()
        || entry.metadata["error"]
            .as_str()
            .is_some_and(|error| !error.trim().is_empty())
        || failed_exit(entry).is_some()
    {
        Outcome::Failure
    } else {
        outcome(entry.status(), entry.complete())
    }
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

/// Display a live timer only while the provider has not completed the call.
pub fn entry_timing(entry: &Entry, now: u64) -> String {
    entry_duration(entry)
        .or_else(|| {
            entry
                .started_at
                .filter(|_| !entry.complete())
                .map(|start| now.saturating_sub(start))
        })
        .map(super::duration)
        .unwrap_or_default()
}

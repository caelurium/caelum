//! Canonical entry outcome and elapsed-time helpers.
use super::{outcome, Entry, Outcome};

/// Canonical tool outcome shared by transcript cards, turn summaries and work folds.
pub fn entry_outcome(entry: &Entry) -> Outcome {
    if !entry.error.trim().is_empty()
        || entry.metadata["error"]
            .as_str()
            .is_some_and(|error| !error.trim().is_empty())
        || entry.metadata["exitCode"]
            .as_i64()
            .or(entry.metadata["exit"].as_i64())
            .is_some_and(|exit| exit != 0)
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

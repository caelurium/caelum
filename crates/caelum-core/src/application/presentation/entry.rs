//! Canonical entry outcome and elapsed-time helpers.
use super::{hide_shell_ids, outcome, tool_diagnostic, tool_label, Entry, Outcome};
use std::borrow::Cow;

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

/// Live tool streams can change independently of the invocation and its timing.
pub struct ToolResult<'a> {
    pub outcome: Outcome,
    pub output: Cow<'a, str>,
    pub error: Cow<'a, str>,
}

impl<'a> ToolResult<'a> {
    pub fn from_entry(entry: &'a Entry) -> Self {
        Self::for_label(entry, tool_label(entry))
    }

    pub(super) fn for_label(entry: &'a Entry, name: &str) -> Self {
        let outcome = entry_outcome(entry);
        let visible = |text: &'a str| {
            if outcome == Outcome::Failure && tool_diagnostic(text) {
                Cow::Borrowed("")
            } else if name == "Run" {
                hide_shell_ids(text)
            } else {
                Cow::Borrowed(text)
            }
        };
        Self {
            outcome,
            output: visible(&entry.output),
            error: visible(&entry.error),
        }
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

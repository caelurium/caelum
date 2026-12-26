//! Provider-owned subagent identity and readable task details.
use serde_json::Value;

use super::{Entry, EntryKind};

pub(super) fn running_entries(entries: &[Entry]) -> impl DoubleEndedIterator<Item = &Entry> {
    entries
        .iter()
        .filter(|entry| entry.name == "subagent" && !entry.complete())
}

pub fn running(entries: &[Entry]) -> usize {
    running_entries(entries)
        .map(|entry| child_id(entry).unwrap_or(&entry.id))
        .collect::<std::collections::HashSet<_>>()
        .len()
}

pub fn count(entries: &[Entry]) -> usize {
    entries
        .iter()
        .filter(|entry| entry.kind() == EntryKind::Tool && entry.name == "subagent")
        .count()
}

pub fn all(entries: &[Entry]) -> impl Iterator<Item = (&Entry, Subagent)> {
    entries
        .iter()
        .filter_map(|entry| Some((entry, Subagent::from_entry(entry)?)))
}

pub struct Subagent {
    pub agent: String,
    pub description: String,
    pub prompt: String,
    pub session_id: Option<String>,
    pub model: Option<String>,
}

impl Subagent {
    pub fn from_entry(entry: &Entry) -> Option<Self> {
        if entry.kind() != EntryKind::Tool || entry.name != "subagent" {
            return None;
        }
        let input: Value = serde_json::from_str(&entry.input).unwrap_or_default();
        Some(Self {
            agent: input["agent"].as_str().unwrap_or("Subagent").into(),
            description: input["description"]
                .as_str()
                .unwrap_or("Delegated task")
                .into(),
            prompt: input["prompt"].as_str().unwrap_or_default().into(),
            session_id: child_id(entry).map(str::to_owned).or_else(|| {
                input["sessionID"]
                    .as_str()
                    .filter(|id| opencode_id(id))
                    .map(str::to_owned)
            }),
            model: input["model"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        })
    }
}

/// The provider's linked child, shared by a launch and any calls joining it.
pub fn child_id(entry: &Entry) -> Option<&str> {
    (entry.kind() == EntryKind::Tool && entry.name == "subagent")
        .then(|| entry.metadata["sessionID"].as_str())
        .flatten()
        .filter(|id| valid_id(id))
}

pub(crate) fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub(super) fn opencode_id(id: &str) -> bool {
    id.starts_with("ses_") && id.len() > 4 && !id.contains('-') && valid_id(id)
}

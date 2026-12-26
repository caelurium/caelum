//! Turning-point helpers shared by transcript rendering and turn-scoped actions.
use super::Entry;
use super::EntryKind;

/// The recorded completion time of a finished entry, never a synthesized one.
pub fn completed_at(entry: &Entry) -> Option<u64> {
    entry.metadata["ended"]
        .as_u64()
        .or_else(|| entry.metadata["outputEndedAt"].as_u64())
        .filter(|at| *at > 0)
}

/// A quiet, honest age for a recorded timestamp.
pub fn relative(at: u64, now: u64) -> String {
    let elapsed = now.saturating_sub(at);
    let minutes = elapsed / 60_000;
    match minutes {
        0 => "now".into(),
        1..=59 => format!("{minutes}m ago"),
        60..=1_439 => format!("{}h ago", minutes / 60),
        1_440..=10_079 => format!("{}d ago", minutes / 1_440),
        10_080..=43_199 => format!("{}w ago", minutes / 10_080),
        43_200..=525_599 => format!("{}mo ago", minutes / 43_200),
        _ => format!("{}y ago", minutes / 525_600),
    }
}

/// The original user prompt for the turn containing `position`.
pub fn turn_start(entries: &[Entry], position: usize) -> Option<usize> {
    let mut start = entries[..position.min(entries.len())]
        .iter()
        .rposition(|entry| entry.kind() == EntryKind::User)?;
    while start > 0 && steering(entries, start) {
        start = entries[..start]
            .iter()
            .rposition(|entry| entry.kind() == EntryKind::User)?;
    }
    Some(start)
}

/// The user entry that opened the turn containing `position`.
pub fn turn_prompt(entries: &[Entry], position: usize) -> Option<&Entry> {
    entries.get(turn_start(entries, position)?)
}

/// Whether a user entry was a follow-up inside an assistant turn rather than a new turn.
///
/// Prefer explicit steering and Codex turn identity. For older histories, require
/// the prompt to fall inside the same recorded output window on both sides.
pub fn steering(entries: &[Entry], position: usize) -> bool {
    let Some(user) = entries
        .get(position)
        .filter(|entry| entry.kind() == EntryKind::User)
    else {
        return false;
    };
    if user.metadata["steering"] == true {
        return true;
    }
    if let Some(turn) = user.metadata["turnId"].as_str() {
        return entries[..position]
            .iter()
            .rev()
            .find(|entry| entry.kind() == EntryKind::User)
            .is_some_and(|previous| previous.metadata["turnId"] == turn);
    }
    let Some(at) = user.started_at else {
        return false;
    };
    let Some(previous) = entries[..position]
        .iter()
        .rev()
        .find(|entry| entry.kind() == EntryKind::Assistant)
    else {
        return false;
    };
    let Some(next) = entries[position + 1..]
        .iter()
        .find(|entry| entry.kind() == EntryKind::Assistant)
    else {
        return false;
    };
    let Some(start) = previous.metadata["outputStartedAt"].as_u64() else {
        return false;
    };
    next.metadata["outputStartedAt"].as_u64() == Some(start)
        && next.metadata["outputEndedAt"]
            .as_u64()
            .is_some_and(|end| at >= start && at <= end)
}

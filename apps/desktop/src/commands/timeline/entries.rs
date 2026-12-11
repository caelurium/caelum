use caelum_core::application::{Entry, EntryKind, presentation};

pub(super) const DAY_MS: u64 = 86_400_000;

#[derive(Clone, Copy)]
pub(super) struct TurnSummary {
    pub(super) position: usize,
    pub(super) target_position: usize,
    pub(super) reply: Option<usize>,
    pub(super) matched_reply: Option<usize>,
    pub(super) failed: bool,
    pub(super) running: bool,
    pub(super) compacted: bool,
}

fn summarize_turns(entries: &[Entry]) -> Vec<TurnSummary> {
    let positions: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.kind() == EntryKind::User && presentation::entry_visible(entry))
        .map(|(i, _)| i)
        .collect();

    positions
        .iter()
        .enumerate()
        .map(|(idx, &start)| {
            let end = positions.get(idx + 1).copied().unwrap_or(entries.len());
            let mut reply = None;
            let mut failed = false;
            let mut running = false;
            let mut compacted = false;
            for (offset, entry) in entries[start + 1..end].iter().enumerate() {
                let position = start + 1 + offset;
                if entry.kind() == EntryKind::Assistant && presentation::entry_visible(entry) {
                    reply = Some(position);
                }
                if !entry.complete() {
                    running = true;
                }
                if !entry.error.is_empty() || matches!(entry.status(), "error" | "failed") {
                    failed = true;
                }
                if entry.kind() == EntryKind::Compaction {
                    compacted = true;
                }
            }
            TurnSummary {
                position: start,
                target_position: start,
                reply,
                matched_reply: None,
                failed,
                running,
                compacted,
            }
        })
        .collect()
}

pub(super) fn matching_turns(
    session: &caelum_core::application::Session,
    query: Option<&regex::Regex>,
    bookmarked_only: bool,
) -> Vec<TurnSummary> {
    let entries = &session.conversation.entries;
    let turns = summarize_turns(entries);
    if query.is_none() && !bookmarked_only {
        return turns;
    }
    let mut matches = Vec::new();

    for (index, turn) in turns.iter().enumerate() {
        let end = turns
            .get(index + 1)
            .map_or(entries.len(), |next| next.position);
        let mut prompt_matches = false;
        let mut reply_match = None;
        let mut bookmarked = Vec::new();
        for (offset, entry) in entries[turn.position..end].iter().enumerate() {
            let position = turn.position + offset;
            if !matches!(entry.kind(), EntryKind::User | EntryKind::Assistant)
                || !presentation::entry_visible(entry)
            {
                continue;
            }
            let hit =
                query.is_none_or(|pattern| pattern.is_match(&presentation::entry_text(entry)));
            if position == turn.position {
                prompt_matches = hit;
            } else if hit && entry.kind() == EntryKind::Assistant && reply_match.is_none() {
                reply_match = Some(position);
            }
            if bookmarked_only && hit && session.is_bookmarked(&entry.id) {
                bookmarked.push(position);
            }
        }

        if bookmarked_only {
            for position in bookmarked {
                matches.push(TurnSummary {
                    target_position: position,
                    matched_reply: (entries[position].kind() == EntryKind::Assistant)
                        .then_some(position),
                    ..*turn
                });
            }
        } else if prompt_matches {
            matches.push(TurnSummary {
                target_position: turn.position,
                matched_reply: reply_match,
                ..*turn
            });
        } else if let Some(reply) = reply_match {
            matches.push(TurnSummary {
                target_position: reply,
                matched_reply: Some(reply),
                ..*turn
            });
        }
    }

    matches
}

pub(super) fn day_bucket(entry: &Entry) -> Option<u64> {
    entry.started_at.map(|at| at / DAY_MS)
}

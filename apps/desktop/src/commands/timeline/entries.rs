use caelum_core::application::{Entry, EntryKind, presentation};

pub(super) const DAY_MS: u64 = 86_400_000;

#[derive(Clone, Copy, Default)]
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
    let mut turns = Vec::new();
    for (position, entry) in entries.iter().enumerate() {
        let prompt = entry.kind() == EntryKind::User && presentation::entry_visible(entry);
        let reply = entry.kind() == EntryKind::Assistant && presentation::entry_visible(entry);
        // A page can start inside a turn, before the prompt has been loaded.
        if prompt || (turns.is_empty() && reply) {
            turns.push(TurnSummary {
                position,
                target_position: position,
                ..Default::default()
            });
            if prompt {
                continue;
            }
        }
        if let Some(turn) = turns.last_mut() {
            if reply {
                turn.reply = Some(position);
            }
            turn.running |= !entry.complete();
            turn.failed |= !entry.error.is_empty() || matches!(entry.status(), "error" | "failed");
            turn.compacted |= entry.kind() == EntryKind::Compaction;
        }
    }
    turns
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
            if entry.kind() == EntryKind::User {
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

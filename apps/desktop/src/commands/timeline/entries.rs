use caelum_core::application::{Entry, EntryKind, Session, presentation};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use regex::Regex;

#[derive(Clone, Copy, Default)]
pub(super) struct TurnSummary {
    pub(super) position: usize,
    pub(super) target_position: usize,
    pub(super) reply: Option<usize>,
    pub(super) at: Option<u64>,
    pub(super) bookmarked: bool,
    pub(super) failed: bool,
    pub(super) running: bool,
    pub(super) compacted: bool,
}

fn summarize_turns(session: &Session) -> Vec<TurnSummary> {
    let mut turns = Vec::new();
    for (position, entry) in session.conversation.entries.iter().enumerate() {
        let prompt = entry.kind() == EntryKind::User && presentation::entry_visible(entry);
        let reply = entry.kind() == EntryKind::Assistant && presentation::entry_visible(entry);
        // A page can start inside a turn, before the prompt has been loaded.
        if prompt || (turns.is_empty() && reply) {
            turns.push(TurnSummary {
                position,
                target_position: position,
                ..Default::default()
            });
        }
        if let Some(turn) = turns.last_mut() {
            // A live prompt can be undated even when its reply carries timing.
            turn.at = turn.at.or_else(|| {
                entry
                    .started_at
                    .filter(|at| *at > 0)
                    .or_else(|| presentation::completed_at(entry))
            });
            if reply {
                turn.reply = Some(position);
            }
            if prompt || reply {
                turn.bookmarked |= session.is_bookmarked(&entry.id);
            }
            turn.running |= !entry.complete();
            turn.failed |= !entry.error.is_empty() || matches!(entry.status(), "error" | "failed");
            turn.compacted |= entry.kind() == EntryKind::Compaction;
        }
    }
    turns
}

pub(super) fn matching_turns(
    session: &Session,
    query: Option<&Regex>,
    bookmarked_only: bool,
) -> Vec<TurnSummary> {
    let entries = &session.conversation.entries;
    let turns = summarize_turns(session);
    if query.is_none() && !bookmarked_only {
        return turns;
    }
    let mut matches = Vec::new();

    for (index, turn) in turns.iter().enumerate() {
        if bookmarked_only && !turn.bookmarked {
            continue;
        }
        let end = turns
            .get(index + 1)
            .map_or(entries.len(), |next| next.position);
        let mut prompt_matches = false;
        let mut reply_match = None;
        for (offset, entry) in entries[turn.position..end].iter().enumerate() {
            let position = turn.position + offset;
            if !matches!(entry.kind(), EntryKind::User | EntryKind::Assistant)
                || (bookmarked_only && !session.is_bookmarked(&entry.id))
                || !presentation::entry_visible(entry)
            {
                continue;
            }
            let hit = query.is_none_or(|pattern| {
                let text = presentation::entry_text(entry);
                pattern.is_match(&text)
                    || (has_markup(&text) && pattern.is_match(&plain_text(&text, None)))
            });
            if !hit {
                continue;
            }
            if bookmarked_only {
                // Each saved message has its own jump, even within the same turn.
                matches.push(TurnSummary {
                    target_position: position,
                    ..*turn
                });
            } else if entry.kind() == EntryKind::User {
                prompt_matches = true;
            } else {
                reply_match = Some(position);
                break;
            }
        }
        let target = if prompt_matches {
            Some(turn.position)
        } else {
            reply_match
        };
        if let Some(target_position) = target {
            matches.push(TurnSummary {
                target_position,
                reply: reply_match.or(turn.reply),
                ..*turn
            });
        }
    }

    matches
}

fn has_markup(text: &str) -> bool {
    text.contains(['[', '`', '*', '_', '~', '#', '>', '&']) || text.contains("- ")
}

fn plain_text(text: &str, query: Option<&Regex>) -> String {
    let mut plain = String::new();
    let mut link = None;
    for event in Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH) {
        match event {
            Event::Start(Tag::Link { dest_url, .. })
                if link.is_none() && query.is_some_and(|q| q.is_match(&dest_url)) =>
            {
                link = Some(dest_url);
            }
            Event::Text(s) | Event::Code(s) | Event::Html(s) | Event::InlineHtml(s) => {
                plain.push_str(&s);
            }
            Event::SoftBreak
            | Event::HardBreak
            | Event::Rule
            | Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::Item,
            ) => {
                plain.push('\n');
            }
            _ => {}
        }
    }
    // A URL-only hit should show the destination, without the Markdown delimiters.
    if let (Some(url), Some(pattern)) = (link, query)
        && !pattern.is_match(&plain)
    {
        return url.into_string();
    }
    plain.truncate(plain.trim_end().len());
    plain
}

/// Only mounted rows need excerpts. Keep link labels and literal code readable, and
/// retain the original match when the user searched for a link destination or markup.
pub(super) fn excerpt(entry: &Entry, query: Option<&Regex>) -> String {
    let source = presentation::entry_text(entry);
    let head = if query.is_some() {
        source.as_str()
    } else {
        &source[..source.floor_char_boundary(source.len().min(4096))]
    };
    let plain = has_markup(head).then(|| plain_text(head, query));
    let text = plain.as_deref().filter(|s| !s.is_empty()).unwrap_or(head);
    let Some(pattern) = query else {
        return presentation::excerpt(text);
    };
    let (text, hit) = if let Some(hit) = pattern.find(text) {
        (text, hit)
    } else if let Some(hit) = pattern.find(head) {
        (head, hit)
    } else {
        return presentation::excerpt(text);
    };
    // Keep the hit near the leading edge, including after long Unicode lines.
    let prefix = &text[..hit.start()];
    let line = prefix.rsplit('\n').next().unwrap_or_default();
    let before = if line.chars().nth(32).is_some()
        && let Some((start, _)) = line.char_indices().rev().nth(11)
    {
        let tail = &line[start..];
        tail.split_once(char::is_whitespace)
            .map_or(tail, |(_, rest)| rest)
    } else {
        line
    };
    let from = hit.start() - before.len();
    let to = text[hit.end()..]
        .find('\n')
        .map_or(text.len(), |offset| hit.end() + offset);
    let mut shown = presentation::excerpt(&text[from..to]);
    if from > 0 {
        shown.insert_str(0, "… ");
    }
    if to < text.len() && !shown.ends_with('…') {
        shown.push('…');
    }
    shown
}

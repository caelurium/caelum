use super::{markdown::markdown_text, Entry, EntryKind};

/// Byte ranges on the original text, including case-folded Unicode matches.
pub fn search_ranges(text: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    search_pattern(query)
        .map(|re| re.find_iter(text).map(|m| m.range()).collect())
        .unwrap_or_default()
}

/// Compile a literal, case-insensitive query once for filtering and highlighting a list.
pub fn search_pattern(query: &str) -> Option<regex::Regex> {
    if query.trim().is_empty() {
        return None;
    }
    regex::RegexBuilder::new(&regex::escape(query))
        .case_insensitive(true)
        .build()
        .ok()
}

pub fn excerpt(value: &str) -> String {
    snippet(value.chars(), value.len())
}

/// Bound work even when the first word or the list of action targets is huge.
pub(super) fn snippet(chars: impl Iterator<Item = char>, bytes: usize) -> String {
    let mut snippet = String::with_capacity(bytes.min(180));
    let mut space = false;
    let mut remaining = 180;
    for ch in chars {
        if ch.is_whitespace() {
            space = !snippet.is_empty();
            continue;
        }
        if remaining <= usize::from(space) {
            snippet.push('…');
            break;
        }
        if space {
            snippet.push(' ');
            remaining -= 1;
            space = false;
        }
        snippet.push(ch);
        remaining -= 1;
    }
    snippet
}

pub(super) fn message_excerpt(value: &str) -> Option<String> {
    let text = excerpt(&message_head(value));
    (!text.is_empty()).then_some(text)
}

/// Only the visible part of a bounded message, even if the cutoff lands in an image.
pub(in crate::application) fn message_head(value: &str) -> std::borrow::Cow<'_, str> {
    let head = &value[..value.floor_char_boundary(value.len().min(4096))];
    let head = [
        "\n\n<caelum-file-context>",
        "\n\n<caelum-image-context>",
        "\n\n<caelum-paste-context>",
        "\n\n<caelum-pull-request-context>",
    ]
    .into_iter()
    .fold(head, |text, tag| {
        text.split_once(tag).map_or(text, |(before, _)| before)
    });
    let head = match head.rsplit_once("![") {
        Some((text, image)) if !image.contains(')') => text,
        _ => head,
    };
    markdown_text(head, true)
}

/// A bounded, single-line preview of the latest visible exchange; tool output,
/// attachments and provider reminders do not become conversation summaries.
pub fn latest_message(entries: &[Entry]) -> Option<(EntryKind, String)> {
    entries.iter().rev().find_map(|entry| {
        let kind = entry.kind();
        if !matches!(kind, EntryKind::User | EntryKind::Assistant) {
            return None;
        }
        message_excerpt(&entry.text).map(|shown| (kind, shown))
    })
}

/// Child progress comes from assistant messages; the launch prompt is shown separately.
pub fn latest_assistant_message(entries: &[Entry]) -> Option<String> {
    entries
        .iter()
        .rev()
        .filter(|entry| entry.kind() == EntryKind::Assistant)
        .find_map(|entry| message_excerpt(&entry.text))
}

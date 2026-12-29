//! Transcript text and attachments share the same reminder and code boundaries.
use super::{Entry, EntryKind};
use crate::application::split_context;
use serde_json::Value;
use std::borrow::Cow;
use std::sync::LazyLock;

#[derive(Clone, Debug)]
pub struct Media {
    pub name: String,
    pub source: String,
}

const REMINDER: &str = "<system-reminder>";
const END_REMINDER: &str = "</system-reminder>";
static IMAGE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^!\[([^\]]*)\]\(([^\s)]+)\)").expect("image regex"));

pub fn visible_text(text: &str) -> String {
    markdown_text(text, false).into_owned()
}

pub fn markdown_media(text: &str) -> Vec<Media> {
    let mut media = Vec::new();
    if text.contains("![") {
        walk(text, true, |name, source| {
            if let Some(source) = source {
                media.push(Media {
                    name: name.into(),
                    source: source.trim_matches(['<', '>']).into(),
                });
            }
        });
    }
    media
}

/// The same presentation is used for transcript, navigation, selection and copying.
/// Provider records remain intact; incomplete markup is withheld until it is unambiguous.
pub fn entry_text(entry: &Entry) -> String {
    entry_body(entry).into_owned()
}

pub(super) fn entry_body(entry: &Entry) -> Cow<'_, str> {
    let text = if entry.kind() == EntryKind::User {
        split_context(&entry.text).0
    } else {
        &entry.text
    };
    markdown_text(text, !entry.complete())
}

pub(super) fn markdown_text(text: &str, streaming: bool) -> Cow<'_, str> {
    if !has_markup(text, streaming) {
        return Cow::Borrowed(text);
    }
    let mut output = String::new();
    walk(text, streaming, |part, _| output.push_str(part));
    Cow::Owned(output)
}

fn has_markup(text: &str, streaming: bool) -> bool {
    text.contains("![")
        || text.contains(REMINDER)
        || (streaming
            && text
                .rsplit_once('<')
                .is_some_and(|(_, tail)| REMINDER[1..].starts_with(tail)))
}

pub fn entry_visible(entry: &Entry) -> bool {
    let kind = entry.kind();
    if matches!(kind, EntryKind::Tool | EntryKind::Compaction)
        || (kind == EntryKind::Reasoning && !entry.complete())
        || !entry.media.is_empty()
    {
        return true;
    }
    // A valid attachment alone makes a prompt visible. Plain prompts need no
    // context decoding; even an invalid context suffix is visible as text.
    let text = &entry.text;
    if !has_markup(text, !entry.complete()) {
        return !text.trim().is_empty();
    }
    if kind == EntryKind::User && text.contains("\n\n<caelum-") && !split_context(text).1.is_empty()
    {
        return true;
    }
    let mut visible = false;
    walk(text, !entry.complete(), |part, _| {
        visible = visible || !part.trim().is_empty();
    });
    visible
}

/// Emit visible spans and, for image alt text, the original source. Text-only
/// callers never copy image URLs and media-only callers never build a body.
fn walk(text: &str, streaming: bool, mut emit: impl FnMut(&str, Option<&str>)) {
    let mut fence: Option<(char, usize)> = None;
    let mut reminder = false;
    for line in text.split_inclusive('\n') {
        if !reminder && (line.starts_with("    ") || line.starts_with('\t')) {
            emit(line, None);
            continue;
        }
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'));
        let length = marker.map_or(0, |c| trimmed.chars().take_while(|v| *v == c).count());
        if !reminder && length >= 3 {
            if let Some((c, n)) = fence {
                if marker == Some(c) && length >= n && trimmed[length..].trim().is_empty() {
                    fence = None;
                }
            } else {
                fence = marker.map(|c| (c, length));
            }
            emit(line, None);
            continue;
        }
        if fence.is_some() {
            emit(line, None);
            continue;
        }
        let mut rest = line;
        while !rest.is_empty() {
            if reminder {
                let Some((_, after)) = rest.split_once(END_REMINDER) else {
                    break;
                };
                rest = after;
                reminder = false;
                continue;
            }
            if let Some(after) = rest.strip_prefix(REMINDER) {
                reminder = true;
                rest = after;
                continue;
            }
            if streaming && !line.ends_with('\n') && REMINDER.starts_with(rest) {
                break;
            }
            if rest.starts_with('`') {
                let n = rest.bytes().take_while(|b| *b == b'`').count();
                if let Some(end) = rest[n..].find(&rest[..n]) {
                    emit(&rest[..end + 2 * n], None);
                    rest = &rest[end + 2 * n..];
                    continue;
                }
            }
            if rest.starts_with("![") {
                if let Some(m) = IMAGE.captures(rest) {
                    emit(&m[1], Some(&m[2]));
                    rest = &rest[m[0].len()..];
                    continue;
                }
            }
            let width = rest.chars().next().unwrap().len_utf8();
            let next = rest[width..]
                .find(['<', '`', '!'])
                .map_or(rest.len(), |offset| width + offset);
            emit(&rest[..next], None);
            rest = &rest[next..];
        }
    }
}

pub fn media(value: &Value) -> Vec<Media> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| {
            let mime = part["mime"]
                .as_str()
                .or_else(|| part["mimeType"].as_str())
                .unwrap_or_default();
            let uri = part["uri"].as_str();
            if !mime.starts_with("image/")
                && !uri.is_some_and(|uri| uri.starts_with("data:image/"))
                && !matches!(
                    part["type"].as_str(),
                    Some("image" | "localImage" | "input_image")
                )
            {
                return None;
            }
            let source = uri
                .or_else(|| part["url"].as_str())
                .or_else(|| part["path"].as_str())
                .map(str::to_owned)
                .or_else(|| {
                    part["hash"]
                        .as_str()
                        .map(|hash| format!("opencode-media:{hash}"))
                })
                .or_else(|| {
                    part["data"]
                        .as_str()
                        .map(|data| format!("data:{mime};base64,{data}"))
                })?;
            Some(Media {
                source,
                name: part["name"].as_str().unwrap_or("Image").into(),
            })
        })
        .collect()
}

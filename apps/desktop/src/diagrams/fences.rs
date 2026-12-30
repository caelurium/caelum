use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::sync::Arc;

const LANGUAGE: &str = "mermaid";
pub(super) const FRAME_LANGUAGE: &str = "cae-mmd";
pub(super) const MAX_MARKDOWN: usize = caelum_core::files::MAX_TEXT_FILE_BYTES;

const DECLARATIONS: [&str; 6] = [
    "flowchart",
    "graph",
    "sequenceDiagram",
    "stateDiagram",
    "classDiagram",
    "erDiagram",
];

fn word_end(c: char) -> bool {
    c.is_whitespace() || c == ','
}

fn declaration(line: &str) -> bool {
    let line = line.trim_end().trim_end_matches(';');
    let mut words = line.split_whitespace();
    let Some(head) = words.next() else {
        return false;
    };
    match head {
        "sequenceDiagram" | "stateDiagram" | "stateDiagram-v2" | "classDiagram" | "erDiagram" => {
            words.next().is_none()
        }
        "flowchart" | "graph" | "flowchart-elk" => {
            matches!(words.next(), Some("TD" | "TB" | "BT" | "LR" | "RL")) && words.next().is_none()
        }
        _ => false,
    }
}

fn header_line(line: &str) -> &str {
    let mut rest = line.trim();
    while let Some(after) = rest.strip_prefix('>') {
        rest = after.trim_start();
    }
    rest
}

fn plain_delimiter(line: &str) -> bool {
    let line = line.trim_end_matches('\r');
    let Some(at) = line.find(['`', '~']) else {
        return false;
    };
    let fence = &line[at..];
    let delimiter = fence.as_bytes()[0];
    let length = fence.bytes().take_while(|&b| b == delimiter).count();
    if length < 3 || !fence[length..].trim().is_empty() {
        return false;
    }
    let prefix = &line[..at];
    if prefix.chars().all(char::is_whitespace) && prefix.chars().count() > 3 {
        return false;
    }
    prefix.chars().all(|c| {
        matches!(
            c,
            '>' | '-' | '*' | '+' | '.' | ')' | ' ' | '\t' | '0'..='9'
        )
    })
}

fn bare(markdown: &str) -> bool {
    if !DECLARATIONS.iter().any(|word| markdown.contains(word)) {
        return false;
    }
    let mut previous_plain = false;
    for line in markdown.lines() {
        let header = header_line(line);
        if header.is_empty() {
            continue;
        }
        if previous_plain && declaration(header) {
            return true;
        }
        previous_plain = plain_delimiter(line);
    }
    false
}

pub(super) fn candidate(markdown: &str) -> Option<&str> {
    if markdown.len() > MAX_MARKDOWN || !(markdown.contains("```") || markdown.contains("~~~")) {
        return None;
    }
    let tagged = markdown.match_indices(['m', 'M']).any(|(at, _)| {
        markdown
            .get(at..at + LANGUAGE.len())
            .is_some_and(|word| word.eq_ignore_ascii_case(LANGUAGE))
            && markdown[at + LANGUAGE.len()..]
                .chars()
                .next()
                .is_none_or(word_end)
            && {
                let before = markdown[..at].trim_end_matches([' ', '\t']);
                before.ends_with("```") || before.ends_with("~~~")
            }
    });
    if !tagged && !bare(markdown) {
        return None;
    }
    // Appending prose (or lines inside an open fence) doesn't change the last fence.
    let at = markdown.rfind("```").max(markdown.rfind("~~~"))?;
    let end = markdown[at..]
        .find('\n')
        .map_or(markdown.len(), |n| at + n + 1);
    Some(&markdown[..end])
}

#[derive(Clone)]
pub(super) struct Plan(Arc<[(usize, Option<usize>)]>);

impl Plan {
    pub(super) fn bytes(&self) -> usize {
        std::mem::size_of_val(&*self.0)
    }

    pub(super) fn contains(&self, frame: usize) -> bool {
        self.0.binary_search_by_key(&frame, |&(i, _)| i).is_ok()
    }

    pub(super) fn prepare(&self, mut markdown: String) -> String {
        // Rune reserves `mermaid` for its synchronous renderer. Route just the
        // confirmed info words through code_frame, preserving all source offsets;
        // untagged frames need no rewrite because Rune already sends them there.
        for &(_, offset) in &*self.0 {
            if let Some(offset) = offset {
                markdown.replace_range(offset..offset + LANGUAGE.len(), FRAME_LANGUAGE);
            }
        }
        markdown
    }
}

enum Definition {
    Tagged(usize),
    FirstLine(String),
    Bare,
    Other,
}

impl Definition {
    fn text(&mut self, text: &str) {
        let Self::FirstLine(prefix) = self else {
            return;
        };
        for part in text.split_inclusive('\n') {
            let Some(line) = part.strip_suffix('\n') else {
                prefix.push_str(part);
                return;
            };
            let line = if prefix.is_empty() {
                line
            } else {
                prefix.push_str(line);
                prefix.as_str()
            };
            if !line.trim().is_empty() {
                *self = if declaration(line) {
                    Self::Bare
                } else {
                    Self::Other
                };
                return;
            }
            prefix.clear();
        }
    }
}

struct Open {
    index: usize,
    definition: Definition,
    content_end: usize,
    delimiter: u8,
    length: usize,
}

pub(super) fn plan(markdown: &str) -> Option<Plan> {
    let mut frames = Vec::new();
    let mut index = 0;
    let mut previous_end = 0;
    let mut open: Option<Open> = None;
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                index += crate::ui::markdown::display_frames(&markdown[previous_end..range.start]);
                previous_end = range.end;
                let CodeBlockKind::Fenced(fenced) = kind else {
                    index += 1;
                    continue;
                };
                let language = fenced.split(word_end).next().unwrap_or_default();
                if language.eq_ignore_ascii_case("diff") || language.eq_ignore_ascii_case("patch") {
                    continue;
                }
                let block = &markdown[range.clone()];
                let line = block.split('\n').next().unwrap_or(block);
                let delimiter = block.as_bytes()[0];
                let length = line.bytes().take_while(|&b| b == delimiter).count();
                let raw_info = line[length..].trim_start_matches([' ', '\t']);
                let definition = if language.eq_ignore_ascii_case(LANGUAGE)
                    && raw_info
                        .get(..LANGUAGE.len())
                        .is_some_and(|word| word.eq_ignore_ascii_case(LANGUAGE))
                {
                    Some(Definition::Tagged(
                        range.start + line.len() - raw_info.len(),
                    ))
                } else if fenced.is_empty() && raw_info.trim_matches([' ', '\t', '\r']).is_empty() {
                    Some(Definition::FirstLine(String::new()))
                } else {
                    None
                };
                open = definition.map(|definition| Open {
                    index,
                    definition,
                    content_end: (range.start + line.len() + 1).min(range.end),
                    delimiter,
                    length,
                });
                index += 1;
            }
            Event::Text(text) if let Some(fence) = &mut open => {
                fence.content_end = range.end;
                fence.definition.text(&text);
            }
            Event::End(TagEnd::CodeBlock) if let Some(fence) = open.take() => {
                // CommonMark also ends a code block at EOF or a container boundary.
                // An explicit closing delimiter is outside the parser's text range.
                let tail = markdown[fence.content_end..range.end]
                    .trim_matches(|c: char| c == '>' || c.is_whitespace());
                if tail.len() >= fence.length && tail.bytes().all(|b| b == fence.delimiter) {
                    let offset = match fence.definition {
                        Definition::Tagged(offset) => Some(offset),
                        Definition::Bare => None,
                        Definition::FirstLine(line) if declaration(&line) => None,
                        _ => continue,
                    };
                    frames.push((fence.index, offset));
                }
            }
            _ => {}
        }
    }
    (!frames.is_empty()).then(|| Plan(frames.into()))
}

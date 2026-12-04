use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::sync::Arc;

const LANGUAGE: &str = "mermaid";
pub(super) const FRAME_LANGUAGE: &str = "cae-mmd";
pub(super) const MAX_MARKDOWN: usize = caelum_core::files::MAX_TEXT_FILE_BYTES;

fn word_end(c: char) -> bool {
    c.is_whitespace() || c == ','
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
    if !tagged {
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
pub(super) struct Plan(Arc<[(usize, usize)]>);

impl Plan {
    pub(super) fn bytes(&self) -> usize {
        std::mem::size_of_val(&*self.0)
    }

    pub(super) fn contains(&self, frame: usize) -> bool {
        self.0.binary_search_by_key(&frame, |&(i, _)| i).is_ok()
    }

    pub(super) fn prepare(&self, mut markdown: String) -> String {
        // Rune reserves `mermaid` for its synchronous renderer. Route just the
        // confirmed info words through code_frame, preserving all source offsets.
        for &(_, offset) in &*self.0 {
            markdown.replace_range(offset..offset + LANGUAGE.len(), FRAME_LANGUAGE);
        }
        markdown
    }
}

struct Open {
    index: usize,
    offset: usize,
    content_end: usize,
    delimiter: u8,
    length: usize,
}

pub(super) fn plan(markdown: &str) -> Option<Plan> {
    let mut frames = Vec::new();
    let mut index = 0;
    let mut open: Option<Open> = None;
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let CodeBlockKind::Fenced(info) = kind else {
                    index += 1;
                    continue;
                };
                let language = info.split(word_end).next().unwrap_or_default();
                if language.eq_ignore_ascii_case("diff") || language.eq_ignore_ascii_case("patch") {
                    continue;
                }
                if language.eq_ignore_ascii_case(LANGUAGE) {
                    let block = &markdown[range.clone()];
                    let line = block.split('\n').next().unwrap_or(block);
                    let delimiter = block.as_bytes()[0];
                    let length = line.bytes().take_while(|&b| b == delimiter).count();
                    let info = line[length..].trim_start_matches([' ', '\t']);
                    if info
                        .get(..LANGUAGE.len())
                        .is_some_and(|word| word.eq_ignore_ascii_case(LANGUAGE))
                    {
                        open = Some(Open {
                            index,
                            offset: range.start + line.len() - info.len(),
                            content_end: (range.start + line.len() + 1).min(range.end),
                            delimiter,
                            length,
                        });
                    }
                }
                index += 1;
            }
            Event::Text(_) if let Some(fence) = &mut open => {
                fence.content_end = range.end;
            }
            Event::End(TagEnd::CodeBlock) if let Some(fence) = open.take() => {
                // CommonMark also ends a code block at EOF or a container boundary.
                // An explicit closing delimiter is outside the parser's text range.
                let tail = markdown[fence.content_end..range.end]
                    .trim_matches(|c: char| c == '>' || c.is_whitespace());
                if tail.len() >= fence.length && tail.bytes().all(|b| b == fence.delimiter) {
                    frames.push((fence.index, fence.offset));
                }
            }
            _ => {}
        }
    }
    (!frames.is_empty()).then(|| Plan(frames.into()))
}

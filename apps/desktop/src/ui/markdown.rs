use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use regex::Regex;
use rune::{El, col, row};
use rune_kit::{InputEdit, InputTransform, Kit, Markdown, markdown, math};

pub(crate) fn document(source: impl Into<String>) -> Markdown {
    let source = source.into();
    let transform = math_transform(&source);
    let doc = Markdown::new(source).scroll_wide(true);
    if let Some(transform) = transform {
        doc.input_transform(transform)
    } else {
        doc
    }
}

fn math_transform(source: &str) -> Option<InputTransform> {
    (source.contains(r"\(") || source.contains(r"\[")).then(|| InputTransform::new(math_delimiters))
}

// Rune 1544113 starts a paragraph's first text run *after* an escaped opener,
// and only takes \[ and \] on separate lines. Alias just those two cases,
// keeping source offsets and leaving code blocks and inline code alone.
fn math_delimiters(source: &str) -> Vec<InputEdit> {
    let mut edits = Vec::new();
    for (event, range) in Parser::new_ext(source, Options::ENABLE_TABLES).into_offset_iter() {
        if !matches!(event, Event::Start(Tag::Paragraph)) {
            continue;
        }
        let paragraph = source[range.clone()].trim_end();
        let (body, marker) = if let Some(body) = paragraph
            .strip_prefix(r"\[")
            .and_then(|s| s.strip_suffix(r"\]"))
        {
            (body, "$$")
        } else if let Some((body, _)) = paragraph
            .strip_prefix(r"\(")
            .and_then(|s| s.split_once(r"\)"))
        {
            (body, "$")
        } else {
            continue;
        };
        if body.trim().is_empty() || body.contains(['\n', '`']) {
            continue;
        }
        // Edit only the delimiters so a search hit inside the TeX maps byte-for-byte.
        let end = range.start + 2 + body.len();
        let open_end = end - body.trim_start().len();
        let close_start = open_end + body.trim().len();
        edits.push(InputEdit::new(range.start..open_end, marker));
        edits.push(InputEdit::new(close_start..end + 2, marker));
    }
    edits
}

/// Rune counts display equations as code frames, even when they paint as images.
/// Called by the diagram worker on the prose between literal code blocks.
pub(crate) fn display_frames(prose: &str) -> usize {
    use markdown::Block;

    if !prose.contains('$') && !prose.contains(r"\[") {
        return 0;
    }
    let mut blocks = match math_transform(prose) {
        Some(transform) => markdown::parse_with_transform(prose, Default::default(), &transform),
        None => markdown::parse(prose),
    };
    let mut count = 0;
    while let Some(block) = blocks.pop() {
        match block {
            Block::Code(_) => count += 1,
            Block::Quote(inner) => blocks.extend(inner),
            Block::List { items, .. } => blocks.extend(items.into_iter().flatten()),
            _ => {}
        }
    }
    count
}

pub(crate) fn frame(k: &Kit, language: Option<&str>, actions: El, body: El) -> El {
    let header = row()
        .w_full()
        .h(crate::theme::CODE_HEADER - 1.)
        .pl(12.)
        .pr(4.)
        .center_y()
        .justify_end()
        .children(language.filter(|s| !s.is_empty()).map(|label| {
            super::caption(label, k)
                .truncate()
                .min_w(0.)
                .grow(1.)
                .help_when_truncated(label)
        }))
        .child(actions);
    col()
        .w_full()
        .min_w(0.)
        .radius(k.radius.md)
        .clip_rounded(k.radius.md)
        .fill(k.c.layer_01)
        .border(1., k.c.border_weak)
        .border_layout()
        .child(header)
        .child(super::divider(k))
        .child(body)
}

pub(crate) fn has_markup(text: &str) -> bool {
    text.contains(['[', '`', '*', '_', '~', '#', '>', '&'])
        || text.contains("- ")
        || math::may_have_math(text)
}

pub(crate) fn plain_text(text: &str, query: Option<&Regex>) -> String {
    let mut plain = String::new();
    let mut link = None;
    let mut escaped_math = None;
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_MATH;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { dest_url, .. })
                if link.is_none() && query.is_some_and(|q| q.is_match(&dest_url)) =>
            {
                link = Some(dest_url);
            }
            Event::Text(s) => {
                // CommonMark drops the backslashes in \(…\) and \[…\]. Restore a
                // closed equation verbatim, including any Markdown-like operators.
                if text[..range.start].ends_with('\\') {
                    if let Some((close, start, offset)) = escaped_math
                        && s.starts_with(close)
                    {
                        plain.truncate(offset);
                        plain.push_str(&text[start..range.start]);
                        escaped_math = None;
                    } else if s.starts_with(['(', '[']) {
                        let close = if s.starts_with('(') { ')' } else { ']' };
                        escaped_math = Some((close, range.start - 1, plain.len()));
                    }
                }
                plain.push_str(&s);
            }
            Event::Code(s) | Event::Html(s) | Event::InlineHtml(s) => {
                plain.push_str(&s);
            }
            // Excerpts are searchable source, including TeX operators and delimiters.
            Event::InlineMath(_) | Event::DisplayMath(_) => plain.push_str(&text[range]),
            Event::SoftBreak | Event::HardBreak => {
                if matches!(escaped_math, Some((')', ..))) {
                    escaped_math = None;
                }
                plain.push('\n');
            }
            Event::Rule
            | Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::Item,
            ) => {
                escaped_math = None;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_openers_count_as_markup_without_other_formatting() {
        for source in [
            r"Euler: $e^{i\pi}+1=0$",
            r"\(\sqrt{a^2+b^2}\)",
            "$$x^2$$",
            r"\[x^2\]",
        ] {
            assert!(has_markup(source), "{source}");
        }
        assert!(!has_markup("ordinary prose"));
    }

    #[test]
    fn excerpts_keep_tex_operators_prices_and_shell_variables_searchable() {
        let text = r"**Product** $a*b*c$ and \(a*b*c\) cost $12.50 in $HOME.";
        assert_eq!(
            plain_text(text, None),
            r"Product $a*b*c$ and \(a*b*c\) cost $12.50 in $HOME."
        );
        let display = "\\[\n\\int_0^1 x\\,dx\n\\]";
        assert_eq!(plain_text(display, None), display);
    }

    #[test]
    fn leading_math_keeps_search_offsets_and_code_examples_literal() {
        use markdown::{Block, Case, Style, find_with_transform, parse_with_transform};

        let source = r"\(\sqrt{a^2+b^2}\) and `\(literal\)`

```
\[literal\]
```";
        let transform = math_transform(source).unwrap();
        let blocks = parse_with_transform(source, Default::default(), &transform);
        let [Block::Para(inline), Block::Code(code)] = blocks.as_slice() else {
            panic!("unexpected blocks: {blocks:?}");
        };
        assert_eq!(code, r"\[literal\]");
        assert!(inline.text.contains(r"\(literal\)"));
        assert!(
            inline
                .spans
                .iter()
                .any(|&(_, _, style)| style == Style::Math)
        );
        let hits = find_with_transform(
            source,
            "a^2",
            Case::Sensitive,
            Default::default(),
            &transform,
        );
        assert_eq!(&source[hits[0][0].clone()], "a^2");
    }
}

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use regex::Regex;
use rune::{El, col, row};
use rune_kit::Kit;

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
    text.contains(['[', '`', '*', '_', '~', '#', '>', '&']) || text.contains("- ")
}

pub(crate) fn plain_text(text: &str, query: Option<&Regex>) -> String {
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

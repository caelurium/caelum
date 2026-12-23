//! Markdown in descriptions and comments belongs to the reviewed revision.
use crate::{Workspace, media, theme};
use caelum_core::github::ReviewImage;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use rune::El;
use rune_kit::Kit;
use std::collections::HashMap;

pub(crate) fn markdown(
    s: &Workspace,
    k: &Kit,
    project: &str,
    url: &str,
    head: &str,
    body: &str,
    comment: Option<&str>,
) -> El {
    let mut images = HashMap::new();
    let mut remaining = if comment.is_none() { 4 } else { 0 };
    let source = prepare(body, |src| {
        if remaining == 0 {
            return false;
        }
        let Some(request) = ReviewImage::new(url, head, src) else {
            return false;
        };
        remaining -= 1;
        if let Some(image) = media::review_image(s, project, src, request) {
            images.insert(src.to_owned(), image);
            return true;
        }
        false
    });
    let owner = ("review", project, url, head, comment);
    let resolve = {
        let pr = url.to_owned();
        let head = head.to_owned();
        move |href: &str| destination(&pr, &head, href)
    };
    let focus = k.c.border_focus;
    crate::diagrams::markdown(s, k, owner, source)
        .selectable(true)
        .wrap_anywhere(true)
        .scroll_wide(true)
        .images(move |src| images.get(src).cloned())
        .image_frame(move |el, frame| {
            let link = frame.src.to_owned();
            el.role("link")
                .cursor(rune::Cursor::Pointer)
                .help(&link)
                .focusable(true)
                .focus_ring(1.5, -1.5, focus)
                .on_press(move |_: &mut Workspace, tx: &mut rune::Tx| {
                    let _ = tx.open_url(&link);
                })
        })
        .link_help(resolve.clone())
        .on_link_tx(move |_: &mut Workspace, href, tx| {
            if let Some(link) = resolve(href) {
                let _ = tx.open_url(&link);
            }
        })
        .render(&theme::markdown(k))
}

fn destination(pr: &str, head: &str, href: &str) -> Option<String> {
    if href.starts_with("https://") || href.starts_with("http://") || href.starts_with("mailto:") {
        return Some(href.into());
    }
    if href.starts_with('#') {
        return Some(format!("{pr}{href}"));
    }
    if head.is_empty() || href.is_empty() || href.contains(':') || href.starts_with("//") {
        return None;
    }
    let (repo, _) = pr.rsplit_once("/pull/")?;
    let path = href.trim_start_matches('/').trim_start_matches("./");
    Some(format!("{repo}/blob/{head}/{path}"))
}

/// Rune lifts paragraph images into blocks. Keep unavailable images (including
/// table cells) as ordinary Markdown links, without touching literal examples,
/// reference destinations or the enclosing link of a badge.
fn prepare(body: &str, mut preview: impl FnMut(&str) -> bool) -> String {
    if !body.contains("![") {
        return body.into();
    }
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut result = String::with_capacity(body.len());
    let mut offset = 0;
    let mut linked = false;
    let mut table = false;
    for (event, range) in Parser::new_ext(body, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { .. }) => linked = true,
            Event::End(TagEnd::Link) => linked = false,
            Event::Start(Tag::Table(_)) => table = true,
            Event::End(TagEnd::Table) => table = false,
            Event::Start(Tag::Image { dest_url, .. }) if !linked && range.start >= offset => {
                if !table && preview(&dest_url) {
                    continue;
                }
                result.push_str(&body[offset..range.start]);
                offset = range.start + 1;
                if body[offset..].starts_with("[]") {
                    result.push_str("[Image]");
                    offset += 2;
                }
            }
            _ => {}
        }
    }
    result.push_str(&body[offset..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_images_open_by_name_without_rewriting_code_or_badges() {
        let source = "![Home](ready.png)\n\n![Other][shot] ![](missing.png) `![example](a)`\n\n[![CI](badge)](run)\n\n| Result |\n| --- |\n| ![Home](ready.png) |\n\n[shot]: image.png";
        assert_eq!(
            prepare(source, |src| src == "ready.png"),
            "![Home](ready.png)\n\n[Other][shot] [Image](missing.png) `![example](a)`\n\n[![CI](badge)](run)\n\n| Result |\n| --- |\n| [Home](ready.png) |\n\n[shot]: image.png"
        );
    }

    #[test]
    fn repository_links_use_the_reviewed_head_instead_of_the_selected_checkout() {
        let pr = "https://github.com/owner/repo/pull/10";
        let resolve = |path| destination(pr, "revision", path);
        assert_eq!(
            resolve("./docs/readme.md#section").as_deref(),
            Some("https://github.com/owner/repo/blob/revision/docs/readme.md#section")
        );
        assert_eq!(
            resolve("https://example.org/"),
            Some("https://example.org/".into())
        );
        assert_eq!(resolve("file:///etc/passwd"), None);
    }
}

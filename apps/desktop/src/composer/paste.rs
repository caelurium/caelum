use std::ops::Range;

use caelum_core::application::{Attachment, AttachmentKind, PasteKind};
use rune::{El, Icon, TextEdit, icon, row};
use rune_kit::Kit;

use crate::{Workspace, live::live_mut, quiet_button, ui};

const GITHUB: Icon = Icon {
    name: "github-mark",
    view: 16.0,
    body: r#"<path fill="currentColor" d="M6.766 11.328c-2.063-.25-3.516-1.734-3.516-3.656 0-.781.281-1.625.75-2.188-.203-.515-.172-1.609.063-2.062.625-.078 1.468.25 1.968.703.594-.187 1.219-.281 1.985-.281.765 0 1.39.094 1.953.265.484-.437 1.344-.765 1.969-.687.218.422.25 1.515.046 2.047.5.593.766 1.39.766 2.203 0 1.922-1.453 3.375-3.547 3.64.531.344.89 1.094.89 1.954v1.625c0 .468.391.734.86.547C13.781 14.359 16 11.53 16 8.03 16 3.61 12.406 0 7.984 0 3.563 0 0 3.61 0 8.031a7.88 7.88 0 0 0 5.172 7.422c.422.156.828-.125.828-.547v-1.25c-.219.094-.5.156-.75.156-1.031 0-1.64-.562-2.078-1.609-.172-.422-.36-.672-.719-.719-.187-.015-.25-.093-.25-.187 0-.188.313-.328.625-.328.453 0 .844.281 1.25.86.313.452.64.655 1.031.655s.641-.14 1-.5c.266-.265.47-.5.657-.656"/>"#,
};
const STACK: Icon = Icon {
    name: "stack-trace",
    view: 16.0,
    body: r#"<path d="m8 1.8 6.2 3.4L8 8.6 1.8 5.2 8 1.8Zm-6.2 6.5L8 11.7l6.2-3.4m-12.4 3.1L8 14.8l6.2-3.4" stroke="currentColor" stroke-width="1.3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
const UNDO: Icon = Icon {
    name: "undo-paste",
    view: 16.0,
    body: r#"<path d="M6 2.5 2.5 6 6 9.5M3 6h6a4 4 0 0 1 0 8H7" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

fn symbol(kind: PasteKind, size: f32, k: &Kit) -> El {
    let glyph = match kind {
        PasteKind::Issue | PasteKind::PullRequest | PasteKind::Actions => &GITHUB,
        PasteKind::StackTrace => &STACK,
    };
    icon(glyph, size)
        .key(glyph.name)
        .color(k.c.icon_accent)
        .a11y_hidden()
}

pub(crate) fn attachment_symbol(attachment: &Attachment, size: f32, k: &Kit) -> El {
    match (attachment.kind, attachment.paste_kind) {
        (AttachmentKind::Paste, Some(kind)) => symbol(kind, size, k),
        (AttachmentKind::PullRequest, _) => symbol(PasteKind::PullRequest, size, k),
        _ => icon(&ui::FILE, size).color(k.c.icon_muted),
    }
}

pub(super) fn loading_chip(
    k: &Kit,
    index: usize,
    request: u64,
    kind: PasteKind,
    label: &str,
    max: f32,
) -> El {
    row()
        .key(format!("paste-loading-{request}"))
        .label(format!("Loading {label}"))
        .center_y()
        .h(32.0)
        .max_w(max)
        .pl(8.0)
        .gap(6.0)
        .radius(7.0)
        .fill(k.alpha(k.c.text_base, 0.035))
        .border(1.0, k.alpha(k.c.text_base, 0.06))
        .child(symbol(kind, 14.0, k))
        .child(ui::caption(label, k).truncate().min_w(0.0))
        .child(ui::busy_text("Loading…", k.ty.small, k))
        .child(
            quiet_button(&UNDO, "Keep original paste as text")
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    l.app.sessions[index].keep_paste_as_text(request);
                    l.focus();
                })
                .build(k)
                .size(24.0, 28.0)
                .key(format!("keep-paste-{request}")),
        )
}

pub(super) fn restore_button(k: &Kit, index: usize, attachment: &Attachment) -> El {
    let id = attachment.id.clone();
    quiet_button(&UNDO, "Put original paste back as text")
        .on_press(move |s: &mut Workspace| {
            let l = live_mut(s);
            let session = &mut l.app.sessions[index];
            let editor = &mut l.drafts[index];
            session.sync_draft_text(&editor.text);
            if let Some((at, text)) = session.restore_paste(&id) {
                edit_span(editor, at..at, &text);
                l.commands.previous_drafts[index].clone_from(&session.draft);
                l.focus();
            }
        })
        .build(k)
        .size(24.0, 28.0)
        .key(format!("restore-paste-{}", attachment.id))
}

pub(crate) fn edit_span(editor: &mut TextEdit, range: Range<usize>, text: &str) {
    let adjust = |i: usize| {
        if i < range.start {
            i
        } else {
            range.start + text.len() + i.saturating_sub(range.end)
        }
    };
    let selection = (adjust(editor.anchor), adjust(editor.focus));
    editor.set_selection(range.start, range.end);
    editor.insert(text);
    editor.set_selection(selection.0, selection.1);
}

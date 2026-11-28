use std::ops::Range;

use caelum_core::application::{Attachment, AttachmentKind, PasteKind};
use rune::{El, Icon, TextEdit, icon, row};
use rune_kit::Kit;

use crate::{Workspace, live::live_mut, quiet_button, ui};

const ISSUE: Icon = Icon {
    name: "issue",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.9" fill="none" stroke="currentColor" stroke-width="1.5"/><circle cx="8" cy="8" r="1.7" fill="currentColor"/>"#,
};
const WORKFLOW: Icon = Icon {
    name: "workflow",
    view: 16.0,
    body: r#"<circle cx="4" cy="4" r="2.2" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M4 6.3v2.4a2 2 0 0 0 2 2h1.8" fill="none" stroke="currentColor" stroke-width="1.4"/><rect x="8" y="7.3" width="6.5" height="6.5" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="m10.5 8.9 2.4 1.7-2.4 1.6z" fill="currentColor"/>"#,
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
        PasteKind::Issue => &ISSUE,
        PasteKind::PullRequest => &ui::PULL_REQUEST,
        PasteKind::Actions => &WORKFLOW,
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

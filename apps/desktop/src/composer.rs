//! Session-owned editor position and previews of the exact context attached to a draft.
use std::{cell::Cell, rc::Rc};

use caelum_core::application::{Attachment, AttachmentKind};
use rune::{El, ScrollPos, Tx, col, row};
use rune_kit::{ButtonVariant, Kit, glyphs};

use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    quiet_button, ui,
};

pub const MIN_CLEARANCE: f32 = 188.0;
const CLEARANCE_GAP: f32 = 24.0;

pub fn clearance() -> f32 {
    rune::memo::window_layout("composer-overlay")
        .map_or(MIN_CLEARANCE, |r| (r[3] + CLEARANCE_GAP).max(MIN_CLEARANCE))
}

pub fn overlay(composer: El) -> El {
    col()
        .key("composer-overlay")
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .items_center()
        .child(composer)
}

#[derive(Default)]
pub struct Editor {
    pub position: Rc<Cell<ScrollPos>>,
}

pub(crate) struct Preview {
    pub restore: Restore,
    pub attachment: Attachment,
    view: PreviewView,
}

pub(crate) struct Restore {
    pub owner: usize,
    offset: f32,
}

enum PreviewView {
    Snapshot,
    Image {
        project: String,
        viewport: crate::media::Viewport,
    },
}

#[derive(Default)]
pub struct State {
    pub editors: Vec<Editor>,
    selected: Option<usize>,
}

pub(crate) fn paste_banner(s: &Workspace, k: &Kit, index: usize) -> Option<El> {
    let l = live(s);
    let (label, loading) = l.app.sessions[index].paste_offer(&l.drafts[index].text)?;
    Some(
        row()
            .key("paste-hydration-banner")
            .w_full()
            .center_y()
            .gap(4.0)
            .px(8.0)
            .py(3.0)
            .radius(8.0)
            .fill(k.alpha(k.c.text_base, 0.035))
            .child(
                ui::caption(label, k)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0)
                    .help(label),
            )
            .child(if loading {
                ui::busy_text("Loading…", k.ty.small, k)
            } else {
                ui::Button::new("Attach")
                    .variant(ButtonVariant::Ghost)
                    .icon(&crate::PLUS)
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        l.app.sessions[index]
                            .draft
                            .clone_from(&l.drafts[index].text);
                        l.app.hydrate_paste(index);
                        l.schedule();
                        l.focus();
                    })
                    .build(k)
                    .h(26.0)
                    .px(8.0)
                    .gap(4.0)
                    .fill(k.alpha(k.c.text_accent, 0.12))
                    .label("Attach context")
                    .help(format!("Attach {label} to this message"))
                    .key("hydrate-paste-attach")
            })
            .child(
                ui::Button::new("Keep as text")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        l.app.sessions[index].keep_paste_as_text();
                        l.focus();
                    })
                    .build(k)
                    .h(26.0)
                    .px(6.0)
                    .key("hydrate-paste-dismiss"),
            ),
    )
}

pub(crate) fn replace_paste(editor: &mut rune::TextEdit, range: std::ops::Range<usize>) {
    let adjust = |i: usize| i - i.saturating_sub(range.start).min(range.len());
    let selection = (adjust(editor.anchor), adjust(editor.focus));
    editor.set_selection(range.start, range.end);
    editor.insert("");
    editor.set_selection(selection.0, selection.1);
}

pub fn editor(s: &Workspace, index: usize, input: El) -> El {
    let state = &live(s).composer.editors[index];
    let position = state.position.clone();

    let restored = live(s).composer.selected == Some(index);
    let pane = rune::memo::window_layout("main-pane").map_or(700.0, |r| r[3]);
    let controls = rune::memo::window_layout("composer-controls").map_or(102.0, |r| r[3]);
    let support = rune::memo::window_layout(&format!("composer-context-{index}"))
        .map_or(0.0, |r| r[3].min(180.0));

    let height = (pane - controls - support - 65.0 - (pane * 0.3).max(140.0)).clamp(100.0, 420.0);
    ui::composer_editor(input, 56.0, height).on_scroll_offset(move |at| {
        if restored {
            position.set(at);
        }
    })
}

pub fn open(s: &mut Workspace, index: usize, id: &str) {
    let l = live_mut(s);
    let Some(attachment) = l.app.sessions[index]
        .attachments
        .iter()
        .find(|a| a.id == id)
        .cloned()
    else {
        return;
    };
    let view = match attachment.kind {
        AttachmentKind::Image => PreviewView::Image {
            project: l.app.sessions[index].scope.project.clone(),
            viewport: Default::default(),
        },
        AttachmentKind::File | AttachmentKind::PullRequest | AttachmentKind::Paste => {
            PreviewView::Snapshot
        }
    };
    l.panels.open_attachment(Preview {
        restore: Restore {
            owner: index,
            offset: l.composer.editors[index].position.get().offset[1],
        },
        attachment,
        view,
    });
}

pub fn sync(l: &mut crate::live::Live, tx: &mut Tx) -> bool {
    let mut changed = false;
    let selected = l.app.selected.filter(|&index| {
        l.panels.screen == Screen::Conversation
            && l.commands.side_owner.is_none()
            && crate::questions::active(l, index).is_none()
    });
    if l.composer.selected != selected {
        l.composer.selected = selected;
        if let Some(index) = selected {
            tx.scroll_to_y(
                "composer-editor",
                l.composer.editors[index].position.get().offset[1],
            );
        }
        changed = true;
    }
    if l.panels
        .attachment()
        .is_some_and(|preview| Some(preview.restore.owner) != l.app.selected)
    {
        l.panels.set_overlay(None);
        changed = true;
    }
    if let Some(restore) = l.panels.take_attachment_restore() {
        if l.app.selected == Some(restore.owner) && l.panels.overlay().is_none() {
            l.focus();
            tx.scroll_to_y("composer-editor", restore.offset);
        }
        changed = true;
    }
    changed
}

pub fn attachments(s: &Workspace, k: &Kit, index: usize) -> El {
    let session = &live(s).app.sessions[index];
    let maximum =
        rune::memo::window_layout("message-composer").map_or(220.0, |r| (r[2] - 24.0).max(80.0));
    let mut chips = row().w_full().flex_wrap().gap(6.0);
    for attachment in &session.attachments {
        let id = attachment.id.clone();
        let remove = id.clone();
        let title = attachment.label();
        let icon_width = if attachment.kind == AttachmentKind::Image {
            22.0
        } else {
            14.0
        };
        let width = rune::text::measure(&title, &[], k.ty.small, None).0
            + icon_width
            + 6.0
            + 16.0
            + 24.0
            + 2.0
            + if attachment.truncated {
                rune::text::measure("Partial", &[], k.ty.small, None).0 + 6.0
            } else {
                0.0
            };
        let description = if attachment.truncated {
            "Partial snapshot · click to preview"
        } else {
            "Preview attached snapshot"
        };
        let preview = k
            .interactive(
                row()
                    .center_y()
                    .gap(6.0)
                    .px(8.0)
                    .h(32.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .child(if attachment.kind == AttachmentKind::Image {
                        crate::media::attachment_thumbnail(s, k, attachment)
                    } else {
                        rune::icon(&ui::FILE, 14.0).color(k.c.icon_muted)
                    })
                    .child(ui::caption(&title, k).truncate().grow(1.0).min_w(0.0))
                    .children(
                        attachment
                            .truncated
                            .then(|| ui::caption("Partial", k).color(k.c.warning.fg)),
                    ),
            )
            .key(format!("composer-attachment-{id}"))
            .role("button")
            .label(format!("Preview {title}"))
            .help(format!("{title}\n{description}"))
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| open(s, index, &id));
        chips = chips.child(
            row()
                .center_y()
                .h(32.0)
                .radius(7.0)
                .w(width.ceil().min(maximum.min(320.0)))
                .fill(k.alpha(k.c.text_base, 0.035))
                .border(1.0, k.alpha(k.c.text_base, 0.06))
                .child(preview)
                .child(
                    quiet_button(&glyphs::CLOSE, &format!("Remove {title}"))
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s).app.sessions[index]
                                .attachments
                                .retain(|a| a.id != remove);
                        })
                        .build(k)
                        .size(24.0, 28.0)
                        .key(format!("remove-attachment-{}", attachment.id)),
                ),
        );
    }
    let mut body = col().w_full().gap(6.0);
    if !session.attachments.is_empty() {
        body = body.child(chips);
    }
    for (request, name) in live(s).app.attachment_reads(index) {
        body = body.child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .key(format!("attachment-loading-{request}"))
                .child(ui::busy_text("Reading…", k.ty.small, k))
                .child(ui::caption(name, k).truncate().grow(1.0).min_w(0.0)),
        );
    }
    for (position, (name, error)) in session.attachment_errors.iter().enumerate() {
        let dismiss = (name.clone(), error.clone());
        body = body.child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .key(format!("attachment-error-{index}-{position}"))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            ui::caption(format!("Could not attach {name}"), k)
                                .color(k.c.danger.fg)
                                .wrap(),
                        )
                        .child(ui::caption(error, k).wrap()),
                )
                .child(
                    quiet_button(&glyphs::CLOSE, "Dismiss attachment error")
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s).app.sessions[index]
                                .attachment_errors
                                .retain(|entry| entry != &dismiss);
                        })
                        .build(k)
                        .key(format!("dismiss-attachment-error-{index}-{position}")),
                ),
        );
    }
    body
}

pub(crate) fn preview_view(preview: &Preview, s: &Workspace, k: &Kit) -> El {
    let attachment = &preview.attachment;
    if let PreviewView::Image { project, viewport } = &preview.view {
        return crate::media::view(
            s,
            k,
            project,
            &attachment.label(),
            &attachment.content,
            viewport,
        );
    }
    let content = snapshot_content(attachment);
    let count = content.lines().count();
    let detail = attachment
        .start_line
        .zip(attachment.end_line)
        .map(|(start, end)| format!("Lines {start}–{end}"))
        .unwrap_or_else(|| format!("{count} line{}", if count == 1 { "" } else { "s" }));
    let copy = attachment.content.clone();
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(8.0)
        .child(crate::code_view::snapshot(
            &content,
            if attachment.kind == AttachmentKind::PullRequest {
                "pull-request.json"
            } else if attachment.kind == AttachmentKind::Paste {
                "context.md"
            } else {
                &attachment.path
            },
            attachment.start_line.unwrap_or(1),
            k,
        ))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    ui::caption(format!("Snapshot · {detail}"), k)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .children(attachment.truncated.then(|| {
                    ui::caption("Partial", k).color(k.c.warning.fg).help(
                        "Partial snapshot: only the captured content shown here will be sent.",
                    )
                }))
                .child(
                    ui::Button::new("Copy")
                        .icon(&glyphs::COPY)
                        .variant(ButtonVariant::GhostMuted)
                        .on_press_tx(move |_: &mut Workspace, tx| tx.copy(copy.clone()))
                        .build(k)
                        .key("copy-attachment-snapshot")
                        .label("Copy snapshot")
                        .help("Copy snapshot"),
                ),
        )
}

pub(crate) fn preview_header(preview: &Preview) -> (&str, &str) {
    match preview.attachment.kind {
        AttachmentKind::Image => ("Image preview", ""),
        AttachmentKind::PullRequest => ("Pull request snapshot", &preview.attachment.path),
        AttachmentKind::Paste => ("Pasted context", &preview.attachment.path),
        AttachmentKind::File => {
            let (parent, name) = preview
                .attachment
                .path
                .rsplit_once('/')
                .unwrap_or(("", &preview.attachment.path));
            (name, parent)
        }
    }
}

pub(crate) fn preview_height(preview: &Preview) -> f32 {
    match preview.view {
        PreviewView::Image { .. } => 480.0,
        PreviewView::Snapshot => {
            let lines = snapshot_content(&preview.attachment).lines().count();
            (lines as f32 * 20.0 + 24.0).clamp(84.0, 420.0) + 56.0
        }
    }
}

fn snapshot_content(attachment: &Attachment) -> String {
    if attachment.kind == AttachmentKind::PullRequest {
        serde_json::from_str::<serde_json::Value>(&attachment.content)
            .ok()
            .and_then(|value| serde_json::to_string_pretty(&value).ok())
            .unwrap_or_else(|| attachment.content.clone())
    } else {
        attachment.content.clone()
    }
}

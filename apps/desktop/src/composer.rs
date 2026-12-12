//! Session-owned editor position and previews of the exact context attached to a draft.
pub(crate) mod chrome;
mod paste;

pub(crate) use paste::attachment_symbol;
pub(crate) use paste::edit_span;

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

pub const MIN_CLEARANCE: f32 = 148.0;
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
    pub attachment: Attachment,
    view: PreviewView,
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
    menu: Option<chrome::Menu>,
}

pub fn editor(s: &Workspace, index: usize, input: El, strip_space: f32) -> El {
    let state = &live(s).composer.editors[index];
    let position = state.position.clone();

    let restored = live(s).composer.selected == Some(index);
    let pane = rune::memo::window_layout("main-pane").map_or(700.0, |r| r[3]);
    let controls = rune::memo::window_layout("composer-controls").map_or(102.0, |r| r[3]);
    let support =
        rune::memo::window_layout(&format!("composer-context-{index}")).map_or(0.0, |r| r[3]);

    let reserve = if crate::split::stacked_overview(live(s)).is_some() {
        380.
    } else if crate::split::stacked_composer(live(s)) {
        260.
    } else {
        140.
    };
    let height = (pane - controls - support - strip_space - 60.0 - (pane * 0.3).max(reserve))
        .clamp(48.0, 420.0);
    ui::composer_editor(input, 48.0, height).on_scroll_offset(move |at| {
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
    open_snapshot(l, index, attachment, format!("composer-attachment-{id}"));
}

pub(crate) fn open_snapshot(
    l: &mut crate::live::Live,
    index: usize,
    attachment: Attachment,
    trigger: String,
) {
    let view = match attachment.kind {
        AttachmentKind::Image => PreviewView::Image {
            project: l.app.sessions[index].scope.project.clone(),
            viewport: Default::default(),
        },
        AttachmentKind::File | AttachmentKind::PullRequest | AttachmentKind::Paste => {
            PreviewView::Snapshot
        }
    };
    l.panels.open_attachment(Preview { attachment, view });
    crate::panels::open_detail(l, Screen::Attachment);
    l.panels.return_focus_to(trigger);
}

pub fn sync(l: &mut crate::live::Live, tx: &mut Tx) -> bool {
    let mut changed = chrome::sync(l);
    let selected = crate::split::composer_target(l).filter(|&index| {
        l.panels.screen == Screen::Conversation
            && l.panels.placement(l.window_width.get()) != Some(crate::panels::Placement::Page)
            && !l.commands.side_editors.contains_key(&index)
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
    changed
}

pub fn attachments(s: &Workspace, k: &Kit, index: usize) -> El {
    let session = &live(s).app.sessions[index];
    let mut loading = session.loading_pastes().peekable();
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
            + if attachment.can_restore_paste() {
                24.0
            } else {
                0.0
            }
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
                        attachment_symbol(attachment, 14.0, k)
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
                .children(
                    attachment
                        .can_restore_paste()
                        .then(|| paste::restore_button(k, index, attachment)),
                )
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
    if !session.attachments.is_empty() || loading.peek().is_some() {
        body = body.child(chips.children(loading.map(|(request, kind, label)| {
            paste::loading_chip(k, index, request, kind, label, maximum.min(320.0))
        })));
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
    let content = &attachment.content;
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
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    ui::caption(detail, k)
                        .help(&attachment.path)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .children(attachment.truncated.then(|| {
                    ui::caption("Partial", k)
                        .color(k.c.warning.fg)
                        .help("Only part of the source was captured.")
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
        .child(
            crate::code_view::snapshot(
                content,
                if attachment.kind == AttachmentKind::PullRequest {
                    "pull-request.json"
                } else if attachment.kind == AttachmentKind::Paste {
                    "context.md"
                } else {
                    &attachment.path
                },
                attachment.start_line.unwrap_or(1),
                k,
            )
            .max_h((count as f32 * 20.0 + 26.0).max(64.0)),
        )
}

pub(crate) fn preview_title(preview: &Preview) -> &str {
    match preview.attachment.kind {
        AttachmentKind::File => preview
            .attachment
            .path
            .rsplit('/')
            .next()
            .unwrap_or(&preview.attachment.path),
        _ => &preview.attachment.path,
    }
}

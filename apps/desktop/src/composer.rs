//! Session-owned editor position and previews of the exact context attached to a draft.
pub(crate) mod chrome;
pub(crate) mod overlap;
mod paste;
pub(crate) mod turn;
pub(crate) mod voice;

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

#[derive(Default)]
pub(crate) struct ThreadDraft {
    pub text: rune::TextEdit,
    pub previous: rune::TextEdit,
    pub editor: Editor,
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
    overlaps: std::cell::RefCell<caelum_core::application::presentation::EditOverlaps>,
    expanded_overlap: Cell<Option<usize>>,
    pub(crate) threads: std::collections::HashMap<String, ThreadDraft>,
    pub(crate) selected: Option<chrome::Draft>,
    menu: Option<chrome::Menu>,
    voice: Option<voice::Note>,
    pub(crate) hex_available: bool,
}

pub(crate) fn message(k: &Kit, draft: &rune::TextEdit, placeholder: &str, description: &str) -> El {
    rune::text_input(draft, rune::TextStyle::new(14.0, 400.0).lh(23.0))
        .label("Message")
        .placeholder(placeholder, k.c.text_muted)
        .description(description)
        .color(k.c.text_base)
        .selection_color(crate::theme::selection(k))
        .w_full()
        .on_input_key(crate::on_key)
        .on_submit(Workspace::send)
}

pub(crate) fn editor(
    s: &Workspace,
    context: &str,
    input: El,
    strip_space: f32,
    state: &Editor,
    restored: bool,
) -> El {
    let position = state.position.clone();
    let pane = rune::memo::window_layout("main-pane").map_or(700.0, |r| r[3]);
    let controls = rune::memo::window_layout("composer-controls").map_or(102.0, |r| r[3]);
    let support = rune::memo::window_layout(context).map_or(0.0, |r| r[3]);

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
    show_snapshot(l, attachment, view, trigger);
}

fn show_snapshot(
    l: &mut crate::live::Live,
    attachment: Attachment,
    view: PreviewView,
    trigger: String,
) {
    l.panels.open_attachment(Preview { attachment, view });
    crate::panels::open_detail(l, Screen::Attachment);
    l.panels.return_focus_to(trigger);
}

pub fn sync(l: &mut crate::live::Live, tx: &mut Tx) -> bool {
    let mut changed = chrome::sync(l);
    changed |= voice::sync(l, tx);
    let selected = chrome::Draft::current(l).filter(|draft| {
        l.panels.screen == Screen::Conversation
            && l.panels.placement(l.window_width.get()) != Some(crate::panels::Placement::Page)
            && match draft {
                chrome::Draft::Session(index) => {
                    !l.commands.side_editors.contains_key(index)
                        && crate::questions::active(l, *index).is_none()
                }
                chrome::Draft::Boat(..) => crate::remote::has_draft(l),
                chrome::Draft::Home(_) => false,
            }
    });
    if l.composer.selected != selected {
        if let Some(editor) = selected.as_ref().and_then(|draft| draft.scroll_state(l)) {
            tx.scroll_to_y("composer-editor", editor.position.get().offset[1]);
        }
        l.composer.selected = selected;
        changed = true;
    }
    changed
}

pub fn attachments(s: &Workspace, k: &Kit, index: usize) -> El {
    let session = &live(s).app.sessions[index];
    let mut loading = session.loading_pastes().peekable();
    let mut body = col().w_full().gap(6.0);
    if !session.attachments.is_empty() || loading.peek().is_some() {
        let chips = attachment_chips(s, k, Some(index), &session.attachments);
        let maximum = attachment_width();
        body = body.child(chips.children(loading.map(|(request, kind, label)| {
            paste::loading_chip(k, index, request, kind, label, maximum.min(320.0))
        })));
    }
    attachment_status(s, k, index, body)
}

fn attachment_width() -> f32 {
    rune::memo::window_layout("message-composer").map_or(220.0, |r| (r[2] - 24.0).max(80.0))
}

pub(crate) fn attachment_chips(
    s: &Workspace,
    k: &Kit,
    index: Option<usize>,
    attachments: &[Attachment],
) -> El {
    let maximum = attachment_width();
    let mut chips = row().w_full().flex_wrap().gap(6.0);
    for attachment in attachments {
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
            .on_press(move |s: &mut Workspace| {
                if let Some(index) = index {
                    return open(s, index, &id);
                }
                let l = live_mut(s);
                if let Some(c) = active_thread(l)
                    && let Some(attachment) = c.attachments.iter().find(|a| a.id == id).cloned()
                {
                    show_snapshot(
                        l,
                        attachment,
                        PreviewView::Snapshot,
                        format!("composer-attachment-{id}"),
                    );
                }
            });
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
                    index
                        .filter(|_| attachment.can_restore_paste())
                        .map(|i| paste::restore_button(k, i, attachment)),
                )
                .child(
                    quiet_button(&glyphs::CLOSE, &format!("Remove {title}"))
                        .on_press(move |s: &mut Workspace| {
                            let l = live_mut(s);
                            if let Some(index) = index {
                                l.app.sessions[index].attachments.retain(|a| a.id != remove);
                            } else if let Some(c) = active_thread(l) {
                                c.attachments.retain(|a| a.id != remove);
                            }
                        })
                        .build(k)
                        .size(24.0, 28.0)
                        .key(format!("remove-attachment-{}", attachment.id)),
                ),
        );
    }
    chips
}

pub(crate) fn transcript_file(k: &Kit, key: String, file: Attachment) -> El {
    ui::inline_action(
        row()
            .w_full()
            .center_y()
            .gap(7.)
            .py(5.)
            .radius(k.radius.md)
            .child(attachment_symbol(&file, 13., k))
            .child(
                rune::text(format!(
                    "{}{}",
                    file.label(),
                    if file.truncated { " · Partial" } else { "" }
                ))
                .font(k.ty.small)
                .color(k.c.text_muted)
                .group_color(k.c.text_base)
                .truncate_middle()
                .help_when_truncated(file.label())
                .min_w(0.),
            ),
        k,
    )
    .key(key.clone())
    .label(file.label())
    .on_press(move |s: &mut Workspace| {
        show_snapshot(
            live_mut(s),
            file.clone(),
            PreviewView::Snapshot,
            key.clone(),
        );
    })
}

fn active_thread(l: &mut crate::live::Live) -> Option<&mut caelum_core::remote::Thread> {
    let chrome::Draft::Boat(id, _) = chrome::Draft::current(l)? else {
        return None;
    };
    Some(&mut l.app.remote.saved.checkouts.get_mut(&id)?.thread)
}

fn attachment_status(s: &Workspace, k: &Kit, index: usize, mut body: El) -> El {
    let session = &live(s).app.sessions[index];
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

pub(crate) fn preview_view(preview: &Preview, s: &Workspace, k: &Kit) -> crate::panels::Content {
    let attachment = &preview.attachment;
    if let PreviewView::Image { project, viewport } = &preview.view {
        return crate::media::view(
            s,
            k,
            project,
            &attachment.path,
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
        .into()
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

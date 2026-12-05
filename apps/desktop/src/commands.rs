//! Native surfaces for local commands; provider requests and results stay in core.
mod checkpoints;
mod controls;
mod dispatch;
mod fork;
mod sessions;
mod timeline;
mod usage;
pub(crate) use crate::overview::statistics::open as open_stats;
pub(crate) use usage::{
    open as open_usage, open_session as open_session_usage, view as usage_view,
};

pub(crate) use checkpoints::open as open_checkpoints;
pub(crate) use checkpoints::view as checkpoints_view;
pub(crate) use controls::{export, history, rename};
pub use dispatch::dispatch;
pub use fork::fork_key;
pub(crate) use fork::header as history_header;
use sessions::sessions;
pub use sessions::sessions_key;
pub(crate) use timeline::open as open_timeline;
use timeline::timeline;
pub use timeline::timeline_key;

use crate::context::EditMenu;
use crate::ui::Button;
use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    quiet_button, theme, ui,
};
use caelum_core::application::Task;
use caelum_protocol::StatsProvider;
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text, text_input};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};

pub struct State {
    rename: Option<controls::RenameForm>,
    fork_selected: Option<caelum_core::application::ForkBoundary>,
    pub owner: Option<usize>,
    pub stats_search: TextEdit,
    pub search: TextEdit,
    pub stats_project: Option<String>,
    pub stats_provider: Option<StatsProvider>,
    pub stats_target: Option<String>,
    pub stats_days: Option<u64>,
    pub stats_anchor: u64,
    pub stats_projects_open: bool,
    pub timeline_selected: Option<String>,
    pub timeline_current: Option<String>,
    pub timeline_bookmarked_only: bool,
    pub sessions_search: TextEdit,
    pub sessions_selected: Option<String>,
    pub side_owner: Option<usize>,
    pub side_editor: TextEdit,
    pub previous_drafts: Vec<String>,
    pub checkpoint_selected: Option<String>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            rename: None,
            fork_selected: None,
            owner: None,
            stats_search: TextEdit::new(""),
            search: TextEdit::new(""),
            stats_project: None,
            stats_provider: None,
            stats_target: None,
            stats_days: None,
            stats_anchor: 0,
            stats_projects_open: false,
            timeline_selected: None,
            timeline_current: None,
            timeline_bookmarked_only: false,
            sessions_search: TextEdit::new(""),
            sessions_selected: None,
            side_owner: None,
            side_editor: TextEdit::new(""),
            previous_drafts: Vec::new(),
            checkpoint_selected: None,
        }
    }
}

pub fn close_side(s: &mut Workspace) {
    let l = live_mut(s);
    if let Some(index) = l.commands.side_owner.take() {
        l.app.dismiss_side_question(index);
    }
    l.focus();
}
pub fn side_key(s: &mut Workspace, ev: &KeyEvent, _: &mut Tx) -> bool {
    if ev.key == Key::Escape && live(s).commands.side_owner.is_some() {
        close_side(s);
        true
    } else {
        false
    }
}
pub fn ask(s: &mut Workspace, _: &mut Tx) {
    let l = live_mut(s);
    let Some(index) = l.commands.side_owner else {
        return;
    };
    if l.app.sessions[index].attaching == 0 && l.app.ask(index, l.commands.side_editor.text.clone())
    {
        l.commands.side_editor.focused = false;
    }
}
pub fn side_view(s: &Workspace, k: &Kit, padding: f32) -> El {
    let l = live(s);
    let index = l.commands.side_owner.unwrap();
    let session = &l.app.sessions[index];
    let mut body = col()
        .w_full()
        .max_w(840.0)
        .gap(8.0)
        .padding(12.0)
        .radius(10.0)
        .border(1.0, k.c.border_base)
        .fill(k.c.bg_base)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text("Side question")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .grow(1.0),
                )
                .child(
                    quiet_button(&glyphs::CLOSE, "Close side question")
                        .on_press(close_side)
                        .build(k),
                ),
        );
    for attachment in &session.side_attachments {
        let id = attachment.id.clone();
        body = body.child(
            Button::new(format!("{} ×", attachment.label()))
                .variant(ButtonVariant::GhostMuted)
                .disabled(session.generating_side_answer())
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.sessions[index]
                        .side_attachments
                        .retain(|a| a.id != id)
                })
                .build(k),
        );
    }
    if let Some((question, answer)) = session.side_exchange() {
        body = body.child(ui::caption(
            caelum_core::application::presentation::visible_text(question),
            k,
        ));
        if session.generating_side_answer() {
            body = body.child(ui::caption("Answering independently…", k).role("status"));
        }
        if !answer.is_empty() {
            body = body.child(
                col()
                    .key("side-answer")
                    .w_full()
                    .max_h(150.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(
                        crate::diagrams::markdown(
                            s,
                            k,
                            ("side-question", session.key(), question),
                            caelum_core::application::presentation::visible_text(answer),
                        )
                        .selectable(true)
                        .render(&theme::markdown(k)),
                    ),
            );
        }
        if let Some(error) = session.side_error() {
            body = body.child(ui::caption(error, k).color(k.c.danger.fg));
        }
        if !session.generating_side_answer() {
            let copy = caelum_core::application::presentation::visible_text(answer);
            let mut actions = row().gap(8.0).child(
                Button::new("Edit question")
                    .variant(ButtonVariant::Outline)
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        l.app.sessions[index].edit_side_question();
                        l.commands.side_editor.focused = true;
                    })
                    .build(k)
                    .key("edit-side-question"),
            );
            if session.side_error().is_some() {
                actions = actions.child(
                    Button::new("Retry")
                        .variant(ButtonVariant::Contrast)
                        .on_press_tx(ask)
                        .build(k)
                        .key("retry-side-question"),
                );
            } else {
                actions = actions.child(
                    Button::new("Copy answer")
                        .icon(&glyphs::COPY)
                        .variant(ButtonVariant::Contrast)
                        .on_press_tx(move |_: &mut Workspace, tx| tx.copy(copy.clone()))
                        .build(k),
                );
            }
            body = body
                .child(ui::divider(k))
                .child(actions.w_full().justify_end());
        }
    } else {
        body = body
            .child(crate::completion::view(s, k))
            .children(
                session
                    .side_error()
                    .map(|error| ui::caption(error, k).color(k.c.danger.fg).wrap()),
            )
            .child(rune::auto_grow(
                text_input(&l.commands.side_editor, k.ty.ui)
                    .label("Question")
                    .placeholder("Ask about this session…", k.c.text_muted)
                    .color(k.c.text_base)
                    .w_full()
                    .edit_menu_changed(
                        "side-question-input",
                        |s| Some(&mut live_mut(s).commands.side_editor),
                        crate::completion::changed,
                    )
                    .on_input_key(crate::on_key)
                    .on_submit(ask),
                2,
                4,
            ))
            .child(ui::divider(k))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_between()
                    .gap(8.0)
                    .child(ui::caption("Enter to ask · Esc to close", k))
                    .child(
                        Button::new("Ask")
                            .variant(ButtonVariant::Contrast)
                            .disabled(
                                l.commands.side_editor.text.trim().is_empty()
                                    || session.attaching > 0,
                            )
                            .on_press_tx(ask)
                            .build(k),
                    ),
            );
    }
    if let Some(activity) = crate::activity::session_activity(s, index) {
        body = body.child(crate::activity::indicator(
            &activity,
            session.options.agent.as_deref(),
            k,
        ));
    }
    col().w_full().items_center().px(padding).pb(20.0).child(
        body.role("region")
            .label("Side question")
            .key("side-question")
            .focusable(true),
    )
}

pub fn view(s: &Workspace, k: &Kit, screen: Screen, layers: &mut Vec<El>) -> El {
    if screen == Screen::Stats {
        return crate::overview::statistics::view(s, k, layers);
    }
    let Some(index) = live(s).commands.owner else {
        return col();
    };
    match screen {
        Screen::Rename => controls::rename_view(s, k),
        Screen::Fork => fork::view(s, k),
        Screen::Timeline => timeline(s, k, index),
        Screen::Sessions => sessions(s, k, index),
        _ => col(),
    }
}

pub(super) fn service_status(mut body: El, s: &Workspace, k: &Kit, task: Task, cached: bool) -> El {
    let services = &live(s).app.services;
    if let Some(error) = services.error(&task) {
        body = body.child(ui::notice(
            "Couldn’t load results",
            &format!(
                "{error}{}",
                if cached {
                    " · Showing the last reported result."
                } else {
                    ""
                }
            ),
            k,
        ));
    }
    body = body.child(ui::divider(k)).child(
        row().w_full().justify_end().child(
            Button::new(if services.busy(&task) {
                "Loading…"
            } else if services.error(&task).is_some() {
                "Retry"
            } else {
                "Refresh"
            })
            .icon(&ui::REFRESH)
            .variant(ButtonVariant::Outline)
            .disabled(services.busy(&task))
            .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
            .build(k),
        ),
    );
    col()
        .key("command-results")
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body)
        .scroll_bar(k)
}

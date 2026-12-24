//! Native surfaces for local commands; provider requests and results stay in core.
mod checkpoints;
mod controls;
mod dispatch;
mod fork;
pub(crate) mod rename;
pub(crate) mod sessions;
mod timeline;
mod usage;
pub(crate) use crate::overview::statistics::open as open_stats;
pub(crate) use usage::{
    open as open_usage, open_session as open_session_usage, view as usage_view,
};

pub(crate) use checkpoints::confirmation as restore_confirmation;
pub(crate) use checkpoints::open as open_checkpoints;
pub(crate) use checkpoints::open_turn as open_turn_checkpoint;
pub(crate) use checkpoints::view as checkpoints_view;
pub(crate) use controls::{export, history};
pub use dispatch::dispatch;
pub(crate) use fork::confirmation as rewind_confirmation;
pub(crate) use timeline::open as open_timeline;
use timeline::timeline;
pub use timeline::timeline_key;
pub(crate) use timeline::{after_history_result, before_history_result};
pub(crate) use timeline::{browse as browse_turns, title as timeline_title};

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
use std::collections::HashMap;

pub struct State {
    rename: Option<rename::Form>,
    rename_title: TextEdit,
    pub stats_search: TextEdit,
    pub stats_project: Option<String>,
    pub stats_provider: Option<StatsProvider>,
    pub stats_target: Option<String>,
    pub stats_days: Option<u64>,
    pub(crate) stats_sort: crate::overview::statistics::ModelSort,
    pub stats_anchor: u64,
    pub(crate) stats_menu: Option<crate::overview::statistics::FilterMenu>,
    pub sessions: Option<sessions::Filter>,
    pub(crate) turns: Option<timeline::Browser>,
    pub side_editors: HashMap<usize, TextEdit>,
    pub previous_drafts: Vec<TextEdit>,
    checkpoints: Option<checkpoints::Browser>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            rename: None,
            rename_title: TextEdit::default(),
            stats_search: TextEdit::new(""),
            stats_project: None,
            stats_provider: None,
            stats_target: None,
            stats_days: None,
            stats_sort: Default::default(),
            stats_anchor: 0,
            stats_menu: None,
            sessions: None,
            turns: None,
            side_editors: HashMap::new(),
            previous_drafts: Vec::new(),
            checkpoints: None,
        }
    }
}

fn restore_draft(l: &mut crate::live::Live, index: usize) {
    let focused = l.drafts[index].focused;
    l.drafts[index].clone_from(&l.commands.previous_drafts[index]);
    l.drafts[index].focused = focused;
    l.app.sessions[index]
        .draft
        .clone_from(&l.drafts[index].text);
}

pub(crate) fn open_side(s: &mut Workspace, index: usize, initial: &str, tx: &mut Tx) {
    let l = live_mut(s);
    if crate::split::composer_target(l) != Some(index)
        || l.commands.side_editors.contains_key(&index)
    {
        return;
    }
    l.app.dismiss_side_question(index);
    l.commands
        .side_editors
        .insert(index, TextEdit::new(initial));
    l.focus();
    if !initial.is_empty() {
        ask(s, index, tx);
    }
}

fn close_side(s: &mut Workspace, index: usize) {
    let l = live_mut(s);
    if l.commands.side_editors.remove(&index).is_some() {
        l.app.dismiss_side_question(index);
    }
    l.focus();
}

pub fn side_key(s: &mut Workspace, ev: &KeyEvent, _: &mut Tx) -> bool {
    let l = live(s);
    if ev.key == Key::Escape
        && let Some(index) = crate::split::composer_target(l)
        && l.commands.side_editors.contains_key(&index)
    {
        close_side(s, index);
        true
    } else {
        false
    }
}
fn ask(s: &mut Workspace, index: usize, tx: &mut Tx) {
    let l = live_mut(s);
    let Some(editor) = l.commands.side_editors.get_mut(&index) else {
        return;
    };
    if l.app.ask(index, editor.text.clone()) {
        editor.focused = false;
        // The editor unmounts while the independent answer streams. Keep keyboard
        // ownership on the panel so Escape can still close it and return the draft.
        tx.focus_when_shown("side-question", false);
    }
}
pub fn side_view(s: &Workspace, k: &Kit, index: usize, padding: f32) -> El {
    let l = live(s);
    let editor = &l.commands.side_editors[&index];
    let session = &l.app.sessions[index];
    let mut body = col()
        .gap(8.0)
        .children(crate::split::composer_target_bar(s, k))
        .children(session.side_exchange().map(|_| {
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
                        .on_press(move |s: &mut Workspace| close_side(s, index))
                        .build(k),
                )
        }));
    if let Some(activity) = crate::activity::session_activity(s, index) {
        body = body.child(crate::activity::indicator(
            &activity,
            session.options.agent.as_deref(),
            k,
        ));
    }
    if !session.side_attachments.is_empty() {
        let mut chips = row().w_full().flex_wrap().gap(6.0);
        for attachment in &session.side_attachments {
            let id = attachment.id.clone();
            let label = attachment.label();
            chips = chips.child(
                Button::new(label.clone())
                    .icon(&glyphs::CLOSE)
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(session.generating_side_answer())
                    .on_press(move |s: &mut Workspace| {
                        live_mut(s).app.sessions[index]
                            .side_attachments
                            .retain(|a| a.id != id)
                    })
                    .build(k)
                    .label(format!("Remove {label}")),
            );
        }
        body = body.child(chips);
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
                    )
                    .scroll_bar(k),
            );
        }
        if let Some(error) = session.side_error() {
            body = body.child(ui::caption(error, k).color(k.c.danger.fg));
        }
        if !session.generating_side_answer() {
            let copy = caelum_core::application::presentation::visible_text(answer);
            let mut actions = row().gap(8.0).child(
                Button::new("Edit question")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        l.app.sessions[index].edit_side_question();
                        l.focus();
                    })
                    .build(k)
                    .key("edit-side-question"),
            );
            if session.side_error().is_some() {
                actions = actions.child(
                    Button::new("Retry")
                        .variant(ButtonVariant::Contrast)
                        .on_press_tx(move |s, tx| ask(s, index, tx))
                        .build(k)
                        .key("retry-side-question"),
                );
            } else if !copy.is_empty() {
                let key = format!("side-answer-copy-{index}");
                let copied = s.copy_feedback.is_active(&key, s.clock);
                actions = actions.child(
                    Button::new(if copied { "Copied" } else { "Copy answer" })
                        .icon(if copied {
                            &glyphs::CHECK
                        } else {
                            &glyphs::COPY
                        })
                        .variant(ButtonVariant::Contrast)
                        .on_press_tx(move |s: &mut Workspace, tx| {
                            crate::copy_feedback::text(s, tx, key.clone(), copy.clone());
                        })
                        .build(k)
                        .key(format!("side-answer-copy-{index}")),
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
            .child(
                rune::auto_grow(
                    text_input(editor, rune::TextStyle::new(14., 400.).lh(23.))
                        .label("Question")
                        .placeholder("Ask about this session…", k.c.text_muted)
                        .color(k.c.text_base)
                        .selection_color(k.selection())
                        .w_full()
                        .edit_menu_changed(
                            "side-question-input",
                            move |s| live_mut(s).commands.side_editors.get_mut(&index),
                            crate::completion::changed,
                        )
                        .on_input_key(crate::on_key)
                        .on_submit(move |s, tx| ask(s, index, tx)),
                    2,
                    4,
                )
                .px(6.),
            )
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(6.0)
                    .child(
                        ui::caption("Side question", k)
                            .pl(6.)
                            .grow(1.)
                            .min_w(0.)
                            .truncate(),
                    )
                    .child(
                        Button::new("Cancel")
                            .variant(ButtonVariant::GhostMuted)
                            .on_press(move |s| close_side(s, index))
                            .build(k)
                            .label("Close side question")
                            .help("Close side question · Esc"),
                    )
                    .child(
                        Button::new("Ask")
                            .variant(ButtonVariant::Contrast)
                            .disabled(editor.text.trim().is_empty() || session.attaching > 0)
                            .on_press_tx(move |s, tx| ask(s, index, tx))
                            .build(k)
                            .help("Ask side question · Enter"),
                    ),
            );
    }
    ui::composer_dock(
        s,
        body.role("region")
            .label("Side question")
            .key("side-question")
            .focusable(true),
        padding,
        k,
    )
}

pub fn view(s: &Workspace, k: &Kit, screen: Screen, layers: &mut Vec<El>) -> El {
    match screen {
        Screen::Timeline => timeline(s, k),
        Screen::Stats => crate::overview::statistics::view(s, k, layers),
        _ => col(),
    }
}

pub(crate) fn service_refresh(s: &Workspace, k: &Kit, task: Task) -> El {
    let services = &live(s).app.services;
    Button::new(if services.busy(&task) {
        "Loading…"
    } else if services.error(&task).is_some() {
        "Retry"
    } else {
        "Refresh"
    })
    .icon(&ui::REFRESH)
    .variant(ButtonVariant::GhostMuted)
    .disabled(services.busy(&task))
    .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
    .build(k)
}

pub(crate) fn service_body(mut body: El, s: &Workspace, k: &Kit, task: Task, cached: bool) -> El {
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
    body
}

pub(crate) fn service_status(body: El, s: &Workspace, k: &Kit, task: Task, cached: bool) -> El {
    service_scroll(service_body(body, s, k, task, cached), k)
}

pub(crate) fn service_scroll(body: El, k: &Kit) -> El {
    col()
        .key("command-results")
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body.self_center())
        .scroll_bar(k)
}

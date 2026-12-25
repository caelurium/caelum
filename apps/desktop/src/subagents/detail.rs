use super::{
    drawer::{RowItem, footer_row, status_label},
    summary, tabs,
};
use crate::{
    Workspace, diagrams,
    live::{Live, jump_button, live, live_mut, transcript},
    quiet_button, theme, ui,
};
use caelum_core::application::{
    EntryKind, FeedSession, Session,
    presentation::{Outcome, entry_text, entry_visible},
};
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

pub(super) const PROMPT: &str = "subagent-detail-prompt";
const SCROLL: &str = "subagent-detail-scroll";

pub(super) fn view(
    s: &Workspace,
    k: &Kit,
    origin: usize,
    item: &RowItem,
    child: Option<usize>,
    reduced: bool,
) -> El {
    let l = live(s);
    let running = item.outcome == Outcome::Running;
    let scroll = col()
        .key(SCROLL)
        .role("region")
        .label("Subagent conversation")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .items_center()
        .instant_entrances()
        .scroll(ScrollSpec {
            stick_bottom: running,
        })
        .on_scroll_tail_gap_if(24., |s: &mut Workspace, above| {
            std::mem::replace(&mut live_mut(s).subagents.tabs.above_end, above) != above
        })
        .child(conversation(s, k, item, child, reduced));

    col()
        .key(format!(
            "subagent-detail-{}-{}",
            item.owner_index, item.entry_id
        ))
        .w_full()
        .h_full()
        .min_h(0.)
        .child(header(l, k, origin, item))
        .child(ui::divider(k))
        .children(item.needs_input.then(|| {
            col()
                .w_full()
                .px(6.)
                .py(8.)
                .gap(4.)
                .child(
                    text("Waiting for input")
                        .font(k.ty.ui_medium)
                        .color(k.c.warning.fg),
                )
                .children(summary::request(l, item).map(|request| {
                    text(request)
                        .font(k.ty.ui)
                        .color(k.c.text_base)
                        .wrap_anywhere()
                        .max_lines(3)
                }))
        }))
        .child(
            col()
                .w_full()
                .grow(1.)
                .min_h(0.)
                .child(scroll.scroll_bar(k))
                .children((running && l.subagents.tabs.above_end).then(|| {
                    jump_button(SCROLL, "Scroll to end", 116., 12., k)
                        .key("subagent-detail-end")
                        .on_press(|_: &mut Workspace, tx: &mut Tx| tx.scroll_to_bottom(SCROLL))
                })),
        )
        .child(ui::divider(k))
        .child(footer(l, k, item))
}

fn conversation(s: &Workspace, k: &Kit, item: &RowItem, child: Option<usize>, reduced: bool) -> El {
    let session = child.map(|i| &live(s).app.sessions[i]);
    let entries = session.map_or(&[][..], |c| c.conversation.entries.as_slice());
    // History can arrive after the recorded report. Keep it readable until
    // the transcript has a reply, then show the conversation just once.
    let report = (!item.output.trim().is_empty()
        && !entries
            .iter()
            .rev()
            .any(|e| e.kind() == EntryKind::Assistant && entry_visible(e)))
    .then_some(item.output.as_str());
    let error = (!item.error.trim().is_empty())
        .then_some(item.error.as_str())
        .or_else(|| session?.error.as_deref())
        .or_else(|| Some(session?.conversation.failure.notice()?.message.as_str()))
        .or(report.filter(|_| item.outcome == Outcome::Failure));
    let failed = error.is_some() || item.outcome == Outcome::Failure;
    let mut body = col().w_full().max_w(theme::READING_WIDTH);
    if failed {
        body = body.child(
            col()
                .w_full()
                .px(6.)
                .py(8.)
                .gap(4.)
                .child(text("Error").font(k.ty.ui_medium).color(k.c.danger.fg))
                .children(error.map(|e| markdown(s, k, item, "error", e))),
        );
    }
    if !item.prompt.trim().is_empty() {
        body = body.child(prompt(s, k, item, &item.prompt));
    } else if session.is_some_and(|c| c.next_cursor().is_none())
        && let Some(first) = entries.first().filter(|e| e.kind() == EntryKind::User)
    {
        body = body.child(prompt(s, k, item, &entry_text(first)));
    }
    if let Some(index) = child {
        body = body.child(transcript::subagent_rows(s, k, index, reduced));
    }
    if let Some(report) = report.filter(|r| Some(*r) != error) {
        body = body.child(
            col()
                .w_full()
                .px(6.)
                .py(12.)
                .child(markdown(s, k, item, "report", report)),
        );
    } else if !failed && !item.needs_input && entries.iter().all(|e| e.kind() == EntryKind::User) {
        let fallback = if session.is_some_and(Session::loading) {
            "Loading activity…"
        } else if item.outcome == Outcome::Running {
            "Working…"
        } else {
            "No recorded output."
        };
        body = body.child(ui::caption(fallback, k).padding(6.));
    }
    body
}

fn markdown(s: &Workspace, k: &Kit, item: &RowItem, kind: &str, value: &str) -> El {
    let owner = item.owner_index;
    diagrams::linked(
        diagrams::transcript(s, k, kind, owner, &item.entry_id, summary::report(value)),
        FeedSession::Local(owner),
    )
    .selectable(true)
    .render(&theme::markdown(k))
}

fn prompt(s: &Workspace, k: &Kit, item: &RowItem, value: &str) -> El {
    let open = live(s).subagents.tabs.prompt_expanded();
    let mut line = row()
        .w_full()
        .h(28.)
        .px(12.)
        .gap(8.)
        .center_y()
        .child(ui::disclosure(open, k).size(18., 18.).mx(-3.))
        .child(
            text("Task")
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .group_color(k.c.text_base),
        );
    if !open && let Some(preview) = summary::snippet(value) {
        line = line.child(ui::caption(preview, k).min_w(0.).grow(1.).truncate());
    }
    let toggle = ui::inline_action(line, k)
        .key(PROMPT)
        .label("Task")
        .expanded(open)
        .press_on_return()
        .on_press(move |s: &mut Workspace, tx: &mut Tx| {
            if !open {
                tx.release_stick_bottom(PROMPT);
            }
            tx.keep_on_screen(PROMPT);
            live_mut(s).subagents.tabs.toggle_prompt();
        });
    col().w_full().py(6.).child(toggle).children(open.then(|| {
        col()
            .w_full()
            .px(6.)
            .py(6.)
            .child(markdown(s, k, item, "task", value))
    }))
}

fn header(l: &Live, k: &Kit, origin: usize, item: &RowItem) -> El {
    let parent = item.owner_index;
    let mut header = row()
        .w_full()
        .center_y()
        .gap(6.)
        .pb(8.)
        .child(
            quiet_button(&ui::BACK, "Back to subagents")
                .on_press(tabs::list)
                .build(k)
                .key("subagent-detail-back"),
        )
        .child(summary::mark(l, item, k))
        .child(
            text(&item.description)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .help_when_truncated(&item.description)
                .truncate()
                .min_w(0.)
                .grow(1.),
        );
    if item.can_stop() {
        let id = item.entry_id.clone();
        header = header.child(
            ui::Button::new("Stop")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.stop_subagent(parent, &id);
                })
                .build(k)
                .h(24.)
                .px(8.)
                .key("subagent-detail-stop"),
        );
    }
    if item.session_id.is_some() {
        let id = item.entry_id.clone();
        let open =
            move |s: &mut Workspace, tx: &mut Tx| super::open_child(s, origin, parent, &id, tx);
        header = header.child(if item.needs_input {
            ui::Button::new("Respond")
                .variant(ButtonVariant::Contrast)
                .on_press_tx(open)
                .build(k)
                .h(24.)
                .px(8.)
                .key("subagent-detail-respond")
        } else {
            quiet_button(&ui::EXTERNAL, "Open session")
                .on_press(open)
                .build(k)
                .key("subagent-detail-open")
        });
    }
    header
}

fn footer(l: &Live, k: &Kit, item: &RowItem) -> El {
    let model = summary::model(l, item);
    let mut status = status_label(item).to_owned();
    if !item.timing.is_empty() {
        status.push_str(if status == "Completed" {
            " in "
        } else {
            " · "
        });
        status.push_str(&summary::duration(item));
    }
    footer_row()
        .key("subagent-detail-footer")
        .child(
            ui::caption(model, k)
                .help_when_truncated(model)
                .truncate()
                .min_w(0.)
                .grow(1.),
        )
        .child(ui::caption(status, k))
}

use super::{
    drawer::{RowItem, status_label},
    summary,
};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    ui,
};
use caelum_core::application::{
    EntryKind, Session,
    presentation::{Outcome, Tool, entry_text, entry_visible},
};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

const MAX_RECENT_TOOLS: usize = 8;

pub(super) fn view(s: &Workspace, k: &Kit, origin: usize, item: &RowItem) -> El {
    let l = live(s);
    let child = item.child_index.map(|index| &l.app.sessions[index]);
    let mut body = col().w_full().gap(16.).px(6.).py(12.);
    if item.needs_input
        && let Some(request) = summary::request(l, item)
    {
        body = body.child(section("Waiting for input", &request, k.c.warning.fg, k));
    }
    let prompt = summary::plain(&item.prompt);
    if !prompt.is_empty() {
        body = body.child(section("Task", &prompt, k.c.text_base, k));
    }
    let error = summary::plain(&item.error);
    if !error.is_empty() {
        body = body.child(section("Error", &error, k.c.danger.fg, k));
    }
    let activity = child.and_then(|child| activity(l, child, k));
    let has_steps = activity.is_some();
    body = body.children(activity);

    let output = output(item, child);
    if !output.is_empty() && output != error {
        body = body.child(section("Output", &output, k.c.text_base, k));
    } else if !has_steps && error.is_empty() && !item.needs_input {
        let fallback = if child.is_some_and(Session::loading) {
            "Loading activity…"
        } else if item.outcome == Outcome::Running {
            "Working…"
        } else {
            "No recorded output."
        };
        body = body.child(ui::caption(fallback, k));
    }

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
        .child(
            col()
                .key("subagent-detail-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(body)
                .scroll_bar(k),
        )
}

// The list excerpt is bounded. Detail shows the full recorded result or the
// latest visible reply while the child is still writing it.
fn output(item: &RowItem, child: Option<&Session>) -> String {
    let report = summary::plain(&item.output);
    if item.outcome != Outcome::Running && !report.is_empty() {
        return report;
    }
    child
        .and_then(|child| {
            child
                .conversation
                .entries
                .iter()
                .rev()
                .filter(|entry| entry.kind() == EntryKind::Assistant && entry_visible(entry))
                .map(|entry| summary::plain(&entry_text(entry)))
                .find(|text| !text.is_empty())
        })
        .unwrap_or(report)
}

fn header(l: &Live, k: &Kit, origin: usize, item: &RowItem) -> El {
    let parent = item.owner_index;
    let mut meta = format!("{} · {}", summary::model(l, item), status_label(item));
    if !item.timing.is_empty() {
        meta.push_str(" · ");
        meta.push_str(&summary::duration(item));
    }
    let mut header = row()
        .w_full()
        .center_y()
        .gap(6.)
        .pl(6.)
        .pb(10.)
        .child(summary::mark(l, item, k))
        .child(
            ui::caption(&meta, k)
                .help_when_truncated(meta)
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
        let (label, variant, key) = if item.needs_input {
            (
                "Respond",
                ButtonVariant::Contrast,
                "subagent-detail-respond",
            )
        } else {
            (
                "Open session",
                ButtonVariant::GhostMuted,
                "subagent-detail-open",
            )
        };
        header = header.child(
            ui::Button::new(label)
                .variant(variant)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    super::open_child(s, origin, parent, &id, tx)
                })
                .build(k)
                .h(24.)
                .px(8.)
                .key(key),
        );
    }
    header
}

fn section(label: &str, value: &str, color: rune::Color, k: &Kit) -> El {
    col()
        .w_full()
        .gap(4.)
        .child(ui::group_heading(label, k))
        .child(
            text(value.trim())
                .font(k.ty.ui)
                .color(color)
                .wrap_anywhere()
                .selectable(true),
        )
}

fn activity(l: &Live, child: &Session, k: &Kit) -> Option<El> {
    let now = l.subagents.displayed_at();
    let tools: Vec<_> = child
        .conversation
        .entries
        .iter()
        .rev()
        .filter(|entry| entry.kind() == EntryKind::Tool)
        .take(MAX_RECENT_TOOLS)
        .collect();
    if tools.is_empty() {
        return None;
    }
    let mut steps = col()
        .w_full()
        .gap(5.)
        .child(ui::group_heading("Activity", k));
    for entry in tools.into_iter().rev() {
        let tool = Tool::from_entry(entry, now);
        l.subagents.show_timer(now, tool.outcome, &tool.timing);
        let ink = match tool.outcome {
            Outcome::Running => k.c.text_accent,
            Outcome::Success => k.c.success.fg,
            Outcome::Failure => k.c.danger.fg,
            Outcome::Interrupted => k.c.warning.fg,
            _ => k.c.text_muted,
        };
        let label = if tool.summary.is_empty() {
            tool.name
        } else {
            format!("{} · {}", tool.name, tool.summary)
        };
        steps = steps.child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(ui::status_dot(ink))
                .child(
                    text(&label)
                        .font(k.ty.small)
                        .color(k.c.text_base)
                        .help_when_truncated(label)
                        .truncate()
                        .min_w(0.)
                        .grow(1.),
                )
                .child(ui::caption(tool.timing, k)),
        );
    }
    Some(steps)
}

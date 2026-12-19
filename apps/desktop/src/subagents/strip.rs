use super::drawer::{
    RowItem, build_item, collect_composer_items, open, order_tasks, short_model, status_color,
    status_label,
};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use caelum_core::application::{Entry, EntryKind, presentation::Outcome};
use rune::{El, Key, ScrollSpec, Span, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, ScrollBarStyle};
use std::collections::HashSet;
use std::ops::Range;

const BATCH_THRESHOLD: usize = 3;
const TRANSCRIPT_PREVIEW_LIMIT: usize = 6;
const TASK_HEIGHT: f32 = 28.;
const TOGGLE: &str = "subagents-composer-toggle";
const COUNTS: &str = "subagents-composer-counts";

fn composer_items(mut items: Vec<RowItem>) -> (Vec<RowItem>, usize) {
    // Joins can reference the same child as its launch. Put requests first
    // and prefer the running launch when both reference it.
    items.sort_by_key(|item| (!item.needs_input, item.outcome != Outcome::Running));
    let mut children = HashSet::new();
    let mut completed = 0;
    items.retain(|item| {
        if item
            .session_id
            .as_ref()
            .is_some_and(|id| !children.insert(id.clone()))
        {
            return false;
        }
        if item.outcome == Outcome::Running || item.needs_input {
            return true;
        }
        completed += usize::from(item.outcome == Outcome::Success);
        false
    });
    (items, completed)
}

/// Shows running tasks and children waiting on a live request from a resumed turn.
pub fn composer_strip(s: &Workspace, k: &Kit, index: usize) -> Option<El> {
    let l = live(s);
    if l.panels.overlay() == Some(crate::panels::Screen::Subagents)
        && l.subagents.owner == Some(index)
    {
        return None;
    }
    let session = l.app.sessions.get(index)?;
    if !l.caches.rows.borrow_mut().has_subagents(index, session) {
        return None;
    }
    let current_now = l.subagents.displayed_at();
    let (mut items, completed) = composer_items(collect_composer_items(s, index, current_now));
    if items.is_empty() {
        return None;
    }
    if items.len() == 1 && completed == 0 {
        let item = items.remove(0);
        if !item.needs_input {
            l.subagents
                .show_timer(current_now, item.outcome, &item.timing);
        }
        return Some(single_strip(k, index, item));
    }

    let expanded = l.subagents.composer_expanded.contains(&index);
    let toggle = summary_button(k, &items, completed, expanded)
        .key(TOGGLE)
        .on_press(move |s: &mut Workspace| {
            let expanded = &mut live_mut(s).subagents.composer_expanded;
            if !expanded.remove(&index) {
                expanded.insert(index);
            }
        });
    let can_stop = items.iter().any(RowItem::can_stop);
    let header = row()
        .w_full()
        .center_y()
        .gap(4.)
        .child(toggle)
        .children(can_stop.then(|| {
            action("Stop all", k, move |s| {
                live_mut(s).app.stop_all_subagents(index);
            })
            .key("subagents-composer-stop-all")
        }))
        .child(action("Inspect all", k, move |s| open(s, index)).key("subagents-composer-inspect"));
    let mut strip = col().key("subagents-composer-strip").w_full().child(header);
    if expanded {
        // Give the transcript a line back in short panes. Cap in whole rows
        // so the first waiting task never shares a clipped line with the next.
        let visible = if rune::memo::window_layout("main-pane").is_some_and(|r| r[3] < 680.) {
            3.
        } else {
            4.
        };
        let rows = col()
            .key(format!("subagents-composer-list-{index}"))
            .w_full()
            .pl(18.)
            .max_h(visible * TASK_HEIGHT)
            .role("region")
            .label("Active subagents")
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .children(items.into_iter().map(|item| {
                let detail = if item.needs_input {
                    ui::caption("Waiting", k).color(k.c.warning.fg)
                } else {
                    l.subagents
                        .show_timer(current_now, item.outcome, &item.timing);
                    ui::metadata(&item.timing, k)
                };
                let key = format!("subagent-task-{}-{}", item.owner_index, item.entry_id);
                let status = status_label(&item);
                task_row(k, index, item, detail)
                    .key(key)
                    .description(status)
                    .h(TASK_HEIGHT)
                    .focus_ring(1.5, -1.5, k.c.border_focus)
            }))
            .scroll_bar_styled(ScrollBarStyle::from_kit(k).webkit_parts(6., 1., 2.));
        strip = strip.child(rows).on_key(move |s: &mut Workspace, ev, tx| {
            if ev.key != Key::Escape {
                return false;
            }
            live_mut(s).subagents.composer_expanded.remove(&index);
            tx.focus(TOGGLE, true);
            true
        });
    }
    Some(strip.child(ui::divider(k).mt(4.)))
}

fn action(label: &str, k: &Kit, press: impl Fn(&mut Workspace) + 'static) -> El {
    ui::Button::new(label)
        .variant(ButtonVariant::GhostMuted)
        .on_press(press)
        .build(k)
        .h(24.)
        .px(6.)
        .self_center()
}

fn summary_button(k: &Kit, items: &[RowItem], completed: usize, expanded: bool) -> El {
    let width = rune::memo::window_layout_with(COUNTS, |r| r[2]);
    let fits =
        |s: &str| width.is_none_or(|w| rune::text::measure(s, &[], k.ty.small_medium, None).0 <= w);
    let waiting = items.iter().any(|i| i.needs_input);
    let roles = nested_roles(items);
    let active = summary_text(items);
    let mut label = match (&roles, waiting) {
        (Some(roles), true) => format!("{roles} · {active}"),
        (Some(roles), false) => roles.clone(),
        (None, true) => format!("{} subagents · {active}", items.len() + completed),
        (None, false) if items.len() == 1 => "1 subagent running".into(),
        (None, false) => format!("{} subagents running", items.len()),
    };

    // Show whole phrases, in priority order: requests, live work, then history.
    let visible_roles = roles.as_deref().filter(|r| !waiting && fits(r));
    let mut more = roles.is_some() && visible_roles.is_none();
    let mut shown = visible_roles.unwrap_or(&active).to_owned();
    if completed > 0 {
        let suffix = format!(" · {completed} completed");
        label.push_str(&suffix);
        let full = format!("{shown}{suffix}");
        if fits(&full) {
            shown = full;
        } else {
            more = true;
        }
    }
    if waiting
        && !fits(&shown)
        && let Some(end) = shown.find(" · ")
    {
        shown.truncate(end);
        more = true;
    }
    let mut counts = text(&shown)
        .key(COUNTS)
        .font(k.ty.small_medium)
        .color(k.c.text_muted)
        .group_color(k.c.text_base)
        .truncate()
        .grow(1.)
        .min_w(0.);
    if waiting {
        let end = shown.find('·').unwrap_or(shown.len());
        counts = counts.spans(vec![Span::new(0, end).color(k.c.warning.fg)]);
    }
    let disclosure = ui::composer_disclosure(k, expanded)
        .grow(1.)
        .label(&label)
        .child(
            icon(&ui::SUBAGENTS, 14.)
                .color(k.c.icon_muted)
                .group_color(k.c.icon_base)
                .a11y_hidden(),
        );
    if more {
        disclosure.help(label).help_above().child(counts)
    } else {
        disclosure.child(counts.help_when_truncated(label).help_above())
    }
}

/// A single active child needs no count, disclosure or card: keep its name,
/// status and the two direct actions on one quiet composer row.
fn single_strip(k: &Kit, index: usize, item: RowItem) -> El {
    let parent = item.owner_index;
    let status = status_label(&item);
    let detail = if item.timing.is_empty() || item.needs_input {
        status.to_owned()
    } else {
        format!("{status} · {}", item.timing)
    };
    let stop = item.can_stop().then(|| {
        let stop_id = item.entry_id.clone();
        action("Stop", k, move |s| {
            live_mut(s).app.stop_subagent(parent, &stop_id);
        })
        .key("subagents-composer-stop")
    });
    let status = ui::caption(&detail, k).color(if item.needs_input {
        k.c.warning.fg
    } else {
        k.c.text_muted
    });
    let task = task_row(k, index, item, status)
        .key("subagents-composer-task")
        .description(detail)
        .grow(1.)
        .min_w(0.)
        .px(6.);
    let line = row()
        .w_full()
        .center_y()
        .gap(4.0)
        .child(task)
        .children(stop)
        .child(action("Inspect", k, move |s| open(s, index)).key("subagents-composer-inspect"));
    col()
        .key("subagents-composer-strip")
        .w_full()
        .gap(4.0)
        .child(line)
        .child(ui::divider(k))
}

/// Each virtual row represents one entry or a run of consecutive subagent calls.
pub fn transcript_rows(entries: &[Entry]) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut start = 0;
    std::iter::from_fn(move || {
        entries.get(start)?;
        let run = entries[start..]
            .iter()
            .take_while(|e| {
                e.kind() == EntryKind::Tool && e.name == "subagent" && e.media.is_empty()
            })
            .count();
        let end = start + if run >= BATCH_THRESHOLD { run } else { 1 };
        let row = start..end;
        start = end;
        Some(row)
    })
}

pub fn batch_view(s: &Workspace, k: &Kit, index: usize, entries: &[Entry]) -> El {
    let entry = &entries[0];
    let current_now = live(s).subagents.displayed_at();
    let mut items: Vec<RowItem> = entries
        .iter()
        .enumerate()
        .filter_map(|(order, e)| build_item(s, index, 0, order, e, current_now))
        .collect();
    let disclosure = format!("batch-{}", live(s).app.sessions[index].transcript_id(entry));
    let expanded = live(s).expanded.contains(&(index, disclosure.clone()));
    order_tasks(&mut items);
    let title = if items.len() == 1 {
        "1 subagent".into()
    } else {
        format!("{} subagents", items.len())
    };
    let summary = summary_text(&items);
    let header = super::disclosure_row(k)
        .child(text(&title).font(k.ty.small_medium).color(k.c.text_base))
        .child(
            ui::caption(&summary, k)
                .help_when_truncated(&summary)
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .child(ui::disclosure(expanded, k))
        .label(title)
        .description(&summary);
    let mut group = col()
        .w_full()
        .key(format!("subagent-batch-{index}-{}", entry.id))
        .child(row().w_full().child(super::disclosure_button(
            header, k, index, disclosure, expanded, None,
        )));
    if !expanded {
        return group;
    }
    let hidden = items.len().saturating_sub(TRANSCRIPT_PREVIEW_LIMIT);
    let inspect = if hidden > 0 {
        format!("Inspect all (+{hidden})")
    } else {
        "Inspect all".into()
    };
    let actions = row().center_y().pl(19.0).child(
        ui::Button::new(inspect)
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| open(s, index))
            .build(k)
            .h(24.0)
            .px(8.0)
            .key(format!("subagent-batch-open-{index}-{}", entry.id)),
    );

    for item in items.into_iter().take(TRANSCRIPT_PREVIEW_LIMIT) {
        live(s)
            .subagents
            .show_timer(current_now, item.outcome, &item.timing);
        group = group.child(compact_row(k, index, item));
    }
    group.child(actions)
}

fn summary_text(items: &[RowItem]) -> String {
    let mut parts = Vec::new();
    for status in [
        "Waiting",
        "Running",
        "Completed",
        "Failed",
        "Cancelled",
        "Finished",
    ] {
        let count = items
            .iter()
            .filter(|item| status_label(item) == status)
            .count();
        if count > 0 {
            parts.push(format!("{count} {}", status.to_lowercase()));
        }
    }
    parts.join(" · ")
}

fn nested_roles(items: &[RowItem]) -> Option<String> {
    let nested = items.iter().filter(|i| i.depth > 0).count();
    let top = items.len() - nested;
    if nested > 0 && top > 0 {
        let orchestrators = items
            .iter()
            .filter(|i| {
                i.depth == 0
                    && i.agent
                        .eq_ignore_ascii_case(caelum_core::opencode::ORCHESTRATOR_AGENT_ID)
            })
            .count();
        if orchestrators == top {
            return Some(format!(
                "{top} Orchestrator{} · {nested} worker{}",
                if top == 1 { "" } else { "s" },
                if nested == 1 { "" } else { "s" }
            ));
        }
        return Some(format!(
            "{top} subagent{} · {nested} nested",
            if top == 1 { "" } else { "s" }
        ));
    }
    None
}

fn compact_row(k: &Kit, index: usize, item: RowItem) -> El {
    let meta = match (item.model.as_deref(), item.timing.is_empty()) {
        (Some(m), false) => format!("{} · {} · {}", item.agent, short_model(m), item.timing),
        (Some(m), true) => format!("{} · {}", item.agent, short_model(m)),
        (None, false) => format!("{} · {}", item.agent, item.timing),
        (None, true) => item.agent.clone(),
    };
    let status = status_label(&item);
    let detail = ui::caption(&meta, k)
        .help_when_truncated(&meta)
        .truncate()
        .max_w(160.0);
    task_row(k, index, item, detail)
        .description(status)
        .help(status)
}

fn task_row(k: &Kit, index: usize, item: RowItem, detail: El) -> El {
    let parent = item.owner_index;
    let indent = 12.0 + 14.0 * item.depth.min(3) as f32;
    let ink = status_color(&item, k);
    let open_id = item.entry_id;
    let inner = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .pl(indent)
        .pr(12.0)
        .py(6.0)
        .radius(6.0)
        .child(ui::status_dot(ink))
        .child(
            text(&item.description)
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .group_color(k.c.text_base)
                .help_when_truncated(&item.description)
                .help_above()
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .child(detail);
    if item.session_id.is_some() {
        ui::inline_action(inner, k)
            .label(format!("Open subagent {}", item.description))
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                super::open_child(s, index, parent, &open_id, tx)
            })
    } else {
        inner
    }
}

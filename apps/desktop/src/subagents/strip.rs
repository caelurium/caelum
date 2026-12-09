use super::drawer::{
    RowItem, build_item, collect_composer_items, open, short_model, status_color, status_label,
};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use caelum_core::application::{
    Entry, EntryKind,
    presentation::{Outcome, now},
};
use rune::{El, col, row, text};
use rune_kit::{ButtonVariant, Kit};
use std::collections::HashSet;
use std::ops::Range;

const BATCH_THRESHOLD: usize = 3;
const INLINE_PREVIEW_LIMIT: usize = 6;

fn composer_items(mut items: Vec<RowItem>) -> (Vec<RowItem>, usize) {
    // Joins can reference the same child as its launch. Give actionable rows
    // the inline slots and prefer the running launch when both reference it.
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
    let (mut items, completed) = composer_items(collect_composer_items(s, index, now()));
    if items.is_empty() {
        return None;
    }
    if items.len() == 1 && completed == 0 {
        return Some(single_strip(k, index, items.remove(0)));
    }

    let expanded = live(s).subagents.composer_expanded.contains(&index);
    let waiting = items.iter().filter(|i| i.needs_input).count();
    let accent = if waiting > 0 {
        k.c.warning.fg
    } else {
        k.c.text_accent
    };
    let heading = strip_heading(&items, waiting);
    let mut summary = Vec::new();
    if waiting > 0 {
        summary.push(format!("{waiting} waiting"));
        let running = items.len() - waiting;
        if running > 0 {
            summary.push(format!("{running} running"));
        }
    }
    if completed > 0 {
        summary.push(format!("{completed} completed"));
    }
    let summary = summary.join(" · ");
    let label = if summary.is_empty() {
        heading.clone()
    } else {
        format!("{heading} · {summary}")
    };

    let toggle = k
        .interactive(
            row()
                .min_w(0.0)
                .grow(1.0)
                .center_y()
                .gap(7.0)
                .px(4.0)
                .py(2.0)
                .radius(5.0)
                .child(ui::disclosure(expanded, k))
                .child(
                    text(&heading)
                        .font(k.ty.small_medium)
                        .color(accent)
                        .truncate()
                        .min_w(0.0),
                )
                .children(
                    (!summary.is_empty()).then(|| ui::caption(&summary, k).truncate().shrink()),
                ),
        )
        .role("button")
        .label(&label)
        .help(&label)
        .expanded(expanded)
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .key("subagents-composer-toggle")
        .on_press(move |s: &mut Workspace| {
            let expanded = &mut live_mut(s).subagents.composer_expanded;
            if !expanded.remove(&index) {
                expanded.insert(index);
            }
        });

    let hidden = items.len().saturating_sub(INLINE_PREVIEW_LIMIT);
    let inspect = if expanded && hidden > 0 {
        format!("Inspect all (+{hidden})")
    } else {
        "Inspect all".into()
    };
    let inspecting = live(s).panels.overlay() == Some(crate::panels::Screen::Subagents)
        && live(s).subagents.owner == Some(index);
    let can_stop = items.iter().any(|i| i.outcome == Outcome::Running);
    let actions = row()
        .center_y()
        .gap(4.0)
        .children(can_stop.then(|| {
            ui::Button::new("Stop all")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.stop_all_subagents(index);
                })
                .build(k)
                .h(22.0)
                .px(7.0)
                .key("subagents-composer-stop-all")
        }))
        .children((!inspecting).then(|| {
            ui::Button::new(inspect)
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| open(s, index))
                .build(k)
                .h(22.0)
                .px(8.0)
                .key("subagents-composer-inspect")
        }));

    let mut strip = col()
        .key("subagents-composer-strip")
        .w_full()
        .px(4.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(4.0)
                .min_h(32.0)
                .child(toggle)
                .child(actions),
        );

    if expanded {
        let mut rows = col().w_full().py(3.0).gap(2.0);
        for item in items.into_iter().take(INLINE_PREVIEW_LIMIT) {
            let detail = if item.needs_input {
                ui::caption("Waiting", k).color(k.c.warning.fg)
            } else {
                ui::caption(&item.timing, k)
            };
            rows = rows.child(task_row(k, index, item, detail));
        }
        strip = strip.child(ui::divider(k)).child(rows);
    }

    Some(strip.child(ui::divider(k)))
}

/// A single active child needs no count, disclosure or card: keep its name,
/// status and the two direct actions on one quiet composer row.
fn single_strip(k: &Kit, index: usize, item: RowItem) -> El {
    let parent = item.owner_index;
    let status = status_label(&item);
    let detail = if item.timing.is_empty() {
        status.to_owned()
    } else {
        format!("{status} · {}", item.timing)
    };
    let label = format!("{} · {detail}", item.description);
    let ink = status_color(&item, k);
    let stop = (item.outcome == Outcome::Running && item.session_id.is_some()).then(|| {
        let stop_id = item.entry_id.clone();
        ui::Button::new("Stop")
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| {
                live_mut(s).app.stop_subagent(parent, &stop_id);
            })
            .build(k)
            .h(24.0)
            .px(8.0)
            .key("subagents-composer-stop")
    });
    let line = row()
        .w_full()
        .center_y()
        .gap(4.0)
        .px(4.0)
        .min_h(28.0)
        .label(&label)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(7.0)
                .child(
                    rune::el()
                        .size(6.0, 6.0)
                        .radius(3.0)
                        .fill(ink)
                        .a11y_hidden(),
                )
                .child(
                    text(&item.description)
                        .font(k.ty.small_medium)
                        .color(k.c.text_base)
                        .help(&item.description)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                )
                .child(
                    ui::caption(&detail, k)
                        .color(if item.needs_input {
                            k.c.warning.fg
                        } else {
                            k.c.text_muted
                        })
                        .shrink(),
                ),
        )
        .children(stop)
        .child(
            ui::Button::new("Inspect")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| open(s, index))
                .build(k)
                .h(24.0)
                .px(8.0)
                .key("subagents-composer-inspect"),
        );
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
    let current_now = now();
    let mut items: Vec<RowItem> = entries
        .iter()
        .enumerate()
        .filter_map(|(order, e)| build_item(s, index, 0, order, e, current_now))
        .collect();
    let disclosure = format!("batch-{}", live(s).app.sessions[index].transcript_id(entry));
    let expanded = live(s).expanded.contains(&(index, disclosure.clone()));
    let title = format!("{} subagents", items.len());
    let summary = summary_text(&items);
    let header = super::disclosure_row(k)
        .child(text(&title).font(k.ty.small_medium).color(k.c.text_base))
        .child(ui::caption(&summary, k).truncate().min_w(0.0).grow(1.0))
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
    let hidden = items.len().saturating_sub(INLINE_PREVIEW_LIMIT);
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

    items.sort_by_key(RowItem::sort_rank);
    for item in items.into_iter().take(INLINE_PREVIEW_LIMIT) {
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

fn strip_heading(items: &[RowItem], waiting: usize) -> String {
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
            return format!(
                "{top} orchestrator{} · {nested} worker{}",
                if top == 1 { "" } else { "s" },
                if nested == 1 { "" } else { "s" }
            );
        }
        return format!(
            "{top} subagent{} · {nested} nested",
            if top == 1 { "" } else { "s" }
        );
    }
    format!(
        "{} subagent{}{}",
        items.len(),
        if items.len() == 1 { "" } else { "s" },
        if waiting == 0 { " running" } else { "" },
    )
}

fn compact_row(k: &Kit, index: usize, item: RowItem) -> El {
    let meta = match (item.model.as_deref(), item.timing.is_empty()) {
        (Some(m), false) => format!("{} · {} · {}", item.agent, short_model(m), item.timing),
        (Some(m), true) => format!("{} · {}", item.agent, short_model(m)),
        (None, false) => format!("{} · {}", item.agent, item.timing),
        (None, true) => item.agent.clone(),
    };
    let status = status_label(&item);
    let detail = ui::caption(&meta, k).help(&meta).truncate().max_w(160.0);
    task_row(k, index, item, detail)
        .description(status)
        .help(status)
}

fn task_row(k: &Kit, index: usize, item: RowItem, detail: El) -> El {
    let parent = item.owner_index;
    let indent = 12.0 + 14.0 * item.depth as f32;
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
        .child(
            rune::el()
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(ink)
                .a11y_hidden(),
        )
        .child(
            text(&item.description)
                .font(k.ty.small_medium)
                .color(k.c.text_base)
                .help(&item.description)
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .child(detail);
    if item.session_id.is_some() {
        k.interactive(inner)
            .role("button")
            .label(format!("Open subagent {}", item.description))
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press_tx(move |s: &mut Workspace, tx| {
                super::open_child(s, index, parent, &open_id, tx)
            })
    } else {
        inner
    }
}

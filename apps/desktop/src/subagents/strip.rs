use super::drawer::{
    Counts, RowItem, build_item, collect_items, open, progress_bar, short_model, status_color,
    status_label,
};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::application::{Entry, EntryKind, presentation::now};
use rune::{El, ScrollSpec, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

const BATCH_THRESHOLD: usize = 3;
const INLINE_PREVIEW_LIMIT: usize = 6;

pub fn composer_expanded(l: &Live, index: usize) -> bool {
    l.subagents.composer_expanded.contains(&index)
}

/// Docked above the composer while subagents are running or waiting for input.
pub fn composer_strip(s: &Workspace, k: &Kit, index: usize) -> Option<El> {
    let l = live(s);
    l.app.sessions.get(index)?;
    let current_now = now();
    let items = collect_items(s, index, current_now);
    let counts = Counts::from_items(&items);
    if counts.running == 0 && counts.waiting == 0 {
        return None;
    }

    let expanded = l.subagents.composer_expanded.contains(&index);
    let accent = if counts.waiting > 0 {
        k.c.warning.fg
    } else {
        k.c.text_accent
    };
    let summary = summary_text(&counts);
    let heading = strip_heading(&items, &counts);

    let toggle = k
        .interactive(
            row()
                .min_w(0.0)
                .grow(1.0)
                .center_y()
                .gap(7.0)
                .py(2.0)
                .child(icon(&ui::SUBAGENTS, 14.0).color(accent).a11y_hidden())
                .child(text(&heading).font(k.ty.small_medium).color(k.c.text_base))
                .child(ui::caption(&summary, k).truncate().min_w(0.0).grow(1.0))
                .child(ui::disclosure(expanded, k)),
        )
        .role("button")
        .label(format!("{heading}, {summary}"))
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

    let mut actions = row().center_y().gap(6.0);
    if counts.running > 0 {
        actions = actions.child(
            ui::Button::new("Stop all")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.stop_all_subagents(index);
                })
                .build(k)
                .h(22.0)
                .px(7.0)
                .key("subagents-composer-stop-all"),
        );
    }
    actions = actions.child(
        ui::Button::new("Inspect all")
            .variant(ButtonVariant::Outline)
            .on_press(open)
            .build(k)
            .h(22.0)
            .px(8.0)
            .key("subagents-composer-inspect"),
    );

    let mut card = col()
        .key("subagents-composer-strip")
        .w_full()
        .radius(8.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .px(10.0)
                .py(6.0)
                .child(toggle)
                .child(actions),
        )
        .child(progress_bar(counts.completed, counts.total, accent, k));

    if expanded {
        let shown = items.len().min(INLINE_PREVIEW_LIMIT);
        let hidden = items.len().saturating_sub(shown);
        let mut list = col().w_full();
        for (i, item) in items.into_iter().take(shown).enumerate() {
            if i > 0 {
                list = list.child(ui::divider(k));
            }
            list = list.child(compact_row(k, item));
        }
        card = card.child(
            col()
                .w_full()
                .max_h(168.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list)
                .scroll_bar(k),
        );
        if hidden > 0 {
            card = card.child(more_footer(hidden, k));
        }
    }

    Some(card)
}

/// Collapse runs of 3+ consecutive subagent calls in the transcript into one
/// compact summary card with a progress bar and inline preview.
pub fn batch_view(s: &Workspace, k: &Kit, index: usize, entry: &Entry) -> Option<El> {
    let entries = &live(s).app.sessions[index].conversation.entries;
    let pos = entries.iter().position(|e| e.id == entry.id)?;
    let is_subagent = |e: &Entry| e.kind() == EntryKind::Tool && e.name == "subagent";
    let mut start = pos;
    while start > 0 && is_subagent(&entries[start - 1]) {
        start -= 1;
    }
    let mut end = pos + 1;
    while end < entries.len() && is_subagent(&entries[end]) {
        end += 1;
    }
    if end - start < BATCH_THRESHOLD {
        return None;
    }
    if pos != start {
        return Some(rune::el().size(0.0, 0.0));
    }

    let current_now = now();
    let mut items: Vec<RowItem> = entries[start..end]
        .iter()
        .enumerate()
        .filter_map(|(order, e)| build_item(s, index, 0, order, e, current_now))
        .collect();
    let counts = Counts::from_items(&items);
    items.sort_by_key(RowItem::sort_rank);

    let mut header_actions = row().center_y().gap(6.0);
    if counts.running > 0 {
        header_actions = header_actions.child(
            ui::Button::new("Stop all")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.stop_all_subagents(index);
                })
                .build(k)
                .h(24.0)
                .px(8.0)
                .key(format!("subagent-batch-stop-{index}-{}", entry.id)),
        );
    }
    header_actions = header_actions.child(
        ui::Button::new("Inspect all")
            .variant(ButtonVariant::Outline)
            .on_press(open)
            .build(k)
            .h(24.0)
            .px(8.0)
            .key(format!("subagent-batch-open-{index}-{}", entry.id)),
    );

    let accent = if counts.waiting > 0 {
        k.c.warning.fg
    } else if counts.running > 0 {
        k.c.text_accent
    } else if counts.failed > 0 {
        k.c.danger.fg
    } else {
        k.c.success.fg
    };

    let mut card = col()
        .w_full()
        .radius(9.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .key(format!("subagent-batch-{index}-{}", entry.id))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .px(12.0)
                .py(9.0)
                .child(icon(&ui::SUBAGENTS, 14.0).color(accent).a11y_hidden())
                .child(
                    text(format!("{} subagents", counts.total))
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                )
                .child(
                    ui::caption(summary_text(&counts), k)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                )
                .child(header_actions),
        )
        .child(progress_bar(counts.completed, counts.total, accent, k));

    let shown = items.len().min(INLINE_PREVIEW_LIMIT);
    let hidden = items.len().saturating_sub(shown);
    let mut list = col().w_full();
    for (i, item) in items.into_iter().take(shown).enumerate() {
        if i > 0 {
            list = list.child(ui::divider(k));
        }
        list = list.child(compact_row(k, item));
    }
    card = card.child(list);

    if hidden > 0 {
        card = card.child(more_footer(hidden, k));
    }

    Some(card)
}

fn summary_text(counts: &Counts) -> String {
    let mut parts = Vec::new();
    if counts.waiting > 0 {
        parts.push(format!("{} waiting", counts.waiting));
    }
    if counts.running > 0 {
        parts.push(format!("{} running", counts.running));
    }
    if counts.completed > 0 {
        parts.push(format!("{} completed", counts.completed));
    }
    if counts.failed > 0 {
        parts.push(format!("{} failed", counts.failed));
    }
    parts.join(" · ")
}

fn more_footer(hidden: usize, k: &Kit) -> El {
    col().w_full().child(ui::divider(k)).child(
        k.interactive(
            row().w_full().center_y().px(12.0).py(6.0).child(
                ui::caption(
                    format!("+{hidden} more — open Subagents drawer to inspect all"),
                    k,
                )
                .color(k.c.text_accent),
            ),
        )
        .role("button")
        .label(format!("Show {hidden} more subagents"))
        .focusable(true)
        .on_press(open),
    )
}

fn strip_heading(items: &[RowItem], counts: &Counts) -> String {
    let nested = items.iter().filter(|i| i.depth > 0).count();
    if nested > 0 {
        let top = items.len().saturating_sub(nested);
        let orchestrators = items
            .iter()
            .filter(|i| {
                i.depth == 0
                    && i.agent
                        .eq_ignore_ascii_case(caelum_core::opencode::ORCHESTRATOR_AGENT_ID)
            })
            .count();
        if orchestrators == top && top > 0 {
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
        "{} subagent{}",
        counts.total,
        if counts.total == 1 { "" } else { "s" }
    )
}

fn compact_row(k: &Kit, item: RowItem) -> El {
    let parent = item.owner_index;
    let indent = 12.0 + 14.0 * item.depth as f32;
    let ink = status_color(&item, k);
    let open_id = item.entry_id.clone();
    let has_child = item.session_id.is_some();
    let meta = match (item.model.as_deref(), item.timing.is_empty()) {
        (Some(m), false) => format!("{} · {} · {}", item.agent, short_model(m), item.timing),
        (Some(m), true) => format!("{} · {}", item.agent, short_model(m)),
        (None, false) => format!("{} · {}", item.agent, item.timing),
        (None, true) => item.agent.clone(),
    };
    let inner = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .pl(indent)
        .pr(12.0)
        .py(7.0)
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
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .child(ui::caption(meta, k).truncate())
        .child(text(status_label(&item)).font(k.ty.small).color(ink));
    if has_child {
        k.interactive(inner)
            .role("button")
            .label(format!("Open subagent {}", item.description))
            .focusable(true)
            .on_press(move |s: &mut Workspace| {
                let l = live_mut(s);
                if l.app.open_subagent(parent, &open_id).is_some() {
                    l.sync_editors();
                    l.panels.screen = Screen::Conversation;
                    l.panels.set_overlay(None);
                }
            })
    } else {
        inner
    }
}

use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::application::{
    Entry, EntryKind,
    presentation::{Outcome, Tool, excerpt, latest_message, now},
    subagents,
};
use rune::{El, ScrollSpec, TextEdit, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::collections::HashSet;

const BATCH_THRESHOLD: usize = 3;
const INLINE_PREVIEW_LIMIT: usize = 6;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    NeedsInput,
    Running,
    Completed,
    Failed,
}

#[derive(Default)]
pub struct State {
    pub filter: Filter,
    pub search: TextEdit,
    pub expanded: HashSet<String>,
}

pub fn open(s: &mut Workspace) {
    let l = live_mut(s);
    l.subagents.filter = Filter::All;
    l.subagents.search.clear();
    l.subagents.search.focused = true;
    l.panels.set_overlay(Some(Screen::Subagents));
}

pub fn trigger(s: &Workspace, index: usize, k: &Kit) -> Option<El> {
    let app = &live(s).app;
    let session = app.sessions.get(index)?;
    let total = subagents::count(&session.conversation.entries);
    if total == 0 {
        return None;
    }
    let running = subagents::running(&session.conversation.entries);
    let waiting = app.subagent_input_count(index);
    let (label, ink, dot) = if waiting > 0 {
        (
            format!(
                "{waiting} subagent{} waiting",
                if waiting == 1 { "" } else { "s" }
            ),
            k.c.warning.fg,
            true,
        )
    } else if running > 0 {
        (
            if running == total {
                format!(
                    "{running} subagent{} running",
                    if running == 1 { "" } else { "s" }
                )
            } else {
                format!("{running}/{total} subagents")
            },
            k.c.text_accent,
            true,
        )
    } else {
        (
            format!("{total} subagent{}", if total == 1 { "" } else { "s" }),
            k.c.text_muted,
            false,
        )
    };
    let pill = k
        .interactive(
            row()
                .center_y()
                .gap(5.0)
                .h(26.0)
                .px(8.0)
                .radius(6.0)
                .fill(k.alpha(ink, if dot { 0.12 } else { 0.08 }))
                .children(dot.then(|| {
                    rune::el()
                        .size(5.0, 5.0)
                        .radius(2.5)
                        .fill(ink)
                        .a11y_hidden()
                }))
                .child(icon(&ui::SUBAGENTS, 13.0).color(ink).a11y_hidden())
                .child(text(&label).font(k.ty.small_medium).color(ink)),
        )
        .role("button")
        .label(&label)
        .help("Inspect all subagents in this session")
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .key("subagents-trigger")
        .on_press(open);
    Some(pill)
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
    let len = end - start;
    if len < BATCH_THRESHOLD {
        return None;
    }
    if pos != start {
        return Some(rune::el().size(0.0, 0.0));
    }

    let current_now = now();
    let mut items: Vec<RowItem> = entries[start..end]
        .iter()
        .enumerate()
        .filter_map(|(order, e)| build_item(s, index, order, e, current_now))
        .collect();
    let counts = Counts::from_items(&items);
    items.sort_by_key(RowItem::sort_rank);

    let mut summary_parts = Vec::new();
    if counts.waiting > 0 {
        summary_parts.push(format!("{} waiting", counts.waiting));
    }
    if counts.running > 0 {
        summary_parts.push(format!("{} running", counts.running));
    }
    if counts.completed > 0 {
        summary_parts.push(format!("{} completed", counts.completed));
    }
    if counts.failed > 0 {
        summary_parts.push(format!("{} failed", counts.failed));
    }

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
                    ui::caption(summary_parts.join(" · "), k)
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
        list = list.child(compact_batch_row(k, index, item));
    }
    card = card.child(list);

    if hidden > 0 {
        card = card.child(ui::divider(k)).child(
            k.interactive(
                row().w_full().center_y().px(12.0).py(7.0).child(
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
        );
    }

    Some(card)
}

fn compact_batch_row(k: &Kit, parent: usize, item: RowItem) -> El {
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
        .px(12.0)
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

struct Counts {
    total: usize,
    waiting: usize,
    running: usize,
    completed: usize,
    failed: usize,
}

impl Counts {
    fn from_items(items: &[RowItem]) -> Self {
        Self {
            total: items.len(),
            waiting: items.iter().filter(|i| i.needs_input).count(),
            running: items
                .iter()
                .filter(|i| i.outcome == Outcome::Running)
                .count(),
            completed: items
                .iter()
                .filter(|i| i.outcome == Outcome::Success)
                .count(),
            failed: items
                .iter()
                .filter(|i| matches!(i.outcome, Outcome::Failure | Outcome::Interrupted))
                .count(),
        }
    }
}

struct RowItem {
    order: usize,
    entry_id: String,
    agent: String,
    description: String,
    model: Option<String>,
    session_id: Option<String>,
    outcome: Outcome,
    timing: String,
    error: String,
    output: String,
    needs_input: bool,
    preview: Option<String>,
}

impl RowItem {
    fn matches(&self, filter: Filter, query: &str) -> bool {
        let status_ok = match filter {
            Filter::All => true,
            Filter::NeedsInput => self.needs_input,
            Filter::Running => self.outcome == Outcome::Running,
            Filter::Completed => self.outcome == Outcome::Success,
            Filter::Failed => matches!(self.outcome, Outcome::Failure | Outcome::Interrupted),
        };
        if !status_ok {
            return false;
        }
        if query.is_empty() {
            return true;
        }
        let haystack = format!(
            "{} {} {}",
            self.description,
            self.agent,
            self.model.as_deref().unwrap_or_default()
        )
        .to_lowercase();
        haystack.contains(query)
    }

    fn sort_rank(&self) -> (u8, std::cmp::Reverse<usize>) {
        let bucket = if self.needs_input {
            0
        } else if self.outcome == Outcome::Running {
            1
        } else if matches!(self.outcome, Outcome::Failure | Outcome::Interrupted) {
            2
        } else {
            3
        };
        (bucket, std::cmp::Reverse(self.order))
    }
}

fn build_item(
    s: &Workspace,
    index: usize,
    order: usize,
    entry: &Entry,
    current_now: u64,
) -> Option<RowItem> {
    let l = live(s);
    let task = subagents::Subagent::from_entry(entry)?;
    let tool = Tool::from_entry(entry, current_now);
    let needs_input = task
        .session_id
        .as_deref()
        .is_some_and(|id| l.app.subagent_needs_input(index, id));
    let preview = task.session_id.as_deref().and_then(|id| {
        let child_idx = l.app.subagent_session(index, id)?;
        if let Some(question) = crate::questions::preview(l, child_idx) {
            return Some(format!("Question · {question}"));
        }
        let child = &l.app.sessions[child_idx];
        if let Some((_, latest)) = latest_message(&child.conversation.entries) {
            return Some(excerpt(&latest));
        }
        child.error.as_deref().map(excerpt)
    });
    Some(RowItem {
        order,
        entry_id: entry.id.clone(),
        agent: task.agent,
        description: task.description,
        model: task.model,
        session_id: task.session_id,
        outcome: tool.outcome,
        timing: tool.timing,
        error: tool.error,
        output: tool.output,
        needs_input,
        preview,
    })
}

fn status_label(item: &RowItem) -> &'static str {
    if item.needs_input {
        "Waiting"
    } else {
        match item.outcome {
            Outcome::Running => "Running",
            Outcome::Success => "Completed",
            Outcome::Failure => "Failed",
            Outcome::Interrupted => "Cancelled",
            _ => "Finished",
        }
    }
}

fn status_color(item: &RowItem, k: &Kit) -> rune::Color {
    if item.needs_input {
        k.c.warning.fg
    } else {
        match item.outcome {
            Outcome::Running => k.c.text_accent,
            Outcome::Success => k.c.success.fg,
            Outcome::Failure => k.c.danger.fg,
            Outcome::Interrupted => k.c.warning.fg,
            _ => k.c.text_muted,
        }
    }
}

fn short_model(model: &str) -> &str {
    model.rsplit_once('/').map_or(model, |(_, name)| name)
}

fn progress_bar(completed: usize, total: usize, fill: rune::Color, k: &Kit) -> El {
    let ratio = if total == 0 {
        0.0
    } else {
        (completed as f32 / total as f32).clamp(0.0, 1.0)
    };
    let mut track = row().w_full().h(2.5).fill(k.c.layer_02);
    if ratio > 0.0 {
        track = track.child(rune::el().h(2.5).grow(ratio).fill(fill));
    }
    if ratio < 1.0 {
        track = track.child(rune::el().h(2.5).grow(1.0 - ratio));
    }
    track
}

pub fn panel(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(index) = l.app.selected else {
        return ui::caption("Select a session to inspect its subagents.", k);
    };
    let session = &l.app.sessions[index];
    let current_now = now();
    let mut items: Vec<RowItem> = session
        .conversation
        .entries
        .iter()
        .filter(|e| e.kind() == EntryKind::Tool && e.name == "subagent")
        .enumerate()
        .filter_map(|(order, entry)| build_item(s, index, order, entry, current_now))
        .collect();

    if items.is_empty() {
        return ui::caption("This session has not spawned any subagents yet.", k);
    }

    let counts = Counts::from_items(&items);
    items.sort_by_key(RowItem::sort_rank);
    let filter = l.subagents.filter;
    let query = l.subagents.search.text.trim().to_lowercase();
    let visible: Vec<_> = items
        .into_iter()
        .filter(|item| item.matches(filter, &query))
        .collect();

    let accent = if counts.waiting > 0 {
        k.c.warning.fg
    } else if counts.running > 0 {
        k.c.text_accent
    } else if counts.failed > 0 {
        k.c.danger.fg
    } else {
        k.c.success.fg
    };

    let mut toolbar = row().w_full().center_y().gap(8.0);
    let mut filters = ui::segmented_track(k);
    let tabs: &[(Filter, String, &str)] = &[
        (
            Filter::All,
            format!("All ({})", counts.total),
            "subagent-filter-all",
        ),
        (
            Filter::NeedsInput,
            format!("Waiting ({})", counts.waiting),
            "subagent-filter-waiting",
        ),
        (
            Filter::Running,
            format!("Running ({})", counts.running),
            "subagent-filter-running",
        ),
        (
            Filter::Completed,
            format!("Completed ({})", counts.completed),
            "subagent-filter-completed",
        ),
        (
            Filter::Failed,
            format!("Failed ({})", counts.failed),
            "subagent-filter-failed",
        ),
    ];
    for &(tab, ref label, key) in tabs {
        if tab == Filter::NeedsInput && counts.waiting == 0 && filter != Filter::NeedsInput {
            continue;
        }
        if tab == Filter::Failed && counts.failed == 0 && filter != Filter::Failed {
            continue;
        }
        filters = filters.child(
            ui::segment(label, filter == tab, k)
                .key(key)
                .on_press(move |s: &mut Workspace| live_mut(s).subagents.filter = tab),
        );
    }
    toolbar = toolbar.child(filters).child(rune::el().grow(1.0));
    if counts.running > 0 {
        toolbar = toolbar.child(
            ui::Button::new(format!("Stop all ({})", counts.running))
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.stop_all_subagents(index);
                })
                .build(k)
                .h(28.0)
                .px(10.0)
                .key("subagent-drawer-stop-all"),
        );
    }

    let search = ui::field(
        &l.subagents.search,
        "Filter subagents",
        "Search by task, agent or model…",
        k,
    )
    .edit_menu("subagent-search", |s| {
        Some(&mut live_mut(s).subagents.search)
    });

    let mut list = col()
        .w_full()
        .radius(8.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base);
    if visible.is_empty() {
        list = list.child(ui::caption("No subagents match this filter.", k).padding(12.0));
    } else {
        for (i, item) in visible.into_iter().enumerate() {
            if i > 0 {
                list = list.child(ui::divider(k));
            }
            list = list.child(render_row(s, k, index, item));
        }
    }

    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(8.0)
        .child(progress_bar(counts.completed, counts.total, accent, k))
        .child(toolbar)
        .child(search)
        .child(
            col()
                .key("subagents-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list)
                .scroll_bar(k),
        )
}

fn render_row(s: &Workspace, k: &Kit, parent: usize, item: RowItem) -> El {
    let l = live(s);
    let expanded = l.subagents.expanded.contains(&item.entry_id);
    let ink = status_color(&item, k);
    let meta = match (item.model.as_deref(), item.timing.is_empty()) {
        (Some(m), false) => format!("{} · {} · {}", item.agent, short_model(m), item.timing),
        (Some(m), true) => format!("{} · {}", item.agent, short_model(m)),
        (None, false) => format!("{} · {}", item.agent, item.timing),
        (None, true) => item.agent.clone(),
    };

    let mut actions = row().center_y().gap(4.0);
    if item.session_id.is_some() {
        let peek_id = item.entry_id.clone();
        actions = actions.child(
            ui::Button::new(if expanded { "Hide" } else { "Peek" })
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    if !l.subagents.expanded.remove(&peek_id) {
                        l.subagents.expanded.insert(peek_id.clone());
                        l.app.peek_subagent(parent, &peek_id);
                        l.sync_editors();
                    }
                })
                .build(k)
                .h(24.0)
                .px(7.0)
                .key(format!("subagent-drawer-peek-{}", item.entry_id)),
        );
        if item.outcome == Outcome::Running {
            let stop_id = item.entry_id.clone();
            actions = actions.child(
                ui::Button::new("Stop")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(move |s: &mut Workspace| {
                        live_mut(s).app.stop_subagent(parent, &stop_id);
                    })
                    .build(k)
                    .h(24.0)
                    .px(7.0)
                    .key(format!("subagent-drawer-stop-{}", item.entry_id)),
            );
        }
        let open_id = item.entry_id.clone();
        actions = actions.child(
            ui::Button::new(if item.needs_input { "Respond" } else { "Open" })
                .variant(if item.needs_input {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::Outline
                })
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    if l.app.open_subagent(parent, &open_id).is_some() {
                        l.sync_editors();
                        l.panels.screen = Screen::Conversation;
                        l.panels.set_overlay(None);
                    }
                })
                .build(k)
                .h(24.0)
                .px(8.0)
                .key(format!("subagent-drawer-open-{}", item.entry_id)),
        );
    }

    let mut container = col()
        .w_full()
        .gap(4.0)
        .px(12.0)
        .py(8.0)
        .key(format!("subagent-drawer-row-{}", item.entry_id))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    rune::el()
                        .size(6.0, 6.0)
                        .radius(3.0)
                        .fill(ink)
                        .a11y_hidden(),
                )
                .child(
                    col()
                        .min_w(0.0)
                        .grow(1.0)
                        .gap(1.0)
                        .child(
                            text(&item.description)
                                .font(k.ty.small_medium)
                                .color(k.c.text_base)
                                .truncate(),
                        )
                        .child(ui::caption(meta, k).truncate()),
                )
                .child(text(status_label(&item)).font(k.ty.small).color(ink))
                .child(actions),
        );

    if !item.error.is_empty() {
        container = container.child(
            ui::caption(excerpt(&item.error), k)
                .color(k.c.danger.fg)
                .pl(14.0),
        );
    } else if expanded {
        let body = item
            .preview
            .or_else(|| (!item.output.is_empty()).then(|| excerpt(&item.output)))
            .unwrap_or_else(|| "Loading child activity…".into());
        container = container.child(ui::caption(body, k).color(k.c.text_base).pl(14.0).wrap());
    } else if let Some(preview) = item.preview.filter(|_| item.needs_input) {
        container = container.child(
            ui::caption(preview, k)
                .color(k.c.warning.fg)
                .pl(14.0)
                .truncate(),
        );
    }

    container
}

use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::application::{
    presentation::{Outcome, Tool, excerpt, latest_message, now},
    subagents,
};
use rune::{El, ScrollSpec, TextEdit, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::collections::HashSet;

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
                .child(icon(&ui::AGENT, 13.0).color(ink).a11y_hidden())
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

pub fn panel(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(index) = l.app.selected else {
        return ui::caption("Select a session to inspect its subagents.", k);
    };
    let session = &l.app.sessions[index];
    let current_now = now();
    let mut items: Vec<RowItem> = subagents::all(&session.conversation.entries)
        .enumerate()
        .map(|(order, (entry, task))| {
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
            RowItem {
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
            }
        })
        .collect();

    if items.is_empty() {
        return ui::caption("This session has not spawned any subagents yet.", k);
    }

    let total = items.len();
    let waiting_count = items.iter().filter(|i| i.needs_input).count();
    let running_count = items
        .iter()
        .filter(|i| i.outcome == Outcome::Running)
        .count();
    let completed_count = items
        .iter()
        .filter(|i| i.outcome == Outcome::Success)
        .count();
    let failed_count = items
        .iter()
        .filter(|i| matches!(i.outcome, Outcome::Failure | Outcome::Interrupted))
        .count();

    items.sort_by_key(RowItem::sort_rank);
    let filter = l.subagents.filter;
    let query = l.subagents.search.text.trim().to_lowercase();
    let visible: Vec<_> = items
        .into_iter()
        .filter(|item| item.matches(filter, &query))
        .collect();

    let mut filters = ui::segmented_track(k);
    let tabs: &[(Filter, String, &str)] = &[
        (Filter::All, format!("All ({total})"), "subagent-filter-all"),
        (
            Filter::NeedsInput,
            format!("Waiting ({waiting_count})"),
            "subagent-filter-waiting",
        ),
        (
            Filter::Running,
            format!("Running ({running_count})"),
            "subagent-filter-running",
        ),
        (
            Filter::Completed,
            format!("Completed ({completed_count})"),
            "subagent-filter-completed",
        ),
        (
            Filter::Failed,
            format!("Failed ({failed_count})"),
            "subagent-filter-failed",
        ),
    ];
    for &(tab, ref label, key) in tabs {
        if tab == Filter::NeedsInput && waiting_count == 0 && filter != Filter::NeedsInput {
            continue;
        }
        if tab == Filter::Failed && failed_count == 0 && filter != Filter::Failed {
            continue;
        }
        filters = filters.child(
            ui::segment(label, filter == tab, k)
                .key(key)
                .on_press(move |s: &mut Workspace| live_mut(s).subagents.filter = tab),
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

    let mut rows = col().w_full().gap(6.0);
    if visible.is_empty() {
        rows = rows.child(ui::caption("No subagents match this filter.", k).py(12.0));
    } else {
        for item in visible {
            rows = rows.child(render_row(s, k, index, item));
        }
    }

    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .child(filters)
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
                .child(rows)
                .scroll_bar(k),
        )
}

fn render_row(s: &Workspace, k: &Kit, parent: usize, item: RowItem) -> El {
    let l = live(s);
    let expanded = l.subagents.expanded.contains(&item.entry_id);
    let (status_label, ink) = if item.needs_input {
        ("Needs input", k.c.warning.fg)
    } else {
        match item.outcome {
            Outcome::Running => ("Running", k.c.text_accent),
            Outcome::Success => ("Completed", k.c.success.fg),
            Outcome::Failure => ("Failed", k.c.danger.fg),
            Outcome::Interrupted => ("Cancelled", k.c.warning.fg),
            _ => ("Finished", k.c.text_muted),
        }
    };
    let status_pill = row()
        .center_y()
        .gap(4.0)
        .px(6.0)
        .py(2.0)
        .radius(5.0)
        .fill(k.alpha(ink, 0.12))
        .child(text(status_label).font(k.ty.small).color(ink));

    let mut meta = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(ui::caption(&item.agent, k));
    if let Some(model) = &item.model {
        meta = meta.child(ui::caption(format!("· {model}"), k).truncate());
    }
    if !item.timing.is_empty() {
        meta = meta.child(ui::caption(format!("· {}", item.timing), k));
    }

    let mut action_row = row().center_y().gap(6.0);
    if item.session_id.is_some() {
        let peek_id = item.entry_id.clone();
        action_row = action_row.child(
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
                .px(8.0)
                .key(format!("subagent-drawer-peek-{}", item.entry_id)),
        );
        if item.outcome == Outcome::Running {
            let stop_id = item.entry_id.clone();
            action_row = action_row.child(
                ui::Button::new("Stop")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        l.app.stop_subagent(parent, &stop_id);
                    })
                    .build(k)
                    .h(24.0)
                    .px(8.0)
                    .key(format!("subagent-drawer-stop-{}", item.entry_id)),
            );
        }
        let open_id = item.entry_id.clone();
        action_row = action_row.child(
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

    let mut card = col()
        .w_full()
        .gap(5.0)
        .padding(10.0)
        .radius(8.0)
        .fill(k.c.layer_01)
        .border(
            1.0,
            if item.needs_input {
                k.alpha(k.c.warning.fg, 0.35)
            } else {
                k.c.border_base
            },
        )
        .key(format!("subagent-drawer-row-{}", item.entry_id))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(&item.description)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                )
                .child(status_pill),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(meta.grow(1.0).min_w(0.0))
                .child(action_row),
        );

    if !item.error.is_empty() {
        card = card.child(ui::caption(excerpt(&item.error), k).color(k.c.danger.fg));
    } else if expanded {
        let body = item
            .preview
            .or_else(|| (!item.output.is_empty()).then(|| excerpt(&item.output)))
            .unwrap_or_else(|| "Loading child activity…".into());
        card = card
            .child(ui::divider(k))
            .child(ui::caption(body, k).color(k.c.text_base).wrap());
    } else if let Some(preview) = item.preview.filter(|_| item.needs_input) {
        card = card.child(ui::caption(preview, k).color(k.c.warning.fg).truncate());
    }

    card
}

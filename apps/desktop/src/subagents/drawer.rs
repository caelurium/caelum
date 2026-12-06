use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::application::{
    Entry, EntryKind, Session,
    presentation::{Outcome, Tool, excerpt, latest_assistant_message, now},
    subagents,
};
use rune::{El, ScrollSpec, TextEdit, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::collections::{HashMap, HashSet};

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
    pub(super) owner: Option<usize>,
    pub filter: Filter,
    pub search: TextEdit,
    expanded: HashMap<(usize, String), usize>,
    pub(super) return_to: HashMap<usize, usize>,
    pub composer_expanded: HashSet<usize>,
}

impl State {
    pub(crate) fn peeking(&self, index: usize) -> bool {
        self.expanded.values().any(|child| *child == index)
    }
}

pub fn open(s: &mut Workspace, index: usize) {
    let l = live_mut(s);
    l.subagents.owner = Some(index);
    l.subagents.expanded.clear();
    l.subagents.filter = Filter::All;
    l.subagents.search.clear();
    l.subagents.search.focused = true;
    crate::panels::open_detail(l, Screen::Subagents);
    l.panels.focus_route("subagent-search");
}

pub(super) struct Counts {
    pub total: usize,
    pub waiting: usize,
    pub running: usize,
    pub completed: usize,
    pub failed: usize,
}

impl Counts {
    pub(super) fn from_items(items: &[RowItem]) -> Self {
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

pub(super) struct RowItem {
    pub owner_index: usize,
    pub depth: usize,
    pub order: usize,
    pub entry_id: String,
    pub agent: String,
    pub description: String,
    pub model: Option<String>,
    pub session_id: Option<String>,
    pub outcome: Outcome,
    pub timing: String,
    pub error: String,
    pub output: String,
    pub needs_input: bool,
    pub preview: Option<String>,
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

    pub(super) fn sort_rank(&self) -> (u8, std::cmp::Reverse<usize>) {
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

pub(super) fn collect_items(s: &Workspace, root_index: usize, current_now: u64) -> Vec<RowItem> {
    let mut visited = HashSet::new();
    let mut out = Vec::new();
    collect_tree(s, root_index, 0, current_now, &mut visited, &mut out);
    out
}

fn collect_tree(
    s: &Workspace,
    owner_index: usize,
    depth: usize,
    current_now: u64,
    visited: &mut HashSet<usize>,
    out: &mut Vec<RowItem>,
) {
    if !visited.insert(owner_index) {
        return;
    }
    let l = live(s);
    let Some(session) = l.app.sessions.get(owner_index) else {
        return;
    };
    let mut siblings: Vec<RowItem> = session
        .conversation
        .entries
        .iter()
        .filter(|e| e.kind() == EntryKind::Tool && e.name == "subagent")
        .enumerate()
        .filter_map(|(order, entry)| build_item(s, owner_index, depth, order, entry, current_now))
        .collect();
    siblings.sort_by_key(RowItem::sort_rank);
    for item in siblings {
        let child_idx = item
            .session_id
            .as_deref()
            .and_then(|id| l.app.subagent_session(owner_index, id));
        out.push(item);
        if let Some(child_idx) = child_idx {
            collect_tree(s, child_idx, depth + 1, current_now, visited, out);
        }
    }
}

fn resumed_after_launch(child: &Session, launch: &Entry) -> bool {
    child.working()
        && !child.disconnected
        && !child.stopping()
        && child.last_activity.is_some_and(|active| {
            launch.metadata["ended"]
                .as_u64()
                .is_none_or(|ended| active > ended)
        })
}

pub(super) fn build_item(
    s: &Workspace,
    index: usize,
    depth: usize,
    order: usize,
    entry: &Entry,
    current_now: u64,
) -> Option<RowItem> {
    let l = live(s);
    let task = subagents::Subagent::from_entry(entry)?;
    let tool = Tool::from_entry(entry, current_now);
    let child_index = task
        .session_id
        .as_deref()
        .and_then(|id| l.app.subagent_session(index, id));
    let owner = &l.app.sessions[index];
    let needs_input = owner
        .previous_scope(entry)
        .is_none_or(|scope| scope == &owner.scope)
        && task
            .session_id
            .as_deref()
            .is_some_and(|id| l.app.subagent_needs_input(index, id))
        && (tool.outcome == Outcome::Running
            || child_index
                .is_some_and(|child| resumed_after_launch(&l.app.sessions[child], entry)));
    let preview = child_index.and_then(|child_idx| {
        if needs_input && let Some(question) = crate::questions::preview(l, child_idx) {
            return Some(format!("Question · {question}"));
        }
        let child = &l.app.sessions[child_idx];
        latest_assistant_message(&child.conversation.entries)
            .or_else(|| child.error.as_deref().map(excerpt))
    });
    Some(RowItem {
        owner_index: index,
        depth,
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

pub(super) fn status_label(item: &RowItem) -> &'static str {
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

pub(super) fn status_color(item: &RowItem, k: &Kit) -> rune::Color {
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

pub(super) fn short_model(model: &str) -> &str {
    model.rsplit_once('/').map_or(model, |(_, name)| name)
}

pub(super) fn progress_bar(completed: usize, total: usize, fill: rune::Color, k: &Kit) -> El {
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
    let Some(index) = l.subagents.owner else {
        return ui::caption("Select a session to inspect its subagents.", k);
    };
    let current_now = now();
    let items = collect_items(s, index, current_now);

    if items.is_empty() {
        return ui::caption("This session has not spawned any subagents yet.", k);
    }

    let counts = Counts::from_items(&items);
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

    let mut toolbar = row().w_full().center_y().gap(6.0).child(
        ui::caption(&l.app.sessions[index].title, k)
            .min_w(0.0)
            .grow(1.0)
            .truncate(),
    );
    let mut filters = row().w_full().flex_wrap().gap(2.0);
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

    let search = ui::search_field(
        &l.subagents.search,
        "Filter subagents",
        "Search by task, agent or model…",
        k,
    )
    .edit_menu("subagent-search", |s| {
        Some(&mut live_mut(s).subagents.search)
    })
    .on_input_key(crate::on_key);

    let mut list = col().w_full();
    if visible.is_empty() {
        list = list.child(ui::caption("No subagents match this filter.", k).padding(12.0));
    } else {
        for (i, item) in visible.into_iter().enumerate() {
            if i > 0 {
                list = list.child(ui::divider(k));
            }
            list = list.child(render_row(s, k, item));
        }
    }

    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(8.0)
        .child(toolbar)
        .child(progress_bar(counts.completed, counts.total, accent, k))
        .child(search)
        .child(filters)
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

fn render_row(s: &Workspace, k: &Kit, item: RowItem) -> El {
    let parent = item.owner_index;
    let indent = 4.0 + 12.0 * item.depth.min(3) as f32;
    let l = live(s);
    let key = (parent, item.entry_id.clone());
    let expanded = l.subagents.expanded.contains_key(&key);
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
                    if l.subagents.expanded.remove(&key).is_none()
                        && let Some(child) = l.app.peek_subagent(parent, &peek_id)
                    {
                        l.subagents.expanded.insert(key.clone(), child);
                        l.sync_editors();
                    }
                })
                .build(k)
                .h(24.0)
                .px(7.0)
                .key(format!("subagent-drawer-peek-{parent}-{}", item.entry_id)),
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
                    .key(format!("subagent-drawer-stop-{parent}-{}", item.entry_id)),
            );
        }
        let open_id = item.entry_id.clone();
        let origin = l.subagents.owner.unwrap_or(parent);
        actions = actions.child(
            ui::Button::new(if item.needs_input { "Respond" } else { "Open" })
                .variant(if item.needs_input {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::GhostMuted
                })
                .on_press_tx(move |s: &mut Workspace, tx| {
                    super::open_child(s, origin, parent, &open_id, tx)
                })
                .build(k)
                .h(24.0)
                .px(8.0)
                .key(format!("subagent-drawer-open-{parent}-{}", item.entry_id)),
        );
    }

    let mut container = col()
        .w_full()
        .gap(4.0)
        .pl(indent)
        .pr(12.0)
        .py(8.0)
        .key(format!("subagent-drawer-row-{parent}-{}", item.entry_id))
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
                .child(text(status_label(&item)).font(k.ty.small).color(ink)),
        )
        .child(actions.pl(14.0));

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

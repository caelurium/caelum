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
use rune::{El, ScrollSpec, TextEdit, col, icon, row, text, text_input};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
};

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
    selected: Option<(usize, String)>,
    expanded: HashMap<(usize, String), usize>,
    pub(super) return_to: HashMap<usize, usize>,
    pub composer_expanded: HashSet<usize>,
    displayed_at: Cell<Option<u64>>,
}

impl State {
    pub(crate) fn peeking(&self, index: usize) -> bool {
        self.expanded.values().any(|child| *child == index)
    }

    pub(super) fn displayed_at(&self) -> u64 {
        self.displayed_at.get().unwrap_or_else(now)
    }

    pub(super) fn show_timer(&self, at: u64, outcome: Outcome, timing: &str) {
        if outcome == Outcome::Running && !timing.is_empty() {
            self.displayed_at.set(Some(at));
        }
    }

    // A rendered timer requests the next tick, even if the parent is idle.
    // Pointer motion and scrolling between ticks use the same elapsed time.
    pub(crate) fn tick(&mut self, tick: bool, tx: &mut rune::Tx) -> bool {
        if self.displayed_at.get().is_none() {
            return false;
        }
        crate::state::wake::next_second(tx);
        if tick {
            self.displayed_at.take();
        }
        tick
    }
}

pub fn open(s: &mut Workspace, index: usize) {
    let initial = collect_items(s, index, now())
        .into_iter()
        .next()
        .map(|item| (item.owner_index, item.entry_id));
    let l = live_mut(s);
    l.subagents.owner = Some(index);
    l.subagents.expanded.clear();
    l.subagents.selected = initial.clone();
    l.subagents.filter = Filter::All;
    l.subagents.search.clear();
    l.subagents.search.focused = false;
    if let Some((parent, entry_id)) = initial
        && let Some(child) = l.app.peek_subagent(parent, &entry_id)
    {
        l.subagents.expanded.insert((parent, entry_id), child);
        l.sync_editors();
    }
    crate::panels::open_detail(l, Screen::Subagents);
}

pub(super) struct RowItem {
    pub owner_index: usize,
    pub depth: usize,
    pub order: usize,
    pub entry_id: String,
    pub agent: String,
    pub description: String,
    pub prompt: String,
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
    pub(super) fn can_stop(&self) -> bool {
        self.outcome == Outcome::Running && self.session_id.is_some()
    }

    fn matches_filter(&self, filter: Filter) -> bool {
        match filter {
            Filter::All => true,
            Filter::NeedsInput => self.needs_input,
            _ if self.needs_input => false,
            Filter::Running => self.outcome == Outcome::Running,
            Filter::Completed => self.outcome == Outcome::Success,
            Filter::Failed => matches!(self.outcome, Outcome::Failure | Outcome::Interrupted),
        }
    }

    fn matches_query(&self, query: &str) -> bool {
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
        let bucket = match (self.needs_input, self.outcome) {
            (true, Outcome::Running) => 0,
            (true, _) => 1,
            (_, Outcome::Running) => 2,
            (_, Outcome::Failure | Outcome::Interrupted) => 3,
            _ => 4,
        };
        (bucket, std::cmp::Reverse(self.order))
    }
}

/// Follow-ups can join a live child. Give it one row and one Stop action,
/// retaining separate results for finished calls in the transcript and drawer.
pub(super) fn order_tasks(items: &mut Vec<RowItem>) {
    items.sort_by_key(RowItem::sort_rank);
    let mut active = HashSet::new();
    items.retain(|item| {
        (!item.needs_input && item.outcome != Outcome::Running)
            || item
                .session_id
                .as_ref()
                .is_none_or(|id| active.insert(id.clone()))
    });
}

pub(super) fn collect_items(s: &Workspace, root_index: usize, current_now: u64) -> Vec<RowItem> {
    let mut visited = HashSet::new();
    let mut out = Vec::new();
    collect_tree(s, root_index, 0, current_now, true, &mut visited, &mut out);
    out
}

pub(super) fn collect_composer_items(
    s: &Workspace,
    root_index: usize,
    current_now: u64,
) -> Vec<RowItem> {
    let mut visited = HashSet::new();
    let mut out = Vec::new();
    collect_tree(s, root_index, 0, current_now, false, &mut visited, &mut out);
    out
}

fn collect_tree(
    s: &Workspace,
    owner_index: usize,
    depth: usize,
    current_now: u64,
    include_preview: bool,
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
        .filter_map(|(order, entry)| {
            build_item_with_preview(
                s,
                owner_index,
                depth,
                order,
                entry,
                current_now,
                include_preview,
            )
        })
        .collect();
    order_tasks(&mut siblings);
    for item in siblings {
        let child_idx = item
            .session_id
            .as_deref()
            .and_then(|id| l.app.subagent_session(owner_index, id));
        out.push(item);
        if let Some(child_idx) = child_idx {
            collect_tree(
                s,
                child_idx,
                depth + 1,
                current_now,
                include_preview,
                visited,
                out,
            );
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

/// Mirror the composer's live tree for session rows without building task
/// descriptions, output or previews for every conversation in the sidebar.
pub(crate) fn active_counts(s: &Workspace, root: usize) -> Option<(usize, usize)> {
    let l = live(s);
    let app = &l.app;
    let mut rows = l.caches.rows.borrow_mut();
    if !rows.has_subagents(root, &app.sessions[root]) {
        return None;
    }
    // Index loaded sessions once per tree rather than scanning them for each
    // historical launch. Taking a child out also bounds cyclic references.
    let mut loaded = HashMap::new();
    for (index, child) in app.sessions.iter().enumerate() {
        if index != root
            && child.scope == app.sessions[root].scope
            && !child.forgotten()
            && !child.archived()
            && let Some(id) = child.remote_id.as_deref()
        {
            loaded.insert(id, index);
        }
    }
    let (mut waiting, mut running) = (0, 0);
    let mut pending = vec![root];
    while let Some(index) = pending.pop() {
        let session = &app.sessions[index];
        for &pos in rows.subagent_launches(index, session) {
            let entry = &session.conversation.entries[pos];
            if session
                .previous_scope(entry)
                .is_some_and(|scope| scope != &session.scope)
            {
                continue;
            }
            let id = subagents::child_id(entry);
            let child = id.and_then(|id| loaded.remove(id));
            pending.extend(child);
            if needs_input(app, index, entry, id, child) {
                waiting += 1;
            } else if !entry.complete() {
                running += 1;
            }
        }
    }
    (waiting + running > 0).then_some((waiting, running))
}

fn needs_input(
    app: &caelum_core::application::Workspace,
    index: usize,
    entry: &Entry,
    id: Option<&str>,
    child: Option<usize>,
) -> bool {
    id.is_some_and(|id| app.subagent_needs_input(index, id))
        && (!entry.complete()
            || child.is_some_and(|i| resumed_after_launch(&app.sessions[i], entry)))
}

pub(super) fn build_item(
    s: &Workspace,
    index: usize,
    depth: usize,
    order: usize,
    entry: &Entry,
    current_now: u64,
) -> Option<RowItem> {
    build_item_with_preview(s, index, depth, order, entry, current_now, false)
}

fn build_item_with_preview(
    s: &Workspace,
    index: usize,
    depth: usize,
    order: usize,
    entry: &Entry,
    current_now: u64,
    include_preview: bool,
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
        && needs_input(
            &l.app,
            index,
            entry,
            task.session_id.as_deref(),
            child_index,
        );
    let preview = include_preview
        .then(|| {
            child_index.and_then(|child_idx| {
                if needs_input && let Some(question) = crate::questions::preview(l, child_idx) {
                    return Some(format!("Question · {question}"));
                }
                let child = &l.app.sessions[child_idx];
                latest_assistant_message(&child.conversation.entries)
                    .or_else(|| child.error.as_deref().map(excerpt))
            })
        })
        .flatten();
    Some(RowItem {
        owner_index: index,
        depth,
        order,
        entry_id: entry.id.clone(),
        agent: crate::select::agent_label(&task.agent).to_owned(),
        description: task.description,
        prompt: task.prompt,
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

pub fn panel(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(index) = l.subagents.owner else {
        return ui::caption("Select a session to inspect its subagents.", k);
    };
    let current_now = l.subagents.displayed_at();
    let items = collect_items(s, index, current_now);

    if items.is_empty() {
        return ui::caption("This session has not spawned any subagents yet.", k);
    }

    let filter = l.subagents.filter;
    let query = l.subagents.search.text.trim().to_lowercase();
    let mut filters = ui::tab_list()
        .label("Subagent status")
        .min_w(0.0)
        .grow(1.0)
        .flex_wrap();
    for (tab, name, key) in [
        (Filter::All, "All", "subagent-filter-all"),
        (Filter::NeedsInput, "Waiting", "subagent-filter-waiting"),
        (Filter::Running, "Running", "subagent-filter-running"),
        (Filter::Completed, "Completed", "subagent-filter-completed"),
        (Filter::Failed, "Failed", "subagent-filter-failed"),
    ] {
        let count = items.iter().filter(|i| i.matches_filter(tab)).count();
        if count == 0 && tab != filter && matches!(tab, Filter::NeedsInput | Filter::Failed) {
            continue;
        }
        filters = filters.child(
            ui::segment(&format!("{name} ({count})"), filter == tab, k)
                .key(key)
                .on_press(move |s: &mut Workspace| live_mut(s).subagents.filter = tab),
        );
    }
    let mut filter_bar = row().w_full().center_y().gap(6.0).child(filters);
    // A waiting launch can still be stopped, even though it isn't in Running.
    let stoppable = items.iter().filter(|item| item.can_stop()).count();
    if stoppable > 0 {
        let stop_label = if stoppable == 1 {
            "Stop".to_owned()
        } else {
            format!("Stop all ({stoppable})")
        };
        filter_bar = filter_bar.child(
            ui::Button::new(stop_label)
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.stop_all_subagents(index);
                })
                .build(k)
                .h(24.0)
                .px(8.0)
                .key("subagent-drawer-stop-all"),
        );
    }

    let search_edit = &l.subagents.search;
    let search = row()
        .w_full()
        .h(28.0)
        .center_y()
        .gap(6.0)
        .px(8.0)
        .radius(6.0)
        .fill(if search_edit.focused {
            k.c.bg_base
        } else {
            ui::tonal_fill(k)
        })
        .border(
            1.0,
            if search_edit.focused {
                k.c.border_focus
            } else {
                rune::Color::TRANSPARENT
            },
        )
        .child(
            icon(&glyphs::SEARCH, 13.0)
                .color(k.c.icon_muted)
                .a11y_hidden(),
        )
        .child(
            text_input(search_edit, k.ty.small)
                .single_line()
                .label("Filter subagents")
                .placeholder("Filter subagents", k.c.text_muted)
                .color(k.c.text_base)
                .selection_color(k.selection())
                .grow(1.0)
                .min_w(0.0)
                .key("subagent-search")
                .edit_menu("subagent-search", |s| {
                    Some(&mut live_mut(s).subagents.search)
                })
                .on_input_key(crate::on_key),
        );

    let visible: Vec<_> = items
        .into_iter()
        .filter(|item| item.matches_filter(filter) && item.matches_query(&query))
        .collect();
    let selected_idx = l
        .subagents
        .selected
        .as_ref()
        .and_then(|(owner, id)| {
            visible
                .iter()
                .position(|item| item.owner_index == *owner && item.entry_id == *id)
        })
        .or_else(|| (!visible.is_empty()).then_some(0));

    let mut list = col().w_full().gap(2.0);
    if visible.is_empty() {
        list = list.child(ui::caption("No subagents match this filter.", k).padding(12.0));
    } else {
        for (i, item) in visible.iter().enumerate() {
            l.subagents
                .show_timer(current_now, item.outcome, &item.timing);
            if i > 0 {
                list = list.child(ui::divider(k));
            }
            list = list.child(render_row(s, k, item, selected_idx == Some(i)));
        }
    }

    let detail = selected_idx.map(|i| super::detail::view(s, k, index, &visible[i]));
    let list_scroll = col()
        .key("subagents-scroll")
        .w_full()
        .max_h(if detail.is_some() { 232.0 } else { f32::MAX })
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
        .scroll_bar(k);

    let mut panel = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(6.0)
        .child(search)
        .child(filter_bar)
        .child(ui::divider(k))
        .child(if detail.is_some() {
            list_scroll
        } else {
            list_scroll.grow(1.0)
        });
    if let Some(detail) = detail {
        panel = panel.child(ui::divider(k)).child(detail);
    }
    panel
}

fn render_row(s: &Workspace, k: &Kit, item: &RowItem, selected: bool) -> El {
    let parent = item.owner_index;
    let indent = 12.0 * item.depth.min(3) as f32;
    let l = live(s);
    let key = (parent, item.entry_id.clone());
    let ink = status_color(item, k);
    let compact = item.outcome == Outcome::Success && !item.needs_input && item.error.is_empty();

    let mut meta_parts = vec![item.agent.clone()];
    if let Some(model) = item.model.as_deref() {
        meta_parts.push(short_model(model).to_owned());
    }
    if !compact && item.outcome != Outcome::Running {
        meta_parts.push(status_label(item).to_owned());
    }
    if !item.timing.is_empty() {
        meta_parts.push(item.timing.clone());
    }
    let meta = meta_parts.join(" · ");

    let origin = l.subagents.owner.unwrap_or(parent);
    let mut actions = row().center_y().gap(2.0);
    if item.session_id.is_some() {
        if item.can_stop() {
            let stop_id = item.entry_id.clone();
            actions = actions.child(
                crate::quiet_button(&crate::STOP, "Stop subagent")
                    .on_press(move |s: &mut Workspace| {
                        live_mut(s).app.stop_subagent(parent, &stop_id);
                    })
                    .build(k)
                    .key(format!("subagent-drawer-stop-{parent}-{}", item.entry_id)),
            );
        }
        let open_id = item.entry_id.clone();
        let label = if item.needs_input {
            "Respond"
        } else {
            "Open session"
        };
        actions = actions.child(
            crate::quiet_button(&glyphs::CARET_RIGHT, label)
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    super::open_child(s, origin, parent, &open_id, tx)
                })
                .build(k)
                .key(format!("subagent-drawer-open-{parent}-{}", item.entry_id)),
        );
    }

    let hint = (!compact)
        .then(|| super::detail::row_live_hint(s, item))
        .flatten();
    let text_col = col()
        .min_w(0.0)
        .grow(1.0)
        .gap(2.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(&item.description)
                        .font(if compact {
                            k.ty.small
                        } else {
                            k.ty.small_medium
                        })
                        .color(if compact {
                            k.c.text_muted
                        } else {
                            k.c.text_base
                        })
                        .group_color(k.c.text_base)
                        .help_when_truncated(&item.description)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                )
                .child(
                    ui::caption(&meta, k)
                        .group_color(k.c.text_base)
                        .help_when_truncated(meta)
                        .truncate(),
                ),
        )
        .children(hint.map(|(line, warning)| {
            let color = if !item.error.is_empty() {
                k.c.danger.fg
            } else if warning {
                k.c.warning.fg
            } else {
                k.c.text_muted
            };
            ui::caption(&line, k)
                .color(color)
                .help_when_truncated(line)
                .truncate()
        }));

    let summary_inner = row()
        .min_w(0.0)
        .grow(1.0)
        .gap(8.0)
        .px(6.0)
        .py(if compact { 5.0 } else { 6.0 })
        .radius(6.0)
        .child(ui::status_dot(ink).mt(5.))
        .child(text_col);

    let has_session = item.session_id.is_some();
    let peek_id = item.entry_id.clone();
    let summary = ui::inline_action(summary_inner, k)
        .label(format!("Inspect subagent {}", item.description))
        .expanded(selected)
        .key(format!("subagent-drawer-peek-{parent}-{}", item.entry_id))
        .on_press(move |s: &mut Workspace| {
            let l = live_mut(s);
            l.subagents.selected = Some(key.clone());
            if has_session
                && !l.subagents.expanded.contains_key(&key)
                && let Some(child) = l.app.peek_subagent(parent, &peek_id)
            {
                l.subagents.expanded.insert(key.clone(), child);
                l.sync_editors();
            }
        });

    let mut container = row()
        .w_full()
        .center_y()
        .hover_group()
        .gap(4.0)
        .pl(indent)
        .pr(2.0)
        .py(1.0)
        .radius(6.0)
        .key(format!("subagent-drawer-row-{parent}-{}", item.entry_id))
        .child(summary)
        .child(
            actions
                .group_opacity(if selected { 1.0 } else { 0.0 }, 1.0)
                .group_motion(k.motion.control, k.motion.control),
        );
    if selected {
        container = container.fill(ui::tonal_fill(k));
    }
    container
}

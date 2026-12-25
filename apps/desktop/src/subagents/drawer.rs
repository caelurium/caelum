use super::{detail, summary, tabs::Tabs};
use crate::{
    Workspace,
    live::{live, live_mut, short_age},
    panels::{Content, Screen},
    state::wake,
    ui,
};
use caelum_core::application::{
    Entry, EntryKind, Session,
    presentation::{Outcome, Tool, completed_at, now},
    subagents,
};
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
};

const SEARCH_THRESHOLD: usize = 6;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Filter {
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
    filter: Filter,
    search: TextEdit,
    pub(super) tabs: Tabs,
    visible_children: RefCell<HashSet<usize>>,
    pub(super) return_to: HashMap<usize, usize>,
    pub composer_expanded: HashSet<usize>,
    displayed_at: Cell<Option<u64>>,
    next_age: Cell<Option<u64>>,
}

impl State {
    pub(crate) fn collapse_prompt(&mut self, tx: &mut Tx) -> bool {
        if self.tabs.collapse_prompt() {
            tx.keep_on_screen(detail::PROMPT);
            return true;
        }
        false
    }

    pub(crate) fn peeking(&self, index: usize) -> bool {
        self.visible_children.borrow().contains(&index)
    }

    pub(crate) fn reading_detail(&self, index: usize) -> bool {
        self.tabs.active.is_some() && self.peeking(index)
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
        let mut changed = false;
        if self.displayed_at.get().is_some() {
            wake::next_second(tx);
            if tick {
                self.displayed_at.take();
                changed = true;
            }
        }
        if let Some(at) = self.next_age.get() {
            if at <= now() {
                self.next_age.take();
                changed = true;
            } else if let Ok(deadline) = at.try_into() {
                tx.wake_at_unix_key(wake::SUBAGENT_AGE, deadline);
            }
        }
        changed
    }

    fn age(&self, at: Option<u64>, now: u64) -> String {
        let (age, next) = short_age(at, now);
        if let Some(next) = next {
            self.next_age
                .set(Some(self.next_age.get().map_or(next, |at| at.min(next))));
        }
        if age == "now" { "just now".into() } else { age }
    }
}

pub fn open(s: &mut Workspace, index: usize) {
    let l = live_mut(s);
    l.subagents.owner = Some(index);
    l.subagents.tabs = Tabs::default();
    l.subagents.filter = Filter::All;
    l.subagents.search.clear();
    l.subagents.search.focused = false;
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
    pub child_index: Option<usize>,
    pub outcome: Outcome,
    pub timing: String,
    pub error: String,
    pub output: String,
    pub needs_input: bool,
    at: Option<u64>,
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

    fn matches_query(&self, l: &crate::live::Live, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        ui::picker::matches_terms(
            query,
            &[
                &self.description,
                &self.agent,
                self.model.as_deref().unwrap_or_default(),
                summary::model(l, self),
            ],
        )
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
    order_tasks(&mut siblings);
    for item in siblings {
        let child_idx = item.child_index;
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
    let model = task
        .model
        .or_else(|| {
            let child = &l.app.sessions[child_index?];
            child
                .conversation
                .usage_model
                .clone()
                .or_else(|| child.options.model.clone())
        })
        .or_else(|| {
            l.app
                .choices
                .get(&owner.scope)?
                .subagents
                .iter()
                .find(|agent| agent.id == task.agent)?
                .model
                .clone()
        });
    Some(RowItem {
        owner_index: index,
        depth,
        order,
        entry_id: entry.id.clone(),
        agent: crate::select::agent_label(&task.agent).to_owned(),
        description: task.description,
        prompt: task.prompt,
        model,
        session_id: task.session_id,
        child_index,
        outcome: tool.outcome,
        timing: tool.timing,
        error: tool.error,
        output: tool.output,
        needs_input,
        at: completed_at(entry)
            .or_else(|| entry.metadata["subagentObservedAt"].as_u64())
            .or(entry.started_at)
            .filter(|at| *at > 0),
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

pub(crate) fn panel(s: &Workspace, k: &Kit, reduced: bool) -> Content {
    let state = &live(s).subagents;
    let Some(index) = state.owner else {
        return ui::caption("Select a session to inspect its subagents.", k).into();
    };
    let current_now = state.displayed_at();
    let items = collect_items(s, index, current_now);
    let (tabs, selected) = state.tabs.view(s, k, &items);
    state.visible_children.borrow_mut().clear();
    state.next_age.set(None);
    let body = if let Some(item) = selected {
        // A later launch can reuse the same child. Its conversation no longer
        // belongs to a finished task that has its own recorded result.
        let historical = item.outcome != Outcome::Running
            && !item.needs_input
            && !item.output.is_empty()
            && item.child_index.is_some()
            && items.iter().any(|other| {
                other.owner_index == item.owner_index
                    && other.child_index == item.child_index
                    && other.order > item.order
            });
        let child = item.child_index.filter(|_| !historical);
        state.visible_children.borrow_mut().extend(child);
        state.show_timer(current_now, item.outcome, &item.timing);
        detail::view(s, k, index, item, child, reduced)
    } else {
        list(s, k, index, &items, current_now)
    };
    Content {
        body,
        heading: Some(tabs),
        media_actions: None,
    }
}

fn controls(state: &State, items: &[RowItem], k: &Kit) -> El {
    let search = ui::picker::sidebar(
        ui::picker::input(&state.search, "Filter subagents", "Filter subagents…", k)
            .on_input_key(crate::on_key),
        "subagent-search",
        &state.search,
        |s| Some(&mut live_mut(s).subagents.search),
        |_, tx| tx.scroll_to_instant("subagents-scroll", 0., 0.),
        k,
    );
    let mut filters = ui::tab_list().w_full().label("Subagent status").flex_wrap();
    for (tab, name, key) in [
        (Filter::All, "All", "subagent-filter-all"),
        (Filter::NeedsInput, "Waiting", "subagent-filter-waiting"),
        (Filter::Running, "Running", "subagent-filter-running"),
        (Filter::Completed, "Completed", "subagent-filter-completed"),
        (Filter::Failed, "Failed", "subagent-filter-failed"),
    ] {
        let count = items.iter().filter(|i| i.matches_filter(tab)).count();
        if count == 0 && tab != state.filter && tab != Filter::All {
            continue;
        }
        filters = filters.child(
            ui::inline_choice(
                &format!("{name} ({count})"),
                state.filter == tab,
                k.ty.small,
                k,
            )
            .key(key)
            .press_on_return()
            .on_press(move |s: &mut Workspace, tx: &mut Tx| {
                live_mut(s).subagents.filter = tab;
                tx.scroll_to_instant("subagents-scroll", 0., 0.);
            }),
        );
    }
    col()
        .w_full()
        .gap(4.)
        .child(search)
        .child(filters)
        .child(ui::divider(k))
}

pub(super) fn footer_row() -> El {
    row().w_full().center_y().pt(8.).px(6.).gap(8.)
}

fn footer(index: usize, items: &[RowItem], k: &Kit) -> El {
    let total = items.len();
    let noun = if total == 1 { "subagent" } else { "subagents" };
    let summary = format!("{} · {total} {noun}", summary::counts(items, "done"));
    let mut footer = footer_row().child(
        ui::caption(&summary, k)
            .key("subagents-summary")
            .min_w(0.)
            .grow(1.)
            .truncate()
            .help_when_truncated(summary),
    );
    // A waiting launch can still be stopped, even though it isn't in Running.
    let stoppable = items.iter().filter(|item| item.can_stop()).count();
    if stoppable > 0 {
        let stop_label = if stoppable == 1 { "Stop" } else { "Stop all" };
        footer = footer.child(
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
    footer
}

fn list(s: &Workspace, k: &Kit, index: usize, items: &[RowItem], current_now: u64) -> El {
    let state = &live(s).subagents;
    let query = state.search.text.trim().to_lowercase();
    let filtering =
        items.len() >= SEARCH_THRESHOLD || state.filter != Filter::All || !query.is_empty();
    let mut rows = col()
        .key("subagents-scroll")
        .w_full()
        .grow(1.)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    let mut empty = true;
    for item in items
        .iter()
        .filter(|item| item.matches_filter(state.filter) && item.matches_query(live(s), &query))
    {
        if !empty {
            rows = rows.child(ui::divider(k));
        }
        empty = false;
        state.visible_children.borrow_mut().extend(item.child_index);
        state.show_timer(current_now, item.outcome, &item.timing);
        rows = rows.child(render_row(s, k, item, current_now));
    }
    if empty {
        let label = if items.is_empty() {
            "No subagents yet."
        } else {
            "No matching subagents."
        };
        rows = rows.child(ui::caption(label, k).padding(12.));
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.)
        .children(filtering.then(|| controls(state, items, k)))
        .child(rows.scroll_bar(k))
        .children((!items.is_empty()).then(|| ui::divider(k)))
        .children((!items.is_empty()).then(|| footer(index, items, k)))
}

fn render_row(s: &Workspace, k: &Kit, item: &RowItem, current_now: u64) -> El {
    let l = live(s);
    let parent = item.owner_index;
    let id = item.entry_id.clone();
    let model = summary::model(l, item);
    let hint = match summary::hint(l, item) {
        Some(excerpt) => format!("{model} · {excerpt}"),
        None => model.to_owned(),
    };
    let age = l.subagents.age(item.at, current_now);
    let task = col()
        .min_w(0.)
        .grow(1.)
        .gap(2.)
        .child(
            text(&item.description)
                .font(rune::TextStyle {
                    weight: 600.,
                    ..crate::theme::row_title(k)
                })
                .color(k.c.text_base)
                .help_when_truncated(&item.description)
                .truncate(),
        )
        .child(ui::caption(&hint, k).help_when_truncated(hint).truncate());
    let times = col()
        .items_end()
        .gap(2.)
        .child(
            text(summary::duration(item))
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        )
        .child(ui::caption(age, k));
    let line = row()
        .w_full()
        .center_y()
        .gap(10.)
        .pl(6. + 12. * item.depth.min(3) as f32)
        .pr(8.)
        .py(9.)
        .radius(k.radius.md)
        .hover(k.c.hover)
        .child(summary::mark(l, item, k))
        .child(task)
        .child(times);
    ui::inline_action(line, k)
        .label(format!("Inspect subagent {}", item.description))
        .description(status_label(item))
        .press_on_return()
        .focus_ring(1.5, -1.5, k.c.border_focus)
        .key(format!("subagent-drawer-row-{parent}-{id}"))
        .on_press(move |s: &mut Workspace, tx: &mut Tx| super::tabs::open(s, parent, &id, tx))
}

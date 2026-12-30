use super::{detail, summary, tabs::Tabs};
use crate::{
    Workspace,
    live::{live, live_mut, short_age},
    panels::{Content, Screen},
    state::wake,
    ui,
};
use caelum_core::application::{
    Entry, Session,
    presentation::{Outcome, Tool, completed_at, entry_outcome, entry_timing, now},
    subagents,
};
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
};

#[derive(Default)]
pub struct State {
    pub(super) owner: Option<usize>,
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
    crate::panels::open_detail(l, Screen::Subagents);
}

pub(super) struct RowItem<'a> {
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
    pub output: Cow<'a, str>,
    pub needs_input: bool,
    at: Option<u64>,
}

impl RowItem<'_> {
    pub(super) fn can_stop(&self) -> bool {
        self.outcome == Outcome::Running && self.session_id.is_some()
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
fn order_tasks(items: &mut Vec<RowItem>) {
    // `order` is unique within a set of siblings.
    items.sort_unstable_by_key(RowItem::sort_rank);
    let mut active = HashSet::new();
    items.retain(|item| {
        (!item.needs_input && item.outcome != Outcome::Running)
            || item
                .session_id
                .as_ref()
                .is_none_or(|id| active.insert(id.clone()))
    });
}

fn loaded_sessions(
    app: &caelum_core::application::Workspace,
    root: usize,
) -> impl DoubleEndedIterator<Item = (&str, usize)> {
    app.sessions
        .iter()
        .enumerate()
        .filter_map(move |(i, child)| {
            let id = child.remote_id.as_deref()?;
            (child.scope == app.sessions[root].scope && !child.forgotten() && !child.archived())
                .then_some((id, i))
        })
}

/// Resolve all launches in the same scope against one index. In reverse order
/// the first match wins, just like Workspace::subagent_session.
pub(super) struct Rows<'a> {
    s: &'a Workspace,
    loaded: HashMap<&'a str, usize>,
    now: u64,
}

impl<'a> Rows<'a> {
    pub(super) fn new(s: &'a Workspace, root: usize, now: u64) -> Self {
        Self {
            s,
            loaded: loaded_sessions(&live(s).app, root).rev().collect(),
            now,
        }
    }

    pub(super) fn siblings(
        &self,
        owner: usize,
        depth: usize,
        entries: &'a [Entry],
    ) -> Vec<RowItem<'a>> {
        let mut items: Vec<_> = entries
            .iter()
            .enumerate()
            .filter_map(|(order, entry)| {
                row_item(self.s, owner, depth, order, entry, self.now, |id| {
                    self.loaded.get(id).copied()
                })
            })
            .collect();
        order_tasks(&mut items);
        items
    }

    fn collect_tree(
        &self,
        owner: usize,
        depth: usize,
        visited: &mut HashSet<usize>,
        out: &mut Vec<RowItem<'a>>,
    ) {
        if !visited.insert(owner) {
            return;
        }
        let entries = &live(self.s).app.sessions[owner].conversation.entries;
        for item in self.siblings(owner, depth, entries) {
            let child = item.child_index;
            out.push(item);
            if let Some(child) = child {
                self.collect_tree(child, depth + 1, visited, out);
            }
        }
    }
}

pub(super) fn collect_items(s: &Workspace, root: usize, now: u64) -> Vec<RowItem<'_>> {
    let mut out = Vec::new();
    if live(s).app.sessions.get(root).is_some() {
        Rows::new(s, root, now).collect_tree(root, 0, &mut HashSet::new(), &mut out);
    }
    out
}

#[test]
fn a_reused_child_id_resolves_to_the_first_session_in_the_parent_scope() {
    let mut s = crate::evaluation::design();
    super::scene(&mut s, "running");
    let app = &mut live_mut(&mut s).app;
    let scope = app.sessions[0].scope.clone();
    let mut other = scope.clone();
    other.project = "/elsewhere".into();
    let unrelated = app.new_background_session(other);
    let first = app.new_background_session(scope.clone());
    let later = app.new_background_session(scope);
    for i in [unrelated, first, later] {
        app.sessions[i].remote_id = Some("ses_explore".into());
    }
    let rows = collect_items(&s, 0, 0);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].child_index, Some(first));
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
    let mut loaded: HashMap<_, _> = loaded_sessions(app, root)
        .filter(|&(_, index)| index != root)
        .collect();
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
    (!entry.complete() || child.is_some_and(|i| resumed_after_launch(&app.sessions[i], entry)))
        && id.is_some_and(|id| app.subagent_needs_input(index, id))
}

pub(super) fn build_item<'a>(
    s: &Workspace,
    index: usize,
    depth: usize,
    order: usize,
    entry: &'a Entry,
    current_now: u64,
) -> Option<RowItem<'a>> {
    row_item(s, index, depth, order, entry, current_now, |id| {
        live(s).app.subagent_session(index, id)
    })
}

fn row_item<'a>(
    s: &Workspace,
    index: usize,
    depth: usize,
    order: usize,
    entry: &'a Entry,
    current_now: u64,
    resolve: impl FnOnce(&str) -> Option<usize>,
) -> Option<RowItem<'a>> {
    let l = live(s);
    let task = subagents::Subagent::from_entry(entry)?;
    let child_index = task.session_id.as_deref().and_then(resolve);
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
    // Only failed calls need Tool's diagnostic filtering. Avoid pretty-printing
    // the launch input and copying the entire report for every other row.
    let outcome = entry_outcome(entry);
    let (timing, error, output) = if outcome == Outcome::Failure {
        let tool = Tool::from_entry(entry, current_now);
        (tool.timing, tool.error, Cow::Owned(tool.output))
    } else {
        (
            entry_timing(entry, current_now),
            entry.error.clone(),
            Cow::Borrowed(entry.output.as_str()),
        )
    };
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
        outcome,
        timing,
        error,
        output,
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
    let mut rows = col()
        .key("subagents-scroll")
        .w_full()
        .grow(1.)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    state
        .visible_children
        .borrow_mut()
        .extend(items.iter().filter_map(|item| item.child_index));
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            rows = rows.child(ui::divider(k));
        }
        state.show_timer(current_now, item.outcome, &item.timing);
        rows = rows.child(render_row(s, k, item, current_now));
    }
    if items.is_empty() {
        rows = rows.child(ui::caption("No subagents yet.", k).padding(12.));
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.)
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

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
    selected: Option<(usize, String)>,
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
    siblings.sort_by_key(RowItem::sort_rank);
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

pub(super) fn build_item(
    s: &Workspace,
    index: usize,
    depth: usize,
    order: usize,
    entry: &Entry,
    current_now: u64,
) -> Option<RowItem> {
    build_item_with_preview(s, index, depth, order, entry, current_now, true)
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
        && task
            .session_id
            .as_deref()
            .is_some_and(|id| l.app.subagent_needs_input(index, id))
        && (tool.outcome == Outcome::Running
            || child_index
                .is_some_and(|child| resumed_after_launch(&l.app.sessions[child], entry)));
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

    let mut filters = row().min_w(0.0).grow(1.0).flex_wrap().gap(2.0);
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
    let mut filter_bar = row().w_full().center_y().gap(6.0).child(filters);
    if counts.running > 0 {
        let stop_label = if counts.running == 1 {
            "Stop".to_owned()
        } else {
            format!("Stop all ({})", counts.running)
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
        if item.needs_input {
            let respond_id = item.entry_id.clone();
            actions = actions.child(
                ui::Button::new("Respond")
                    .variant(ButtonVariant::Contrast)
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        super::open_child(s, origin, parent, &respond_id, tx)
                    })
                    .build(k)
                    .h(24.0)
                    .px(8.0)
                    .key(format!(
                        "subagent-drawer-respond-{parent}-{}",
                        item.entry_id
                    )),
            );
        }
        if item.outcome == Outcome::Running {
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
        actions = actions.child(
            crate::quiet_button(&glyphs::CARET_RIGHT, "Open subagent")
                .on_press_tx(move |s: &mut Workspace, tx| {
                    super::open_child(s, origin, parent, &open_id, tx)
                })
                .build(k)
                .key(format!("subagent-drawer-open-{parent}-{}", item.entry_id)),
        );
    }

    let hint = (!compact)
        .then(|| super::detail::row_live_hint(s, item))
        .flatten();
    let mut text_col = col().min_w(0.0).grow(1.0).gap(2.0);
    if compact {
        text_col = text_col.child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(&item.description)
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .help(&item.description)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                )
                .child(ui::caption(meta, k).truncate()),
        );
    } else {
        text_col = text_col
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .child(
                        text(&item.description)
                            .font(k.ty.small_medium)
                            .color(k.c.text_base)
                            .help(&item.description)
                            .truncate()
                            .min_w(0.0)
                            .grow(1.0),
                    )
                    .child(ui::caption(meta, k).truncate()),
            )
            .children(hint.map(|(line, warning)| {
                let color = if !item.error.is_empty() {
                    k.c.danger.fg
                } else if warning {
                    k.c.warning.fg
                } else {
                    k.c.text_muted
                };
                ui::caption(line, k).color(color).truncate()
            }));
    }

    let summary_inner = row()
        .min_w(0.0)
        .grow(1.0)
        .gap(8.0)
        .px(6.0)
        .py(if compact { 5.0 } else { 6.0 })
        .radius(6.0)
        .child(
            rune::el()
                .mt(5.0)
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(ink)
                .a11y_hidden(),
        )
        .child(text_col);

    let summary = if item.session_id.is_some() {
        let peek_id = item.entry_id.clone();
        k.interactive(summary_inner)
            .role("button")
            .label(format!("Inspect subagent {}", item.description))
            .help("Inspect live activity")
            .expanded(selected)
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .key(format!("subagent-drawer-peek-{parent}-{}", item.entry_id))
            .on_press(move |s: &mut Workspace| {
                let l = live_mut(s);
                l.subagents.selected = Some(key.clone());
                if !l.subagents.expanded.contains_key(&key)
                    && let Some(child) = l.app.peek_subagent(parent, &peek_id)
                {
                    l.subagents.expanded.insert(key.clone(), child);
                    l.sync_editors();
                }
            })
    } else {
        summary_inner
    };

    let mut container = row()
        .w_full()
        .center_y()
        .gap(4.0)
        .pl(indent)
        .pr(2.0)
        .py(1.0)
        .radius(6.0)
        .key(format!("subagent-drawer-row-{parent}-{}", item.entry_id))
        .child(summary)
        .child(actions);
    if selected {
        container = container.fill(ui::tonal_fill(k));
    }
    container
}

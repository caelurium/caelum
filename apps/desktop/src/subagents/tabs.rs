use super::drawer::RowItem;
use crate::{
    Workspace,
    live::{live, live_mut},
    quiet_button, ui,
};
use rune::{El, Tx, row};
use rune_kit::{Kit, glyphs};
use std::collections::HashSet;

const LIST: &str = "subagents-tab-list";
type Task = (usize, String);

#[derive(Default)]
pub(super) struct Tabs {
    open: Vec<Task>,
    pub active: Option<Task>,
    expanded: HashSet<Task>,
    pub above_end: bool,
}

pub(super) fn open(s: &mut Workspace, parent: usize, id: &str, tx: &mut Tx) {
    let l = live_mut(s);
    let task = (parent, id.to_owned());
    if !l.subagents.tabs.open.contains(&task) {
        l.subagents.tabs.open.push(task.clone());
        if l.app.peek_subagent(parent, id).is_some() {
            l.sync_editors();
        }
    }
    l.subagents.tabs.select(Some(task));
    let key = format!("subagent-tab-{parent}-{id}");
    tx.scroll_into_view(&key);
    tx.focus_when_shown(key, tx.press_point().is_none());
}

pub(super) fn list(s: &mut Workspace, tx: &mut Tx) {
    live_mut(s).subagents.tabs.select(None);
    tx.focus(LIST, tx.press_point().is_none());
}

impl Tabs {
    fn select(&mut self, task: Option<Task>) {
        if self.active != task {
            self.above_end = false;
            self.active = task;
        }
    }

    pub fn prompt_expanded(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|id| self.expanded.contains(id))
    }

    pub fn collapse_prompt(&mut self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|id| self.expanded.remove(id))
    }

    pub fn toggle_prompt(&mut self) {
        if !self.collapse_prompt()
            && let Some(task) = &self.active
        {
            self.expanded.insert(task.clone());
        }
    }

    pub fn view<'a>(
        &self,
        s: &Workspace,
        k: &Kit,
        items: &'a [RowItem],
    ) -> (El, Option<&'a RowItem>) {
        // Resolve by launch, never by row position: live tasks reorder and a
        // status change can take an open task out of the filtered list.
        let mut selected = None;
        // Fit short runs before scrolling, leaving the list and close targets
        // reachable even when the inspector is at its minimum width.
        let available = rune::memo::window_layout_with("subagent-tabs", |r| r[2]).unwrap_or(200.);
        let limit = ((available - 6.) / self.open.len().max(1) as f32 - 2.).clamp(96., 200.);
        let mut children = row()
            .key("subagent-tabs")
            .min_w(0.)
            .grow(1.)
            .center_y()
            .gap(2.)
            .scroll_x();
        for task in &self.open {
            let Some(item) = items
                .iter()
                .find(|i| i.owner_index == task.0 && i.entry_id == task.1)
            else {
                continue;
            };
            let active = self.active.as_ref() == Some(task);
            if active {
                selected = Some(item);
            }
            children = children.child(task_tab(s, k, task, &item.description, active, limit));
        }
        let list = ui::segment("Subagents", selected.is_none(), k)
            .key(LIST)
            .press_on_return()
            .on_press(list);
        let bar = ui::tab_list()
            .label("Subagents")
            .focus_group()
            .focus_follows()
            .grow(1.)
            .min_w(0.)
            .child(list)
            .child(children.child(rune::el().w(6.)));
        (bar, selected)
    }
}

fn task_tab(s: &Workspace, k: &Kit, task: &Task, name: &str, selected: bool, limit: f32) -> El {
    let key = format!("subagent-tab-{}-{}", task.0, task.1);
    let close_key = format!("close-{key}");
    let focused = live(s)
        .focus_key
        .as_ref()
        .is_some_and(|f| f == &key || f == &close_key);
    let closing = task.clone();
    let close = quiet_button(&glyphs::CLOSE, "Close tab")
        .on_press(move |s: &mut Workspace, tx: &mut Tx| {
            let tabs = &mut live_mut(s).subagents.tabs;
            tabs.open.retain(|id| id != &closing);
            tabs.expanded.remove(&closing);
            if tabs.active.as_ref() == Some(&closing) {
                list(s, tx);
            }
        })
        .build(k)
        .key(close_key)
        .label(format!("Close {name}"))
        .size(20., 24.)
        .group_opacity(if selected || focused { 1. } else { 0. }, 1.);
    let font = rune::TextStyle {
        weight: 600.,
        ..k.ty.ui
    };
    let width = rune::text::measure(name, &[], font, None).0.ceil() + ui::CHOICE_INSET + 25.;
    let task = task.clone();
    let tab = ui::segment(name, selected, k)
        .key(&key)
        .press_on_return()
        .focus_group()
        .w(width.min(limit))
        .pr(2.)
        .gap(3.)
        .child(close)
        .on_press(move |s: &mut Workspace, tx: &mut Tx| {
            live_mut(s).subagents.tabs.select(Some(task.clone()));
            tx.scroll_into_view(&key);
        });
    if width > limit { tab.help(name) } else { tab }
}

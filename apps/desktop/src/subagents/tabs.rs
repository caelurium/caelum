use super::drawer::RowItem;
use crate::{
    Workspace,
    live::{live, live_mut},
    quiet_button, ui,
};
use rune::{El, Tx, icon, row, text};
use rune_kit::{Kit, glyphs};

const LIST: &str = "subagents-tab-list";
type Task = (usize, String);

#[derive(Default)]
pub(super) struct Tabs {
    open: Vec<Task>,
    pub active: Option<Task>,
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
    l.subagents.tabs.active = Some(task);
    let key = format!("subagent-tab-{parent}-{id}");
    tx.scroll_into_view(&key);
    tx.focus_when_shown(key, tx.press_point().is_none());
}

impl Tabs {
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
        let list = tab(k, "Subagents", selected.is_none())
            .key(LIST)
            .px(8.)
            .gap(6.)
            .child(
                icon(&ui::SUBAGENTS, 14.)
                    .color(k.c.icon_muted)
                    .a11y_hidden(),
            )
            .child(title(k, "Subagents", selected.is_none()))
            .on_press(|s: &mut Workspace| live_mut(s).subagents.tabs.active = None);
        let list = if self.open.is_empty() {
            list.fill(rune::Color::TRANSPARENT)
        } else {
            list
        };
        let bar = row()
            .role("tablist")
            .label("Subagents")
            .focus_group()
            .focus_follows()
            .grow(1.)
            .min_w(0.)
            .gap(4.)
            .center_y()
            .child(list)
            .child(children.child(rune::el().w(6.)));
        (bar, selected)
    }
}

fn tab(k: &Kit, title: &str, selected: bool) -> El {
    let tab = row().h(30.).center_y().radius(k.radius.md);
    k.interactive(if selected {
        tab.fill(ui::tonal_fill(k))
    } else {
        tab
    })
    .role("tab")
    .label(title)
    .hover_group()
    .focusable(true)
    .press_on_return()
    .focus_selected(selected)
    .focus_ring(1.5, -1.5, k.c.border_focus)
}

fn title(k: &Kit, name: &str, selected: bool) -> El {
    text(name)
        .font(k.ty.ui_medium)
        .color(if selected {
            k.c.text_base
        } else {
            k.c.text_muted
        })
        .group_color(k.c.text_base)
        .truncate()
        .help_when_truncated(name)
        .shrink()
        .min_w(0.)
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
            if tabs.active.as_ref() == Some(&closing) {
                tabs.active = None;
                tx.focus(LIST, tx.press_point().is_none());
            }
        })
        .build(k)
        .key(close_key)
        .label(format!("Close {name}"))
        .size(20., 24.)
        .group_opacity(if selected || focused { 1. } else { 0. }, 1.);
    let width = rune::text::measure(name, &[], k.ty.ui_medium, None)
        .0
        .ceil()
        + 34.;
    let task = task.clone();
    tab(k, name, selected)
        .key(&key)
        .focus_group()
        .w(width.min(limit))
        .pl(8.)
        .pr(2.)
        .gap(3.)
        .child(title(k, name, selected).grow(1.))
        .child(close)
        .on_press(move |s: &mut Workspace, tx: &mut Tx| {
            live_mut(s).subagents.tabs.active = Some(task.clone());
            tx.scroll_into_view(&key);
        })
}

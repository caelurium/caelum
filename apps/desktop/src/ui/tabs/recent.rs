//! Hold Control to browse a snapshot of open tabs without activating them.
use super::{Open, TabItemStatus, context, identity, preview, status, switching};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    ui,
};
use rune::{El, Key, KeyEvent, Mods, Tx, col, row, text};
use rune_kit::Kit;
use std::time::Duration;

#[derive(Default)]
pub(crate) struct State {
    pub(super) ctrl: bool,
    cycle: Option<Cycle>,
}

struct Cycle {
    items: Vec<Open>,
    cursor: usize,
    reveal_at: Option<f64>,
}

impl State {
    pub(super) fn active(&self) -> bool {
        self.cycle.is_some()
    }
}

impl super::State {
    // The active tab is most recent. Restored tabs we haven't visited yet
    // follow in reverse strip order, for both a tap and a held Ctrl+Tab.
    pub(super) fn recent_order(&self) -> impl Iterator<Item = usize> {
        let visited = self
            .recent
            .iter()
            .rev()
            .filter_map(|id| self.visible_index(id));
        let rest = self
            .visible
            .iter()
            .rev()
            .copied()
            .filter(|&i| !self.recent.iter().any(|id| self.open[i].matches(id)));
        visited.chain(rest)
    }
}

pub(crate) fn modifiers(s: &mut Workspace, mods: Mods, tx: &mut Tx) {
    let Some(l) = s.live.as_mut() else { return };
    l.tabs.cycling.ctrl = mods.ctrl;
    if !mods.ctrl {
        commit(s, tx);
    }
}

fn commit(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    if let Some(cycle) = l.tabs.cycling.cycle.take()
        && !l.base_obscured()
        && !l.app.window_background
        && let Some(target) = cycle.items[cycle.cursor].target(&l.app)
        && let Some(index) = l.tabs.visible_index(&target)
    {
        let id = l.tabs.open[index].id();
        switching::choose(s, &id, tx);
    }
}

pub(super) fn key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let l = live_mut(s);
    if ev.key == Key::Escape {
        l.tabs.cycling.cycle = None;
        return true;
    }
    if ev.key == Key::Enter {
        commit(s, tx);
        return true;
    }
    if !matches!(ev.key, Key::Tab | Key::Up | Key::Down) || tx.key_repeat() {
        return true;
    }
    let backwards = ev.key == Key::Up || (ev.key == Key::Tab && ev.mods.shift);
    let tabs = &mut l.tabs;
    if let Some(cycle) = &mut tabs.cycling.cycle {
        let count = cycle.items.len();
        cycle.cursor = (cycle.cursor + if backwards { count - 1 } else { 1 }) % count;
        cycle.reveal_at = None;
        return true;
    }
    let items: Vec<_> = tabs.recent_order().map(|i| tabs.open[i].clone()).collect();
    let first = usize::from(tabs.selected.is_some());
    if items.len() <= first {
        return false;
    }
    tabs.cycling.cycle = Some(Cycle {
        cursor: if backwards { items.len() - 1 } else { first },
        items,
        reveal_at: Some(l.clock + 0.16),
    });
    tx.wake_after(Duration::from_millis(160));
    true
}

pub(crate) fn poll(l: &mut Live, tx: &mut Tx) -> bool {
    let Some(cycle) = &l.tabs.cycling.cycle else {
        return false;
    };
    if l.base_obscured()
        || l.app.window_background
        || l.commands.sessions.is_some()
        || l.shows_split(l.window_width.get())
        || cycle.items.iter().any(|item| {
            item.target(&l.app)
                .is_none_or(|id| l.tabs.visible_index(&id).is_none())
        })
    {
        l.tabs.cycling.cycle = None;
        return true;
    }
    if let Some(cycle) = &mut l.tabs.cycling.cycle
        && let Some(at) = cycle.reveal_at
    {
        if l.clock >= at {
            cycle.reveal_at = None;
            return true;
        }
        tx.wake_after(Duration::from_secs_f64(at - l.clock));
    }
    false
}

pub(crate) fn overlay(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    let l = live(s);
    let Some(cycle) = l
        .tabs
        .cycling
        .cycle
        .as_ref()
        .filter(|c| c.reveal_at.is_none())
    else {
        return;
    };
    let [_, _, width, height] = rune::memo::window_layout("shell").unwrap_or([0., 0., 800., 620.]);
    let limit = (((height - 64.) / 54.) as usize).clamp(1, 7);
    let start = cycle
        .cursor
        .saturating_sub(limit / 2)
        .min(cycle.items.len().saturating_sub(limit));
    let mut list = col()
        .key("recent-threads")
        .role("listbox")
        .label("Recent sessions")
        .w((width - 32.).min(452.))
        .padding(6.)
        .gap(2.);
    for (i, tab) in cycle.items.iter().enumerate().skip(start).take(limit) {
        if tab.target(&l.app).is_none() {
            continue;
        }
        let (title, _) = identity(&l.app, tab);
        let selected = i == cycle.cursor;
        let state = status(&l.app, tab, false);
        let (status_label, status_mark) = match state {
            Some(TabItemStatus::Attention) => (
                Some("Needs attention"),
                Some(ui::status_dot(k.c.warning.fg)),
            ),
            Some(TabItemStatus::Failed) => (Some("Failed"), Some(ui::status_dot(k.c.danger.fg))),
            Some(TabItemStatus::Busy) => (Some("Working"), Some(super::switching::ring(k))),
            Some(TabItemStatus::Unread) => (Some("Unread"), Some(ui::status_dot(k.c.text_accent))),
            Some(TabItemStatus::Saved) => (Some("Saved"), Some(ui::status_dot(k.c.success.fg))),
            None => (None, None),
        };
        let location = context(l, tab);
        let snippet = preview::snippet(s, tab, title, k, 1);
        let item = col()
            .key(format!("recent-{}", tab.id()))
            .w_full()
            .h(if snippet.is_some() { 52. } else { 34. })
            .px(10.)
            .justify_center()
            .role("option")
            .label(title)
            .description(match status_label {
                Some(label) => format!("{label}, {location}"),
                None => location.clone(),
            })
            .position_in_set(i + 1, cycle.items.len())
            .focus_selected(selected)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(12.)
                    .child(
                        text(title)
                            .font(k.ty.ui_medium)
                            .color(k.c.text_base)
                            .grow(1.)
                            .min_w(0.)
                            .truncate(),
                    )
                    .children(status_mark)
                    .child(ui::caption(location, k).max_w(156.).truncate_middle()),
            )
            .children(snippet)
            .on_press(move |s: &mut Workspace, tx: &mut Tx| {
                if let Some(cycle) = &mut live_mut(s).tabs.cycling.cycle
                    && i < cycle.items.len()
                {
                    cycle.cursor = i;
                    commit(s, tx);
                }
            });
        list = list.child(ui::selected_row(item, selected, k));
    }
    layers.push(ui::popup_scrim("recent-scrim", |s: &mut Workspace| {
        live_mut(s).tabs.cycling.cycle = None
    }));
    layers.push(
        col()
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .center()
            .child(rune_kit::popover::raised(k, list, ui::POPUP_RADIUS)),
    );
}

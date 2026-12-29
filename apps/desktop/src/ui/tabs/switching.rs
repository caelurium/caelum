use super::{FeedSession, TabItemStatus, select, status};
use crate::{Workspace, context, live::Live, panels::Screen, ui};
use rune::{Chord, ChordKey, ChordMod, El, KeyEvent, Tx, el, row};
use rune_kit::{Kit, MenuItem};

pub(super) fn ring(k: &Kit) -> El {
    el().size(8., 8.)
        .radius(4.)
        .border(1.5, k.c.icon_muted)
        .key("thread-working")
        .a11y_hidden()
}

pub(super) fn activity(status: TabItemStatus, k: &Kit) -> (&'static str, El) {
    match status {
        TabItemStatus::Busy => ("Working", ring(k)),
        TabItemStatus::Attention => ("Needs attention", ui::status_dot(k.c.warning.fg)),
        TabItemStatus::Failed => ("Failed", ui::status_dot(k.c.danger.fg)),
        TabItemStatus::Unread => ("Unread", ui::status_dot(k.c.text_accent)),
        TabItemStatus::Saved => ("Saved", ui::status_dot(k.c.success.fg)),
    }
}

pub(crate) fn menu_row(l: &Live, k: &Kit, id: &str, item: MenuItem) -> MenuItem {
    let Some((i, tab)) = l.tabs.visible().enumerate().find(|(_, tab)| tab.id() == id) else {
        return item.disabled(true);
    };
    let mark = status(&l.app, tab, false).map(|status| activity(status, k).1);
    let badge = l
        .feed
        .project_badge(&l.app, tab.feed().project_group(&l.app), k);
    let item = item.lead(
        row()
            .center_y()
            .gap(6.)
            .child(badge.size(16., 16.))
            .child(row().size(8., 16.).center().children(mark)),
    );
    if i < 9 {
        item.shortcut(ui::shortcut(&format!("⌘{}", i + 1)))
    } else {
        item
    }
}

pub(crate) fn shortcut(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(l) = &s.live else { return false };
    if l.tabs.cycling.active() {
        return super::recent::key(s, ev, tx);
    }
    let switcher = context::is_open_for(s, "thread-switcher-trigger");
    if (!switcher && !l.terminal_unobscured())
        || l.base_obscured()
        || l.commands.sessions.is_some()
        || tx.focus_within("rename-title")
    {
        return false;
    }
    let primary = |key| Chord::new(ChordKey::Char(key)).with(ChordMod::Primary);
    if primary('j').with(ChordMod::Shift).matches_tx(ev, tx) {
        if !tx.key_repeat()
            && let Some(next) = waiting(l)
        {
            context::close(s);
            crate::overview::choose(s, &next, tx);
        }
        return true;
    }
    if !matches!(l.panels.screen, Screen::Conversation | Screen::Home) {
        return false;
    }
    let close = primary('w').matches_tx(ev, tx);
    if l.shows_split(l.window_width.get()) {
        // The split heading replaces the strip. Never close a hidden primary tab.
        if close && !tx.key_repeat() {
            crate::split::close(s, tx);
        }
        return close;
    }
    let tabs = &l.tabs;
    let ctrl_tab = Chord::new(ChordKey::Tab).with(ChordMod::Ctrl);
    if !switcher
        && tabs.cycling.ctrl
        && (ctrl_tab.matches_tx(ev, tx) || ctrl_tab.with(ChordMod::Shift).matches_tx(ev, tx))
    {
        return super::recent::key(s, ev, tx);
    }
    let previous = primary('[').matches_tx(ev, tx);
    let target = if close {
        tabs.selected
    } else if previous || primary(']').matches_tx(ev, tx) {
        adjacent(tabs, previous)
    } else if ctrl_tab.matches_tx(ev, tx) {
        tabs.recent_order().find(|&i| Some(i) != tabs.selected)
    } else {
        ('1'..='9')
            .position(|ch| primary(ch).matches_tx(ev, tx))
            .and_then(|i| tabs.visible.get(i).copied())
    };
    let Some(tab) = target.and_then(|i| tabs.open.get(i)) else {
        return false;
    };
    if !tx.key_repeat() {
        let id = tab.id();
        if switcher {
            context::close(s);
        }
        if close {
            super::close(s, &id);
            focus(s, tx);
        } else {
            choose(s, &id, tx);
        }
    }
    true
}

fn adjacent(tabs: &super::State, previous: bool) -> Option<usize> {
    let order = &tabs.visible;
    let current = order.iter().position(|&i| Some(i) == tabs.selected);
    if previous {
        order[..current.unwrap_or(order.len())]
            .last()
            .or_else(|| order.last())
    } else {
        order
            .get(current.map_or(0, |i| i + 1))
            .or_else(|| order.first())
    }
    .copied()
}

pub(super) fn choose(s: &mut Workspace, id: &str, tx: &mut Tx) {
    select(s, id);
    focus(s, tx);
}

fn focus(s: &mut Workspace, tx: &mut Tx) {
    let l = crate::live::live_mut(s);
    // Keep arrow traversal in the strip, but don't strand typing on a tab
    // that only had focus because of a pointer click.
    if tx.focus_visible()
        && tx.focus_within(super::layout::LIST)
        && let Some(i) = l.tabs.selected
    {
        tx.focus_when_shown(l.tabs.key(i), true);
    } else {
        l.focus();
        // A choice-only prompt has no text editor to claim focus.
        if !tx.focus_within("question-composer")
            && crate::split::composer_target(l)
                .is_some_and(|i| crate::questions::active(l, i).is_some())
        {
            tx.focus_next_in("question-composer", tx.by_keys());
        }
    }
}

fn waiting(l: &Live) -> Option<FeedSession> {
    // Use Overview's stable cross-project order. Failed or paused work
    // isn't a question or an approval, even if Overview groups it nearby.
    let rows = l.app.overview_sessions("");
    let current = crate::split::composer_target(l).map(FeedSession::Local);
    let start = rows
        .iter()
        .position(|id| Some(id) == current.as_ref())
        .map_or(0, |i| i + 1);
    rows[start..].iter().chain(&rows[..start])
        .find(|id| matches!(id, FeedSession::Local(i) if id.can_open(&l.app) && l.app.needs_input(&l.app.sessions[*i])))
        .cloned()
}

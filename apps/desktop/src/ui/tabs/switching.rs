use super::{FeedSession, TabItemStatus, select, status};
use crate::{Workspace, context, live::Live, ui};
use rune::{Chord, ChordKey, ChordMod, El, KeyEvent, Tx, el, row};
use rune_kit::{Kit, MenuItem};

pub(super) fn ring(k: &Kit) -> El {
    el().size(8., 8.)
        .radius(4.)
        .border(1.5, k.c.icon_muted)
        .key("thread-working")
        .a11y_hidden()
}

pub(crate) fn menu_row(l: &Live, k: &Kit, id: &str, item: MenuItem) -> MenuItem {
    let Some((i, tab)) = l
        .tabs
        .open
        .iter()
        .enumerate()
        .find(|(_, tab)| tab.id() == id)
    else {
        return item.disabled(true);
    };
    let mark = status(&l.app, tab, false).map(|status| match status {
        TabItemStatus::Busy => ring(k),
        TabItemStatus::Attention => ui::status_dot(k.c.warning.fg),
        TabItemStatus::Failed => ui::status_dot(k.c.danger.fg),
        TabItemStatus::Unread => ui::status_dot(k.c.text_accent),
        TabItemStatus::Saved => ui::status_dot(k.c.success.fg),
    });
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
    let tabs = &l.tabs;
    let target = if Chord::new(ChordKey::Tab)
        .with(ChordMod::Ctrl)
        .matches_tx(ev, tx)
    {
        let current = l.app.selected_tab();
        tabs.recent
            .iter()
            .rev()
            .filter(|id| Some(*id) != current.as_ref())
            .find_map(|id| tabs.position(id))
            .or_else(|| {
                tabs.open
                    .iter()
                    .rposition(|tab| !current.as_ref().is_some_and(|id| tab.matches(id)))
            })
    } else {
        ('1'..='9').position(|ch| primary(ch).matches_tx(ev, tx))
    };
    let Some(tab) = target.and_then(|i| tabs.open.get(i)) else {
        return false;
    };
    if !tx.key_repeat() {
        let id = tab.id();
        if switcher {
            context::close(s);
        }
        choose(s, &id, tx);
    }
    true
}

pub(super) fn choose(s: &mut Workspace, id: &str, tx: &mut Tx) {
    select(s, id);
    let l = crate::live::live_mut(s);
    // Keep arrow traversal in the strip, but don't strand typing on a tab
    // that only had focus because of a pointer click.
    if tx.focus_visible()
        && tx.focus_within(super::layout::LIST)
        && let Some(i) = l.app.selected_tab().and_then(|feed| l.tabs.position(&feed))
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

use super::*;

pub fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if live(s).panels.overlay() == Some(Screen::Palette) {
        if ev.key == Key::Escape || ev.is_command('k') {
            overlays::close(s);
            return true;
        }
        if matches!(ev.key, Key::Up | Key::Down | Key::Enter) {
            return crate::palette::on_key(s, ev, tx);
        }
        return ['n', 'p', 'o', 'l', ',', 'i']
            .iter()
            .any(|c| ev.is_command(*c));
    }
    if live(s).panels.modal().is_some() {
        if route_key(s, ev, tx) {
            return true;
        }
        if ev.key == Key::Escape {
            overlays::close(s);
        }
        return ['n', 'p', 'o', 'l', 'k', ',', 'i']
            .iter()
            .any(|c| ev.is_command(*c))
            || ev.key == Key::Escape;
    }
    if ev.is_command('f')
        && !ev.mods.shift
        && s.inspector.is_open()
        && live(s).panels.inspector == Screen::Files
    {
        let l = live_mut(s);
        l.panels.open_find();
    } else if ev.is_command('g') && matches!(live(s).panels.finding, Find::Open { .. }) {
        find_next(s, ev.mods.shift, tx);
    } else if ev.is_command('k') {
        crate::palette::open(s);
    } else if ev.is_command('p') || (ev.is_command('f') && ev.mods.shift) {
        find_files(s, ev.is_command('f'));
    } else if ev.is_command(',') {
        show(s, Screen::Settings);
    } else if ev.key == Key::Escape && matches!(live(s).panels.finding, Find::Open { .. }) {
        live_mut(s).panels.close_find();
        live_mut(s).focus();
    } else if ev.key == Key::Escape && live(s).panels.searching_sessions {
        live_mut(s).panels.sessions.clear();
        live_mut(s).panels.sessions.focused = false;
        live_mut(s).panels.searching_sessions = false;
    } else if ev.key == Key::Escape && live(s).panels.screen == Screen::Review {
        let panels = &mut live_mut(s).panels;
        if panels.review_editor.take().is_none() {
            panels.screen = Screen::Conversation;
        }
    } else {
        return false;
    }
    true
}

pub(crate) fn route_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match live(s).panels.overlay() {
        Some(Screen::Fork) if matches!(ev.key, Key::Up | Key::Down) => {
            crate::commands::fork_key(s, ev, tx)
        }
        Some(Screen::Timeline) if matches!(ev.key, Key::Up | Key::Down) => {
            crate::commands::timeline_key(s, ev, tx)
        }
        Some(Screen::Sessions) if matches!(ev.key, Key::Up | Key::Down | Key::Enter) => {
            crate::commands::sessions_key(s, ev, tx)
        }
        _ if ev.is_command('k') && live(s).panels.modal().is_none() => {
            crate::palette::open(s);
            true
        }
        _ => false,
    }
}

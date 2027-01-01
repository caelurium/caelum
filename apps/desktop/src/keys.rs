use super::*;

pub(crate) const TERMINAL_SHORTCUT_LABEL: &str = if cfg!(target_os = "macos") {
    "⌃`"
} else {
    "Ctrl+`"
};

pub(super) fn preview(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape && live::selection::dismiss(s) {
        tx.clear_text_selection();
        return true;
    }
    if ui::tabs::dismiss_preview(s, tx) && ev.key == Key::Escape {
        return true;
    }
    if monitor::shortcut(s, ev, tx) || ui::tabs::shortcut(s, ev, tx) {
        return true;
    }
    const CHORD: rune::Chord =
        rune::Chord::new(rune::ChordKey::Char('`')).with(rune::ChordMod::Ctrl);
    if !CHORD.matches_tx(ev, tx) {
        return false;
    }
    let Some(l) = &s.live else { return false };
    if !l.terminal_unobscured()
        || (!l.panels.terminal.is_open() && panels::terminal_owner(l).is_none())
    {
        return false;
    }
    if !tx.key_repeat() {
        panels::toggle_terminal(s, tx);
    }
    true
}

pub(super) fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if let Some(l) = s.live.as_mut().filter(|l| l.recovery.is_some()) {
        if ev.key == Key::Escape && l.app.restored() {
            l.recovery = None;
            return true;
        }
        return lifecycle::on_key(s, ev, tx);
    }
    // With no focused element Rune skips the workspace's capture-phase handler.
    if tx.focused().is_none() && preview(s, ev, tx) {
        return true;
    }
    if ev.key == Key::Escape && tx.key_repeat() {
        return true;
    }
    if lifecycle::on_key(s, ev, tx) {
        return true;
    }
    if context::is_open(s) {
        return context::key(s, ev);
    }
    if let Some(l) = s.live.as_mut().filter(|l| l.attach_menu.is_some()) {
        if ev.key == Key::Escape {
            l.attach_menu = None;
            return true;
        }
        return false;
    }
    if s.live.as_ref().is_some_and(|l| l.models.is_open()) {
        return models::key(s, ev, tx);
    }
    if ev.key == Key::Escape
        && s.live.is_some()
        && (tx.focus_within("ssh-browser") || tx.focused() == Some("ssh-browse"))
        && remote::dismiss_ssh_browser(s, tx)
    {
        return true;
    }
    if s.live.is_some() && live::live(s).panels.modal().is_some() {
        return runner::on_key(s, ev, tx) || panels::on_key(s, ev, tx);
    }
    if s.live.is_some() && tx.focus_within("rename-title") {
        return commands::rename::key(s, ev, tx);
    }
    if s.live.is_some() && commands::sessions::key(s, ev, tx) {
        return true;
    }
    if ev.key == Key::Escape
        && let Some(l) = &s.live
        && l.panels.overlay() == Some(panels::Screen::Stats)
        && overview::statistics::dismiss_menu(s, tx)
    {
        return true;
    }
    if ev.key == Key::Escape
        && let Some(l) = &mut s.live
        && l.panels.route_screen() == Some(panels::Screen::Subagents)
        && l.subagents.collapse_prompt(tx)
    {
        return true;
    }
    if let Some(l) = &s.live
        && l.panels.route_id().is_some()
    {
        if overview::shortcut(ev) {
            return overview::on_key(s, ev, tx);
        }
        if ev.key == Key::Escape {
            if l.panels.overlay() != Some(panels::Screen::Timeline)
                && !l.base_obscured()
                && !tx.focus_within("workspace-route")
            {
                if completion::on_key(s, ev, tx) || commands::side_key(s, ev, tx) {
                    return true;
                }
                if s.working() {
                    s.stop();
                    return true;
                }
            }
            panels::back(s, tx);
            return true;
        }
        if l.base_obscured() || tx.focus_within("workspace-route") {
            return runner::on_key(s, ev, tx) || panels::route_key(s, ev, tx);
        }
    }
    if s.live.is_some()
        && ev.key == Key::Escape
        && ["review-composer", "review-line-editor", "thread-reply-form"]
            .iter()
            .any(|k| tx.focus_within(k))
        && panels::close_review_editor(s, tx)
    {
        return true;
    }
    if s.live.is_some()
        && (overview::on_key(s, ev, tx)
            || questions::on_key(s, ev, tx)
            || split::on_key(s, ev, tx)
            || panels::review_file_shortcut(s, ev, tx)
            || live::sidebar_key(s, ev, tx)
            || completion::on_key(s, ev, tx)
            || panels::on_key(s, ev, tx)
            || commands::side_key(s, ev, tx))
    {
        return true;
    } else if shell::is_sidebar_toggle(ev) || ev.is_command('\\') {
        s.toggle_sidebar();
    } else if ev.is_command('i') && ev.mods.alt {
        s.inspector.toggle();
    } else if ev.is_command('n') && ev.mods.shift && s.live.is_some() {
        panels::open_launcher(s);
    } else if ev.is_command('n') {
        s.new_session();
    } else if ev.is_command('o') && s.live.is_some() {
        live::open_project(s, tx);
    } else if ev.is_command('l') {
        s.focus();
    } else if ev.key == Key::Escape && s.working() {
        s.stop();
    } else {
        return false;
    }
    true
}

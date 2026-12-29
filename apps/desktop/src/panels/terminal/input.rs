//! Input callbacks can outlive the tab, checkout or layer they were drawn for.
use rune::{KeyEvent, Tx};

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    terminal::{self, Tab, TerminalId},
};

use super::{note, terminal_visible};

fn visible_tab_mut<'a>(l: &'a mut Live, owner: &str, id: TerminalId) -> Option<&'a mut Tab> {
    if !terminal_visible(l, owner, id) {
        return None;
    }
    l.panels.terminals.get_mut(id)
}

pub(super) fn scroll_terminal(s: &mut Workspace, owner: &str, id: TerminalId, dy: f32) -> bool {
    let l = live_mut(s);
    let Some(tab) = visible_tab_mut(l, owner, id) else {
        return false;
    };
    let max = tab.session.scrollback_len() as f32;
    tab.scrollback_rows = (tab.scrollback_rows + dy / terminal::CELL_H).clamp(0.0, max);
    true
}

pub(super) fn terminal_key(
    s: &mut Workspace,
    owner: &str,
    id: TerminalId,
    ev: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    let l = live_mut(s);
    let Some(tab) = visible_tab_mut(l, owner, id) else {
        return false;
    };
    if clipboard_key(owner, id, ev, tx) {
        return true;
    }
    let application_cursor = tab.session.parser().screen().application_cursor();
    let Some(bytes) = terminal::encode(ev, tx.key_base(), application_cursor) else {
        return false;
    };
    if !send(tab, |session| session.write(bytes)) {
        note(l, owner, "This shell has exited.");
    }
    true
}

fn send(tab: &mut Tab, write: impl FnOnce(&terminal::PtySession) -> bool) -> bool {
    if !tab.session.is_running() {
        return false;
    }
    tab.scrollback_rows = 0.0;
    write(&tab.session)
}

fn clipboard_key(owner: &str, id: TerminalId, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = ev.mods;
    let ctrl_shift = mods.cmd && mods.ctrl && mods.shift && !mods.alt && !mods.logo;
    if ctrl_shift && ev.is_command('c') {
        if let Some(selection) = tx.text_selection() {
            tx.copy(selection.text().to_owned());
        }
        return true;
    }
    // Plain Ctrl+V quotes the next character in a Unix terminal.
    if (!mods.ctrl && ev.edit_command() == Some('v')) || (ctrl_shift && ev.is_command('v')) {
        // The OS may return the clipboard after the user switched checkout or tab.
        let target = (owner.to_owned(), id);
        tx.read_clipboard(move |s: &mut Workspace, content, tx| {
            if tx.focus_within("terminal-screen")
                && live(s).panels.terminal.focused.as_ref() == Some(&target)
            {
                paste(s, content.text());
            }
        });
        return true;
    }
    false
}

/// Paste into the focused terminal, using the shell's bracketed-paste mode.
pub(crate) fn paste(s: &mut Workspace, text: &str) {
    if text.is_empty() {
        return;
    }
    let l = live_mut(s);
    let Some((owner, id)) = l.panels.terminal.focused.clone() else {
        return;
    };
    let Some(tab) = visible_tab_mut(l, &owner, id) else {
        return;
    };
    if !send(tab, |session| session.paste(text)) {
        note(l, &owner, "This shell has exited.");
    }
}

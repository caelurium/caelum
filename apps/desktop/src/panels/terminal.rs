//! Terminal pane visibility, tab selection and explicit shell activation.
use std::{collections::HashMap, sync::Arc};

use caelum_core::application::Workspace as Application;
use portable_pty::PtySize;
use rune::Tx;

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    terminal::{self, MAX_COLS, MAX_ROWS, Spawn, TerminalId},
};

mod checkout;
mod input;
#[cfg(test)]
mod tests;
mod view;

pub(super) use checkout::repository;
pub(crate) use checkout::terminal_owner;
use checkout::{availability, connecting, current_owner, spawn_target};
pub(crate) use input::paste;
use input::{scroll_terminal, terminal_key};
pub(crate) use view::pane;

const SCREEN_PAD_X: f32 = 12.0;
const SCREEN_PAD_Y: f32 = 8.0;
const MIN_COLS: u16 = 20;
const MIN_ROWS: u16 = 4;

#[derive(Default)]
pub(crate) struct State {
    repository: Option<(usize, String)>,
    open: bool,
    /// A chosen side-pane width in points; zero means the default fit.
    width: f32,
    /// New and newly selected tabs use the grid last measured on screen.
    size: PtySize,
    /// The control that opened the pane, scoped to its workspace view.
    prior_focus: Option<super::navigation::Origin>,
    active: HashMap<String, TerminalId>,
    focused: Option<(String, TerminalId)>,
    /// A terminal requested from an explicit open action while its VM lane is
    /// still connecting. Only a visible, explicitly requested owner may use it.
    pending: Option<String>,
    notice: Option<Notice>,
}

struct Notice {
    owner: String,
    message: String,
}

impl State {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn restore_visibility(&mut self, open: bool) {
        self.repository = None;
        self.open = open;
        self.focused = None;
        self.prior_focus = None;
        self.pending = None;
    }

    #[cfg(test)]
    pub(crate) fn show_for_test(&mut self) {
        self.open = true;
    }

    pub(super) fn retain_open(
        &mut self,
        app: &Application,
        terminals: &mut terminal::Terminals,
    ) -> bool {
        let removed = terminals.retain_open(app);
        if removed {
            self.focused.take_if(|(_, id)| terminals.get(*id).is_none());
        }
        self.active
            .retain(|owner, _| terminal::owner_is_open(app, owner));
        self.pending
            .take_if(|owner| !terminal::owner_is_open(app, owner));
        self.notice
            .take_if(|notice| !terminal::owner_is_open(app, &notice.owner));
        removed
    }

    #[cfg(test)]
    pub(crate) fn focus_for_test(&mut self, owner: &str, id: TerminalId) {
        self.focused = Some((owner.to_owned(), id));
    }
}

fn note(l: &mut Live, owner: &str, message: impl Into<String>) {
    l.panels.terminal.notice = Some(Notice {
        owner: owner.to_owned(),
        message: message.into(),
    });
}

/// The pane is on screen: it is open and no workspace route has replaced the
/// base workspace. Overlays and modals layer over a pane that stays drawn.
fn panel_drawn(l: &Live) -> bool {
    l.panels.terminal.open && l.panels.route_id().is_none()
}

/// The pane may take input: it is drawn, and no overlay or modal sits over it.
/// Layout and PTY sizing still follow `panel_drawn`; only keyboard, paste and
/// wheel input wait for the top layer to close.
pub(crate) fn terminal_panel_visible(l: &Live) -> bool {
    l.panels.terminal.open && l.terminal_unobscured()
}

fn terminal_visible(l: &Live, owner: &str, id: TerminalId) -> bool {
    terminal_panel_visible(l) && active_tab(l, owner, id)
}

fn active_tab(l: &Live, owner: &str, id: TerminalId) -> bool {
    current_owner(l, owner) && active_id(l, owner) == Some(id)
}

fn selected_tab<'a>(l: &'a Live, owner: &str) -> Option<&'a terminal::Tab> {
    let id = *l.panels.terminal.active.get(owner)?;
    l.panels.terminals.get(id).filter(|tab| tab.owner == owner)
}

fn active_id(l: &Live, owner: &str) -> Option<TerminalId> {
    selected_tab(l, owner)
        .or_else(|| l.panels.terminals.tabs_for(owner).next())
        .map(|tab| tab.id)
}

/// The shell an explicit Open Terminal should enter: the selected tab while it
/// is unexited, otherwise any other unexited shell for the same checkout.
/// Exited tabs stay visible as transcripts and keep their buffered screen.
fn live_id(l: &Live, owner: &str) -> Option<TerminalId> {
    selected_tab(l, owner)
        .filter(|tab| !tab.session.has_exited())
        .or_else(|| {
            l.panels
                .terminals
                .tabs_for(owner)
                .find(|tab| !tab.session.has_exited())
        })
        .map(|tab| tab.id)
}

fn grid([_, _, width, height]: [f32; 4], cell_width: f32, scale: f32) -> PtySize {
    let cols = (((width - SCREEN_PAD_X * 2.0) / cell_width) as u16).clamp(MIN_COLS, MAX_COLS);
    let rows =
        (((height - SCREEN_PAD_Y * 2.0) / terminal::CELL_H) as u16).clamp(MIN_ROWS, MAX_ROWS);
    PtySize {
        cols,
        rows,
        pixel_width: (f32::from(cols) * cell_width * scale).round() as u16,
        pixel_height: (f32::from(rows) * terminal::CELL_H * scale).round() as u16,
    }
}

fn focus_terminal(l: &mut Live, owner: &str, id: TerminalId, tx: &mut Tx) {
    l.panels.terminal.active.insert(owner.to_owned(), id);
    l.panels.terminal.focused = Some((owner.to_owned(), id));
    l.panels.terminal.pending = None;
    l.panels.terminal.notice = None;
    // Switching tabs may not move the pane. Fit the new PTY even under a modal.
    if panel_drawn(l)
        && let Some(tab) = l.panels.terminals.get(id)
    {
        tab.session.resize(l.panels.terminal.size);
    }
    if terminal_panel_visible(l) {
        tx.focus_when_shown("terminal-screen", false);
    }
}

fn spawn_terminal(l: &mut Live, owner: &str, spawn: Spawn, tx: &mut Tx) {
    let size = l.panels.terminal.size;
    let wake = l.waker().unwrap_or_else(|| Arc::new(|| {}));
    match l.panels.terminals.spawn(owner, spawn, size, wake) {
        Ok(id) => focus_terminal(l, owner, id, tx),
        Err(error) => {
            l.panels.terminal.pending = None;
            note(l, owner, error);
        }
    }
}

fn hide(s: &mut Workspace, tx: &mut Tx) {
    s.compact_sidebar.end_peek();
    let l = live_mut(s);
    let pane = &mut l.panels.terminal;
    pane.open = false;
    pane.repository = None;
    pane.pending = None;
    pane.focused = None;
    pane.notice = None;
    if let Some(key) = pane
        .prior_focus
        .take()
        .and_then(|origin| origin.into_focus(l))
    {
        tx.focus(key, false);
    } else {
        l.focus();
    }
}

/// Explicit Terminal activation: show the pane, then focus the active shell for
/// the displayed checkout or create its first one. This is the only path that
/// may create a shell besides `+`. Showing another checkout or resizing the pane
/// never creates a shell.
pub(crate) fn open(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    l.panels.terminal.repository = None;
    l.panels.clear_routes();
    l.panels.terminal.open = true;
    let Some(owner) = terminal_owner(l) else {
        l.panels.terminal.pending = None;
        return;
    };
    if terminal_panel_visible(l) {
        activate(l, owner, tx);
    }
}

/// Complete an explicit request, or keep it pending until its SSH lane is ready.
fn activate(l: &mut Live, owner: String, tx: &mut Tx) -> bool {
    if let Some(id) = live_id(l, &owner) {
        focus_terminal(l, &owner, id, tx);
        return true;
    }
    match spawn_target(l, &owner) {
        Ok(spawn) => spawn_terminal(l, &owner, spawn, tx),
        Err(_) if connecting(l, &owner) => {
            l.panels.terminal.pending = Some(owner);
            l.panels.terminal.notice = None;
            return false;
        }
        Err(reason) => {
            l.panels.terminal.pending = None;
            note(l, &owner, reason);
        }
    }
    true
}

/// The Terminal shortcut: hide an open pane, otherwise perform an explicit
/// open. Repeats never spawn from the view; only an explicit call may create a
/// shell.
pub(crate) fn toggle(s: &mut Workspace, tx: &mut Tx) {
    if live(s).panels.terminal.open {
        hide(s, tx);
    } else {
        let l = live_mut(s);
        l.panels.terminal.prior_focus = Some(super::navigation::Origin::new(
            l,
            tx.focused().map(str::to_owned),
        ));
        open(s, tx);
    }
}

/// Resolve a pending explicit open after the VM lane reports Connected. The
/// request is dropped if the pane hides, the owner changes, or the lane is
/// disconnected; no render call can start a shell.
pub(crate) fn poll_open(l: &mut Live, tx: &mut Tx) -> bool {
    let Some(owner) = l.panels.terminal.pending.take() else {
        return false;
    };
    if !terminal_panel_visible(l) || !current_owner(l, &owner) {
        return true;
    }
    activate(l, owner, tx)
}

fn new_terminal(s: &mut Workspace, owner: String, tx: &mut Tx) {
    let l = live_mut(s);
    // A click that was queued before a Home/VM switch must not open a shell in
    // the checkout that happens to be current now.
    if !terminal_panel_visible(l) || !current_owner(l, &owner) {
        return;
    }
    match spawn_target(l, &owner) {
        Ok(spawn) => spawn_terminal(l, &owner, spawn, tx),
        Err(reason) => note(l, &owner, reason),
    }
}

fn close_terminal(s: &mut Workspace, owner: String, id: TerminalId, tx: &mut Tx) {
    let l = live_mut(s);
    if !terminal_visible(l, &owner, id) || !l.panels.terminals.remove(id) {
        return;
    }
    let next = l.panels.terminals.tabs_for(&owner).next().map(|tab| tab.id);
    if let Some(next) = next {
        focus_terminal(l, &owner, next, tx);
    } else {
        l.panels.terminal.active.remove(&owner);
        hide(s, tx);
    }
}

fn select_terminal(s: &mut Workspace, owner: String, id: TerminalId, tx: &mut Tx) {
    let l = live_mut(s);
    if !panel_drawn(l)
        || !current_owner(l, &owner)
        || l.panels
            .terminals
            .get(id)
            .is_none_or(|tab| tab.owner != owner)
    {
        return;
    }
    focus_terminal(l, &owner, id, tx);
}

fn resize(s: &mut Workspace, owner: &str, id: TerminalId, size: PtySize) {
    let l = live_mut(s);
    if panel_drawn(l)
        && active_tab(l, owner, id)
        && let Some(tab) = l.panels.terminals.get(id)
    {
        tab.session.resize(size);
        l.panels.terminal.size = size;
    }
}

/// Offline first-run scene: a parsed prompt and result, with no child process.
pub(crate) fn scene(s: &mut Workspace) {
    let l = live_mut(s);
    let owner = l
        .app
        .active_project
        .clone()
        .unwrap_or_else(|| "/projects/caelum".into());
    l.panels.terminals = Default::default();
    let first = l
        .panels
        .terminals
        .fixture(&owner, "Terminal 1", 60, 24, FIXTURE);
    l.panels.terminals.fixture(
        &owner,
        "Terminal 2",
        60,
        24,
        b"$ cargo test --workspace\r\ntest result: ok\r\n",
    );
    l.panels.terminal = State {
        open: true,
        active: HashMap::from([(owner, first)]),
        ..Default::default()
    };
    l.panels.clear_routes();
}

const FIXTURE: &[u8] = b"\x1b[36m$\x1b[0m git status\r\n\
\x1b[1mOn branch main\x1b[0m\r\n\
\r\n\
nothing to commit, working tree clean\r\n\
\r\n\
\x1b[36m$\x1b[0m ";

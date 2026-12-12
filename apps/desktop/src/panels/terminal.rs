use std::{collections::HashMap, path::Path, sync::Arc};

use caelum_core::application::Workspace as Application;
use portable_pty::PtySize;
use rune::{KeyEvent, Tx};

pub(crate) use crate::checkouts::displayed_checkout as terminal_owner;
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    terminal::{self, MAX_COLS, MAX_ROWS, Spawn, TerminalId},
};

mod view;
pub(crate) use view::pane;

const SCREEN_PAD_X: f32 = 12.0;
const SCREEN_PAD_Y: f32 = 8.0;
const MIN_COLS: u16 = 20;
const MIN_ROWS: u16 = 4;

#[derive(Default)]
pub(crate) struct State {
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

/// A console command always runs on the local machine. VM project keys and
/// checkouts that are no longer present must never fall back to a local process.
fn owned_local_checkout<'a>(
    app: &Application,
    project: Option<&'a str>,
) -> Result<&'a str, &'static str> {
    let project = project.ok_or("No checkout is selected.")?;
    if project.starts_with("ssh://") {
        return Err("This checkout runs over SSH. Local terminals are unavailable.");
    }
    if caelum_core::remote::native::checkout_id(project).is_some() {
        return Err("This checkout runs on a VM. Local terminals are unavailable.");
    }
    if !app.project_is_open(project) || !app.checkout_available(project) {
        return Err("This checkout is no longer available locally.");
    }
    Ok(project)
}

pub(crate) fn local_cwd(app: &Application, project: Option<&str>) -> Result<String, &'static str> {
    let project = owned_local_checkout(app, project)?;
    if !Path::new(project).is_dir() {
        return Err("This checkout is no longer available locally.");
    }
    Ok(project.to_owned())
}

fn current_owner(l: &Live, owner: &str) -> bool {
    terminal_owner(l).as_deref() == Some(owner)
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
    terminal_panel_visible(l) && current_owner(l, owner) && active_id(l, owner) == Some(id)
}

fn visible_tab_mut<'a>(
    l: &'a mut Live,
    owner: &str,
    id: TerminalId,
) -> Option<&'a mut terminal::Tab> {
    if !terminal_visible(l, owner, id) {
        return None;
    }
    l.panels.terminals.get_mut(id)
}

/// The active tab for sizing, independent of keyboard/overlay focus. A pane
/// layered over by a modal still lays its shell out at the pane's size.
fn drawn_tab_mut<'a>(
    l: &'a mut Live,
    owner: &str,
    id: TerminalId,
) -> Option<&'a mut terminal::Tab> {
    if !panel_drawn(l) || !current_owner(l, owner) || active_id(l, owner) != Some(id) {
        return None;
    }
    l.panels.terminals.get_mut(id)
}

fn vm_launch(
    l: &Live,
    owner: &str,
) -> Result<caelum_core::remote::native::terminal::Launch, String> {
    let launch = l.native.terminal(owner)?;
    if !crate::remote::native::project_ready(l, owner) {
        return Err("This VM checkout is no longer available.".into());
    }
    Ok(launch)
}

fn availability(l: &Live, owner: Option<&str>) -> Result<(), String> {
    let owner = owner.ok_or("No checkout is selected.")?;
    if caelum_core::remote::native::checkout_id(owner).is_some() {
        vm_launch(l, owner).map(|_| ())
    } else {
        owned_local_checkout(&l.app, Some(owner))
            .map(|_| ())
            .map_err(str::to_owned)
    }
}

fn spawn_target(l: &Live, owner: &str) -> Result<Spawn, String> {
    if caelum_core::remote::native::checkout_id(owner).is_some() {
        let launch = vm_launch(l, owner)?;
        return Ok(Spawn::detached(launch.program(), launch.args()));
    }
    let cwd = local_cwd(&l.app, Some(owner))?;
    Ok(Spawn::local_shell(cwd))
}

fn active_id(l: &Live, owner: &str) -> Option<TerminalId> {
    l.panels
        .terminal
        .active
        .get(owner)
        .copied()
        .filter(|id| {
            l.panels
                .terminals
                .get(*id)
                .is_some_and(|tab| tab.owner == owner)
        })
        .or_else(|| l.panels.terminals.tabs_for(owner).next().map(|tab| tab.id))
}

/// The shell an explicit Open Terminal should enter: the selected tab while it
/// is unexited, otherwise any other unexited shell for the same checkout.
/// Exited tabs stay visible as transcripts and keep their buffered screen.
fn live_id(l: &Live, owner: &str) -> Option<TerminalId> {
    let terminals = &l.panels.terminals;
    active_id(l, owner)
        .and_then(|id| terminals.get(id))
        .filter(|tab| !tab.session.has_exited())
        .or_else(|| {
            terminals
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

/// Switching tabs may not move the pane, so fit the newly active PTY explicitly.
fn fit_tab(l: &mut Live, owner: &str, id: TerminalId) {
    let size = l.panels.terminal.size;
    if let Some(tab) = drawn_tab_mut(l, owner, id) {
        tab.session.resize(size);
    }
}

fn focus_terminal(l: &mut Live, owner: &str, id: TerminalId, tx: &mut Tx) {
    l.panels.terminal.active.insert(owner.to_owned(), id);
    l.panels.terminal.focused = Some((owner.to_owned(), id));
    l.panels.terminal.pending = None;
    l.panels.terminal.notice = None;
    fit_tab(l, owner, id);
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

/// Whether the owner can still produce a terminal if its VM lane finishes
/// connecting. A disconnected or removed checkout must never leave a pending
/// spawn behind, and a local checkout never waits.
fn connecting(l: &Live, owner: &str) -> bool {
    let Some(id) = caelum_core::remote::native::checkout_id(owner) else {
        return false;
    };
    // Match the lane's own authenticated gate: a ready checkout from another
    // account, or a signed-out app, must never wait behind a pending terminal.
    if !crate::remote::native::project_ready(l, owner) {
        return false;
    }
    match l
        .native
        .status(caelum_core::remote::native::lane(owner).unwrap_or(id))
    {
        Some(caelum_core::remote::native::Status::Connecting) => true,
        Some(_) => false,
        None => l
            .app
            .remote
            .saved
            .checkouts
            .get(id)
            .is_some_and(|checkout| checkout.native_target().is_some()),
    }
}

fn hide(s: &mut Workspace, tx: &mut Tx) {
    s.compact_sidebar.end_peek();
    let l = live_mut(s);
    let pane = &mut l.panels.terminal;
    pane.open = false;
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
    let Some(owner) = l.panels.terminal.pending.clone() else {
        return false;
    };
    if !terminal_panel_visible(l) || !current_owner(l, &owner) {
        l.panels.terminal.pending = None;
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
    let spawn = match spawn_target(l, &owner) {
        Ok(spawn) => spawn,
        Err(reason) => {
            note(l, &owner, reason);
            return;
        }
    };
    spawn_terminal(l, &owner, spawn, tx);
}

fn close_terminal(s: &mut Workspace, owner: String, id: TerminalId, tx: &mut Tx) {
    let fold = {
        let l = live_mut(s);
        if !terminal_visible(l, &owner, id) {
            return;
        }
        if !l.panels.terminals.remove(id) {
            return;
        }
        let next = l.panels.terminals.tabs_for(&owner).next().map(|tab| tab.id);
        match next {
            Some(next) => {
                focus_terminal(l, &owner, next, tx);
                false
            }
            None => {
                l.panels.terminal.active.remove(&owner);
                l.panels.terminal.focused = None;
                l.panels.terminal.notice = None;
                true
            }
        }
    };
    if fold {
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

fn scroll_terminal(s: &mut Workspace, owner: &str, id: TerminalId, dy: f32) -> bool {
    let l = live_mut(s);
    let Some(tab) = visible_tab_mut(l, owner, id) else {
        return false;
    };
    let max = tab.session.scrollback_len() as f32;
    tab.scrollback_rows = (tab.scrollback_rows + dy / terminal::CELL_H).clamp(0.0, max);
    true
}

fn resize(s: &mut Workspace, owner: &str, id: TerminalId, size: PtySize) {
    let l = live_mut(s);
    let Some(tab) = drawn_tab_mut(l, owner, id) else {
        return;
    };
    tab.session.resize(size);
    l.panels.terminal.size = size;
}

fn terminal_key(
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
    if !tab.session.is_running() {
        note(l, owner, "This shell has exited.");
        return true;
    }
    tab.scrollback_rows = 0.0;
    if !tab.session.write(bytes) {
        note(l, owner, "This shell has exited.");
    }
    true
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
    if !tab.session.is_running() {
        note(l, &owner, "This shell has exited.");
        return;
    }
    tab.scrollback_rows = 0.0;
    if !tab.session.paste(text) {
        note(l, &owner, "This shell has exited.");
    }
}

/// Offline first-run scene: a parsed prompt and result, with no child process.
pub(crate) fn scene(s: &mut Workspace) {
    {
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
}

const FIXTURE: &[u8] = b"\x1b[36m$\x1b[0m git status\r\n\
\x1b[1mOn branch main\x1b[0m\r\n\
\r\n\
nothing to commit, working tree clean\r\n\
\r\n\
\x1b[36m$\x1b[0m ";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::Screen;
    use crate::split::{ActivePane, SecondaryPane};
    use rune::Key;

    #[test]
    fn a_stale_console_cannot_run_in_the_previous_conversations_checkout() {
        let mut state = crate::evaluation::design();
        let previous = checkout("previous");
        let previous = previous.to_str().unwrap();
        let l = live_mut(&mut state);
        l.app.projects.push(caelum_protocol::ProjectInfo {
            name: "Previous checkout".into(),
            path: previous.into(),
        });
        l.app.active_project = Some(previous.into());
        l.panels.screen = Screen::Home;
        l.panels.terminal.show_for_test();
        for owner in [Some("boat://checkout/example"), None] {
            live_mut(&mut state).app.home.draft.project = owner.map(str::to_owned);
            new_terminal(&mut state, previous.into(), &mut Tx::default());
            assert_eq!(live(&state).panels.terminals.tabs_for(previous).count(), 0);
        }
        live_mut(&mut state).panels.screen = Screen::Remote;
        new_terminal(&mut state, previous.into(), &mut Tx::default());
        assert_eq!(live(&state).panels.terminals.tabs_for(previous).count(), 0);
        std::fs::remove_dir(previous).unwrap();
    }

    fn screen_size(state: &Workspace, id: TerminalId) -> (u16, u16) {
        let size = live(state)
            .panels
            .terminals
            .get(id)
            .unwrap()
            .session
            .parser()
            .screen()
            .size();
        (size.0.get(), size.1.get())
    }

    fn checkout(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "caelum-terminal-guard-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn app(project: &Path) -> Application {
        let mut app = Application::default();
        app.projects.push(caelum_protocol::ProjectInfo {
            name: "fixture".into(),
            path: project.to_string_lossy().into_owned(),
        });
        app
    }

    #[test]
    fn local_commands_never_run_at_a_vm_project_key() {
        let app = Application::default();
        assert!(local_cwd(&app, Some("boat://checkout/machine/project")).is_err());
    }

    #[test]
    fn local_commands_require_an_open_checkout() {
        let app = Application::default();
        assert!(local_cwd(&app, Some("/tmp/caelum-not-open")).is_err());
        assert!(local_cwd(&app, None).is_err());
    }

    #[test]
    fn local_commands_reject_a_checkout_that_disappeared() {
        let path = checkout("disappeared");
        let app = app(&path);
        std::fs::remove_dir_all(&path).unwrap();
        assert!(local_cwd(&app, Some(path.to_str().unwrap())).is_err());
    }

    #[test]
    fn local_commands_accept_an_open_checkout_on_disk() {
        let path = checkout("open");
        let app = app(&path);
        assert_eq!(
            local_cwd(&app, Some(path.to_str().unwrap())).unwrap(),
            path.to_string_lossy()
        );
    }

    #[test]
    fn handler_rechecks_before_each_run() {
        let path = checkout("recheck");
        let app = app(&path);
        assert!(local_cwd(&app, Some(path.to_str().unwrap())).is_ok());
        // The active checkout can change between drawing the prompt and Enter.
        assert!(local_cwd(&app, Some("boat://checkout/machine/project")).is_err());
    }

    #[test]
    fn remote_screen_owns_its_selected_checkout_without_an_active_project() {
        let mut state = Workspace::live(None);
        let l = live_mut(&mut state);
        l.app.remote.saved.selected = Some("machine".into());
        l.panels.screen = Screen::Remote;
        l.panels.terminal.show_for_test();
        let owner = "boat://checkout/machine";
        let id = l
            .panels
            .terminals
            .fixture(owner, "Terminal 1", 40, 8, b"$ ");
        assert!(terminal_visible(l, owner, id));
        assert_eq!(
            terminal_owner(l).as_deref(),
            Some("boat://checkout/machine")
        );
        assert!(spawn_target(l, "boat://checkout/machine").is_err());
        l.app.remote.saved.selected = Some("other".into());
        assert!(!terminal_visible(l, owner, id));
    }

    #[test]
    fn remote_screen_without_a_selection_never_falls_back_to_a_local_checkout() {
        let mut state = Workspace::live(None);
        let l = live_mut(&mut state);
        l.app.active_project = Some("/projects/local".into());
        l.app.remote.saved.selected = None;
        l.panels.screen = Screen::Remote;
        assert_eq!(terminal_owner(l), None);
        assert!(availability(l, None).is_err());
    }

    #[test]
    fn a_runner_lane_is_pinned_to_its_base_checkout() {
        let mut state = Workspace::live(None);
        let l = live_mut(&mut state);
        l.app.active_project = Some("boat://checkout/machine/opencode".into());
        l.panels.screen = Screen::Files;
        assert_eq!(
            terminal_owner(l).as_deref(),
            Some("boat://checkout/machine")
        );
        assert!(spawn_target(l, "boat://checkout/machine").is_err());
    }

    #[test]
    fn home_vm_destination_wins_over_the_previous_conversation_checkout() {
        let mut state = Workspace::live(None);
        let l = live_mut(&mut state);
        l.app.active_project = Some("/projects/local".into());
        l.app.home.draft.project = Some("boat://checkout/machine".into());
        l.panels.screen = Screen::Home;
        assert_eq!(
            terminal_owner(l).as_deref(),
            Some("boat://checkout/machine")
        );
        assert!(spawn_target(l, "boat://checkout/machine").is_err());
    }

    #[test]
    fn home_general_has_no_terminal_owner() {
        let mut state = Workspace::live(None);
        let l = live_mut(&mut state);
        l.app.active_project = Some("/projects/local".into());
        l.app.home.draft.project = None;
        l.panels.screen = Screen::Home;
        assert_eq!(terminal_owner(l), None);
        assert!(availability(l, None).is_err());
    }

    #[test]
    fn wheel_scrolls_the_active_terminal_history_and_returns_to_live() {
        let mut state = Workspace::live(None);
        let mut history = String::new();
        for index in 0..40 {
            history.push_str(&format!("history-line-{index}\r\n"));
        }
        let id = {
            let l = state.live.as_mut().unwrap();
            l.app.active_project = Some("/projects/history".into());
            l.panels.screen = Screen::Files;
            l.panels.terminal.show_for_test();
            let id = l.panels.terminals.fixture(
                "/projects/history",
                "Terminal 1",
                40,
                8,
                history.as_bytes(),
            );
            l.panels
                .terminal
                .active
                .insert("/projects/history".into(), id);
            id
        };
        assert!(scroll_terminal(&mut state, "/projects/history", id, 120.0));
        assert!(
            live(&state)
                .panels
                .terminals
                .get(id)
                .unwrap()
                .scrollback_rows
                > 0.0
        );
        assert!(scroll_terminal(
            &mut state,
            "/projects/history",
            id,
            -10_000.0
        ));
        assert_eq!(
            live(&state)
                .panels
                .terminals
                .get(id)
                .unwrap()
                .scrollback_rows,
            0.0
        );
    }

    #[test]
    fn terminal_view_state_survives_disconnect_but_not_checkout_removal() {
        let mut state = crate::evaluation::design();
        crate::remote::scene(&mut state, "remote-changes");
        let owner = "boat://checkout/checkout-example";
        let l = live_mut(&mut state);
        l.panels.screen = Screen::Remote;
        l.panels.terminal.show_for_test();
        let id = l
            .panels
            .terminals
            .fixture(owner, "Terminal 1", 40, 4, &b"history\r\n".repeat(16));
        l.panels.terminal.focus_for_test(owner, id);
        assert!(scroll_terminal(
            &mut state,
            owner,
            id,
            3.5 * terminal::CELL_H
        ));

        let l = live_mut(&mut state);
        let target = l.app.remote.saved.checkouts["checkout-example"]
            .native_target()
            .unwrap();
        l.native.fixture("checkout-example", target, true);
        note(l, owner, "Connection closed");
        l.sync_panels();
        assert_eq!(l.panels.terminals.get(id).unwrap().scrollback_rows, 3.5);
        let notice = l.panels.terminal.notice.as_ref().unwrap();
        assert_eq!(
            (notice.owner.as_str(), notice.message.as_str()),
            (owner, "Connection closed")
        );
        assert_eq!(l.panels.terminal.focused.as_ref().unwrap().1, id);

        let checkout = l
            .app
            .remote
            .saved
            .checkouts
            .remove("checkout-example")
            .unwrap();
        l.sync_panels();
        assert!(l.panels.terminals.get(id).is_none());
        assert!(l.panels.terminal.notice.is_none());
        assert!(l.panels.terminal.focused.is_none());

        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-example".into(), checkout);
        l.sync_panels();
        assert!(l.panels.terminals.tabs_for(owner).next().is_none());
        assert!(l.panels.terminal.notice.is_none());
    }

    #[test]
    fn key_and_paste_from_a_hidden_tab_or_hidden_pane_are_ignored() {
        let mut state = Workspace::live(None);
        let (first, second) = {
            let l = state.live.as_mut().unwrap();
            l.app.active_project = Some("/projects/history".into());
            l.panels.screen = Screen::Files;
            l.panels.terminal.show_for_test();
            let first = l.panels.terminals.fixture(
                "/projects/history",
                "Terminal 1",
                40,
                8,
                b"$ first\r\n",
            );
            let second = l.panels.terminals.fixture(
                "/projects/history",
                "Terminal 2",
                40,
                8,
                b"$ second\r\n",
            );
            l.panels
                .terminal
                .active
                .insert("/projects/history".into(), second);
            l.panels.terminal.focus_for_test("/projects/history", first);
            (first, second)
        };
        let event = KeyEvent {
            key: Key::Text("x".into()),
            mods: Default::default(),
        };
        assert!(!terminal_key(
            &mut state,
            "/projects/history",
            first,
            &event,
            &mut Tx::default()
        ));
        assert!(
            state
                .live
                .as_ref()
                .unwrap()
                .panels
                .terminal
                .notice
                .is_none()
        );
        hide(&mut state, &mut Tx::default());
        paste(&mut state, "hidden paste");
        assert!(
            state
                .live
                .as_ref()
                .unwrap()
                .panels
                .terminal
                .notice
                .is_none()
        );
        assert_eq!(
            state
                .live
                .as_ref()
                .unwrap()
                .panels
                .terminals
                .get(second)
                .unwrap()
                .id,
            second
        );
    }

    #[test]
    fn conversation_follows_the_focused_secondary_checkout() {
        let mut state = Workspace::live(None);
        let l = state.live.as_mut().unwrap();
        l.app.active_project = Some("/projects/primary".into());
        let primary = l.app.new_session(caelum_core::application::Scope {
            project: "/projects/primary".into(),
            provider: caelum_core::application::Provider::Codex,
        });
        l.app.select(primary);
        let secondary = l.app.new_session(caelum_core::application::Scope {
            project: "/projects/secondary".into(),
            provider: caelum_core::application::Provider::Codex,
        });
        l.split.deck = vec![SecondaryPane::Session(secondary)];
        l.split.active = ActivePane::Secondary;
        l.panels.screen = Screen::Conversation;
        assert_eq!(terminal_owner(l).as_deref(), Some("/projects/secondary"));
    }

    #[test]
    fn a_general_session_never_borrows_the_previous_project_checkout() {
        let mut state = Workspace::live(None);
        let l = state.live.as_mut().unwrap();
        l.app.active_project = Some("/projects/local".into());
        let index = l.app.new_session(caelum_core::application::Scope {
            project: "/projects/local".into(),
            provider: caelum_core::application::Provider::Codex,
        });
        l.app.sessions[index].unbound = true;
        l.app.select(index);
        l.panels.screen = Screen::Conversation;
        assert_eq!(terminal_owner(l), None);
        assert!(availability(l, None).is_err());
    }

    #[test]
    fn a_pending_open_is_dropped_when_the_displayed_owner_changes() {
        let mut state = Workspace::live(None);
        {
            let l = state.live.as_mut().unwrap();
            l.app.active_project = Some("/projects/local".into());
            l.app.home.draft.project = Some("/projects/local".into());
            l.panels.screen = Screen::Home;
            l.panels.terminal.show_for_test();
            l.panels.terminal.pending = Some("boat://checkout/machine".into());
        }
        let l = state.live.as_mut().unwrap();
        assert!(poll_open(l, &mut Tx::default()));
        assert_eq!(l.panels.terminal.pending, None);
        assert_eq!(l.panels.terminals.tabs_for("/projects/local").count(), 0);
    }

    #[test]
    fn a_pending_vm_open_waits_only_for_the_signed_in_owners_ready_lane() {
        let mut state = crate::evaluation::design();
        crate::remote::scene(&mut state, "remote-changes");
        let owner = "boat://checkout/checkout-example";
        {
            let l = state.live.as_mut().unwrap();
            l.panels.screen = Screen::Remote;
            l.panels.terminal.show_for_test();
            assert!(
                connecting(l, owner),
                "a ready checkout from the signed-in account may wait for its lane"
            );
            l.app.remote.inventory.as_mut().unwrap().account = "another-account".into();
            assert!(
                !connecting(l, owner),
                "a ready VM from another account must not show Connecting"
            );
            l.panels.terminal.pending = Some(owner.into());
        }
        let l = state.live.as_mut().unwrap();
        assert!(poll_open(l, &mut Tx::default()));
        assert_eq!(
            l.panels.terminal.pending, None,
            "changing the account drops the stale pending request"
        );
        assert_eq!(l.panels.terminals.tabs_for(owner).count(), 0);
    }

    #[test]
    fn a_pending_open_never_spawns_once_the_pane_is_hidden() {
        let mut state = Workspace::live(None);
        {
            let l = state.live.as_mut().unwrap();
            l.app.active_project = Some("/projects/local".into());
            l.panels.screen = Screen::Files;
            l.panels.terminal.show_for_test();
            l.panels.terminal.pending = Some("/projects/local".into());
        }
        hide(&mut state, &mut Tx::default());
        let l = state.live.as_mut().unwrap();
        assert!(!poll_open(l, &mut Tx::default()));
        assert_eq!(l.panels.terminal.pending, None);
        assert_eq!(l.panels.terminals.tabs_for("/projects/local").count(), 0);
    }

    #[test]
    fn callbacks_from_the_previous_checkout_cannot_touch_the_next_one() {
        let mut state = Workspace::live(None);
        let id = {
            let l = state.live.as_mut().unwrap();
            l.app.active_project = Some("/projects/previous".into());
            l.panels.screen = Screen::Remote;
            l.panels.terminal.show_for_test();
            l.app.remote.saved.selected = Some("next".into());
            let id = l.panels.terminals.fixture(
                "/projects/previous",
                "Terminal 1",
                40,
                8,
                b"$ previous\r\n",
            );
            l.panels.terminal.focused = Some(("/projects/previous".into(), id));
            id
        };
        let event = KeyEvent {
            key: Key::Text("x".into()),
            mods: Default::default(),
        };
        assert!(!terminal_key(
            &mut state,
            "/projects/previous",
            id,
            &event,
            &mut Tx::default()
        ));
        paste(&mut state, "stale text");
        let l = state.live.as_ref().unwrap();
        assert!(l.panels.terminal.notice.is_none());
        assert_eq!(l.panels.terminals.tabs_for("/projects/previous").count(), 1);
    }

    #[test]
    fn open_and_hide_are_independent_of_the_inspector() {
        let mut state = Workspace::live(None);
        {
            let l = live_mut(&mut state);
            l.app.active_project = Some("/projects/local".into());
            l.panels.screen = Screen::Home;
            l.app.home.draft.project = None;
        }
        state.inspector.set_open(false);
        open(&mut state, &mut Tx::default());
        assert!(live(&state).panels.terminal.is_open());
        assert!(
            !state.inspector.is_open(),
            "opening never changes the inspector"
        );
        assert_eq!(
            live(&state)
                .panels
                .terminals
                .tabs_for("/projects/local")
                .count(),
            0
        );

        toggle(&mut state, &mut Tx::default());
        assert!(!live(&state).panels.terminal.is_open());
        assert!(!state.inspector.is_open());
    }

    #[test]
    fn closing_the_last_tab_folds_the_pane_away() {
        let mut state = Workspace::live(None);
        let owner = "/projects/history";
        let id = {
            let l = state.live.as_mut().unwrap();
            l.app.active_project = Some(owner.into());
            l.panels.screen = Screen::Files;
            l.panels.terminal.show_for_test();
            let id = l
                .panels
                .terminals
                .fixture(owner, "Terminal 1", 40, 8, b"$ history\r\n");
            l.panels.terminal.active.insert(owner.into(), id);
            id
        };
        close_terminal(&mut state, owner.into(), id, &mut Tx::default());
        let l = live(&state);
        assert!(!l.panels.terminal.is_open());
        assert!(l.panels.terminals.tabs_for(owner).next().is_none());
    }

    #[test]
    fn a_newly_selected_tab_takes_the_cached_pane_size_even_under_a_layer() {
        let mut state = Workspace::live(None);
        let owner = "/projects/history";
        let size = grid([0.0, 0.0, 690.0, 170.0], 8.0, 2.0);
        let expected = (size.rows, size.cols);
        let (first, second) = {
            let l = state.live.as_mut().unwrap();
            l.app.active_project = Some(owner.into());
            l.panels.screen = Screen::Files;
            l.panels.terminal.show_for_test();
            l.panels.terminal.size = size;
            let first = l
                .panels
                .terminals
                .fixture(owner, "Terminal 1", 20, 4, b"$ first\r\n");
            let second = l
                .panels
                .terminals
                .fixture(owner, "Terminal 2", 20, 4, b"$ second\r\n");
            l.panels.terminal.active.insert(owner.into(), first);
            (first, second)
        };
        select_terminal(&mut state, owner.into(), first, &mut Tx::default());
        assert_eq!(screen_size(&state, first), expected);
        select_terminal(&mut state, owner.into(), second, &mut Tx::default());
        assert_eq!(screen_size(&state, second), expected);

        // Layers may obscure keyboard focus, but the drawn pane keeps sizing.
        live_mut(&mut state).panels.set_overlay(Some(Screen::Fork));
        select_terminal(&mut state, owner.into(), first, &mut Tx::default());
        assert_eq!(screen_size(&state, first), expected);
    }
}

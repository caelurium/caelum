use std::{collections::HashMap, path::Path, sync::Arc};

use caelum_core::application::Workspace as Application;
use rune::{El, KeyEvent, TextStyle, Tx, col, row};
use rune_kit::{Kit, ScrollBar, glyphs};

use super::Screen;
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    quiet_button,
    terminal::{self, MAX_COLS, MAX_ROWS, Spawn, TerminalId},
    ui,
};

const SCREEN_PAD: f32 = 8.0;
const MIN_COLS: u16 = 20;
const MIN_ROWS: u16 = 4;

#[derive(Default)]
pub(crate) struct State {
    active: HashMap<String, TerminalId>,
    focused: Option<(String, TerminalId)>,
    scrollback: HashMap<TerminalId, f32>,
    /// A terminal requested from an explicit open action while its VM lane is
    /// still connecting. Only a visible, explicitly requested owner may use it.
    pending: Option<String>,
    notice: Option<String>,
    notice_owner: Option<String>,
}

fn note(l: &mut Live, owner: Option<&str>, message: impl Into<String>) {
    l.panels.terminal.notice = Some(message.into());
    l.panels.terminal.notice_owner = owner.map(str::to_owned);
}

fn owner_is_open(app: &Application, owner: &str) -> bool {
    if let Some(id) = caelum_core::remote::native::checkout_id(owner) {
        app.remote.saved.checkouts.contains_key(id)
    } else {
        app.project_is_open(owner)
    }
}

impl State {
    pub(crate) fn retain(&mut self, app: &Application) {
        self.active.retain(|owner, _| owner_is_open(app, owner));
        if self
            .pending
            .as_deref()
            .is_some_and(|owner| !owner_is_open(app, owner))
        {
            self.pending = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn focus_for_test(&mut self, owner: &str, id: TerminalId) {
        self.focused = Some((owner.to_owned(), id));
    }
}

/// A console command always runs on the local machine. VM project keys and
/// checkouts that are no longer present must never fall back to a local process.
fn owned_local_checkout<'a>(
    app: &Application,
    project: Option<&'a str>,
) -> Result<&'a str, &'static str> {
    let project = project.ok_or("No local checkout is selected.")?;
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

/// The checkout the Terminal tab belongs to. Home's selected destination wins
/// over the previous conversation's project; the remote screen may have no
/// `active_project`, so its selected checkout is used instead. A runner lane is
/// pinned to its base checkout; the launch still holds the exact checkout root.
pub(crate) fn terminal_owner(l: &Live) -> Option<String> {
    let project = match l.panels.screen {
        Screen::Remote => {
            return l
                .app
                .remote
                .saved
                .selected
                .as_deref()
                .map(caelum_core::remote::native::project_key);
        }
        Screen::Home => l.app.home.draft.project.as_deref(),
        Screen::Conversation => {
            let index = crate::split::composer_target(l)?;
            let session = l.app.sessions.get(index)?;
            (!session.unbound).then_some(session.scope.project.as_str())
        }
        _ if l
            .app
            .selected
            .and_then(|index| l.app.sessions.get(index))
            .is_some_and(|session| session.unbound) =>
        {
            None
        }
        _ => crate::checkouts::navigation_path(l),
    }?;
    Some(match caelum_core::remote::native::checkout_id(project) {
        Some(id) => caelum_core::remote::native::project_key(id),
        None => project.to_owned(),
    })
}

fn current_owner(l: &Live, owner: &str) -> bool {
    terminal_owner(l).as_deref() == Some(owner)
}

pub(crate) fn terminal_panel_visible(l: &Live) -> bool {
    l.panels.route_id().is_none()
        && l.panels.inspector == Screen::Terminal
        && l.panels.overlay().is_none()
        && l.panels.modal().is_none()
}

fn terminal_visible(l: &Live, owner: &str, id: TerminalId) -> bool {
    terminal_panel_visible(l) && current_owner(l, owner) && active_id(l, owner) == Some(id)
}

fn availability(l: &Live, owner: Option<&str>) -> Result<(), String> {
    let owner = owner.ok_or("No checkout is selected.")?;
    if caelum_core::remote::native::checkout_id(owner).is_some() {
        l.native.terminal(owner).map(|_| ())
    } else {
        owned_local_checkout(&l.app, Some(owner))
            .map(|_| ())
            .map_err(str::to_owned)
    }
}

fn spawn_target(l: &Live, owner: &str) -> Result<Spawn, String> {
    if caelum_core::remote::native::checkout_id(owner).is_some() {
        let launch = l.native.terminal(owner)?;
        return Ok(Spawn::detached(
            launch.program(),
            launch.args().iter().cloned(),
        ));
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

fn focus_terminal(l: &mut Live, owner: &str, id: TerminalId, tx: &mut Tx) {
    l.panels.terminal.active.insert(owner.to_owned(), id);
    l.panels.terminal.focused = Some((owner.to_owned(), id));
    l.panels.terminal.pending = None;
    l.panels.terminal.notice = None;
    l.panels.terminal.notice_owner = None;
    tx.focus_when_shown("terminal-screen", false);
}

fn spawn_terminal(l: &mut Live, owner: String, spawn: Spawn, tx: &mut Tx) -> bool {
    let wake = l.waker().unwrap_or_else(|| Arc::new(|| {}));
    match l.panels.terminals.spawn(&owner, spawn, 80, 24, wake) {
        Ok(id) => {
            focus_terminal(l, &owner, id, tx);
            true
        }
        Err(error) => {
            l.panels.terminal.pending = None;
            note(l, Some(&owner), error);
            false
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
    match l.native.status(id) {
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

/// Explicit Terminal activation: show the dock, then focus the active shell for
/// the displayed checkout or create its first one. This is the only path that
/// may create a shell besides the instance `+`; rendering, hiding, reopening and
/// owner switches merely keep or drop existing state.
pub(crate) fn open(s: &mut Workspace, tx: &mut Tx) {
    super::show(s, Screen::Terminal);
    let l = live_mut(s);
    let Some(owner) = terminal_owner(l) else {
        l.panels.terminal.pending = None;
        return;
    };
    // A queued activation from another Home/VM state must not spawn here.
    if !terminal_panel_visible(l) || !current_owner(l, &owner) {
        return;
    }
    if let Some(id) = live_id(l, &owner) {
        focus_terminal(l, &owner, id, tx);
        return;
    }
    match spawn_target(l, &owner) {
        Ok(spawn) => {
            spawn_terminal(l, owner, spawn, tx);
        }
        Err(reason) => {
            if connecting(l, &owner) {
                l.panels.terminal.pending = Some(owner);
                l.panels.terminal.notice = None;
                l.panels.terminal.notice_owner = None;
            } else {
                l.panels.terminal.pending = None;
                note(l, Some(&owner), reason);
            }
        }
    }
}

/// Resolve a pending explicit open after the VM lane reports Connected. The
/// request is dropped if the dock closed, the owner changed, or the lane is
/// disconnected; no render call can start a shell.
pub(crate) fn poll_open(l: &mut Live, inspector_open: bool, tx: &mut Tx) -> bool {
    let Some(owner) = l.panels.terminal.pending.clone() else {
        return false;
    };
    if !inspector_open || !terminal_panel_visible(l) || !current_owner(l, &owner) {
        l.panels.terminal.pending = None;
        return false;
    }
    if let Some(id) = live_id(l, &owner) {
        focus_terminal(l, &owner, id, tx);
        return true;
    }
    match spawn_target(l, &owner) {
        Ok(spawn) => spawn_terminal(l, owner, spawn, tx),
        Err(reason) => {
            if connecting(l, &owner) {
                false
            } else {
                l.panels.terminal.pending = None;
                if current_owner(l, &owner) {
                    note(l, Some(&owner), reason);
                }
                false
            }
        }
    }
}

fn new_terminal(s: &mut Workspace, owner: String, tx: &mut Tx) {
    if !s.inspector.is_open() {
        return;
    }
    let l = live_mut(s);
    // A click that was queued before a Home/VM switch must not open a shell in
    // the checkout that happens to be current now.
    if !terminal_panel_visible(l) || !current_owner(l, &owner) {
        return;
    }
    let spawn = match spawn_target(l, &owner) {
        Ok(spawn) => spawn,
        Err(reason) => {
            note(l, Some(&owner), reason);
            return;
        }
    };
    spawn_terminal(l, owner, spawn, tx);
}

fn close_terminal(s: &mut Workspace, owner: String, id: TerminalId, tx: &mut Tx) {
    if !s.inspector.is_open() {
        return;
    }
    let l = live_mut(s);
    if !terminal_visible(l, &owner, id) {
        return;
    }
    if !l.panels.terminals.remove(id) {
        return;
    }
    l.panels.terminal.scrollback.remove(&id);
    let next = l.panels.terminals.tabs_for(&owner).next().map(|tab| tab.id);
    match next {
        Some(next) => {
            l.panels.terminal.active.insert(owner.clone(), next);
            l.panels.terminal.focused = Some((owner, next));
            tx.focus_when_shown("terminal-screen", false);
        }
        None => {
            l.panels.terminal.active.remove(&owner);
            if l.panels
                .terminal
                .focused
                .as_ref()
                .is_some_and(|(focused, _)| focused == &owner)
            {
                l.panels.terminal.focused = None;
            }
        }
    }
    l.panels.terminal.notice = None;
    l.panels.terminal.notice_owner = None;
}

fn select_terminal(s: &mut Workspace, owner: String, id: TerminalId, tx: &mut Tx) {
    if !s.inspector.is_open() {
        return;
    }
    let l = live_mut(s);
    if !terminal_panel_visible(l)
        || !current_owner(l, &owner)
        || l.panels
            .terminals
            .get(id)
            .is_none_or(|tab| tab.owner != owner)
    {
        return;
    }
    l.panels.terminal.active.insert(owner.clone(), id);
    l.panels.terminal.focused = Some((owner, id));
    l.panels.terminal.notice = None;
    l.panels.terminal.notice_owner = None;
    tx.focus_when_shown("terminal-screen", false);
}

fn scroll_terminal(s: &mut Workspace, owner: &str, id: TerminalId, dy: f32) -> bool {
    if !s.inspector.is_open() {
        return false;
    }
    let l = live_mut(s);
    if !terminal_visible(l, owner, id) {
        return false;
    }
    let Some(tab) = l.panels.terminals.get(id).filter(|tab| tab.owner == owner) else {
        return false;
    };
    let max = tab.session.scrollback_len() as f32;
    let scroll = l.panels.terminal.scrollback.entry(id).or_insert(0.0);
    *scroll = (*scroll + dy / terminal::CELL_H).clamp(0.0, max);
    true
}

fn resize(s: &mut Workspace, owner: &str, id: TerminalId, [_, _, width, height]: [f32; 4]) {
    if !s.inspector.is_open() {
        return;
    }
    let l = live_mut(s);
    if !terminal_visible(l, owner, id) {
        return;
    }
    let Some(tab) = l.panels.terminals.get(id).filter(|tab| tab.owner == owner) else {
        return;
    };
    let cols = (((width - SCREEN_PAD * 2.0) / terminal::CELL_W).floor() as i64)
        .clamp(i64::from(MIN_COLS), i64::from(MAX_COLS)) as u16;
    let rows = (((height - SCREEN_PAD * 2.0) / terminal::CELL_H).floor() as i64)
        .clamp(i64::from(MIN_ROWS), i64::from(MAX_ROWS)) as u16;
    tab.session.resize(cols, rows);
}

fn terminal_key(
    s: &mut Workspace,
    owner: &str,
    id: TerminalId,
    ev: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    if !s.inspector.is_open() {
        return false;
    }
    let l = live_mut(s);
    if !terminal_visible(l, owner, id) {
        return false;
    }
    let Some(tab) = l.panels.terminals.get(id).filter(|tab| tab.owner == owner) else {
        return false;
    };
    let application_cursor = tab.session.parser().screen().application_cursor();
    let Some(bytes) = terminal::encode(ev, tx.key_base(), application_cursor) else {
        return false;
    };
    if !tab.session.is_running() {
        note(l, Some(owner), "This shell has exited.");
        return true;
    }
    l.panels.terminal.scrollback.remove(&id);
    if !tab.session.write(bytes) {
        note(l, Some(owner), "This shell has exited.");
    }
    true
}

/// Paste into the focused terminal, using the shell's bracketed-paste mode.
pub(crate) fn paste(s: &mut Workspace, text: &str) {
    if text.is_empty() || !s.inspector.is_open() {
        return;
    }
    let l = live_mut(s);
    let Some((owner, id)) = l.panels.terminal.focused.clone() else {
        return;
    };
    if !terminal_visible(l, &owner, id) {
        return;
    }
    let Some(tab) = l.panels.terminals.get(id).filter(|tab| tab.owner == owner) else {
        return;
    };
    if !tab.session.is_running() {
        note(l, Some(&owner), "This shell has exited.");
        return;
    }
    l.panels.terminal.scrollback.remove(&id);
    if !tab.session.paste(text) {
        note(l, Some(&owner), "This shell has exited.");
    }
}

pub(super) fn view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let owner = terminal_owner(l);
    let project = owner.as_deref().map_or_else(
        || "workspace".into(),
        |owner| match caelum_core::remote::native::checkout_id(owner) {
            Some(id) => l
                .app
                .remote
                .saved
                .checkouts
                .get(id)
                .map_or_else(|| id.to_owned(), |checkout| checkout.title().to_owned()),
            None => crate::checkouts::checkout_label(&l.app, owner),
        },
    );
    let available = availability(l, owner.as_deref());
    let tabs: Vec<&terminal::Tab> = match owner.as_deref() {
        Some(owner) => l.panels.terminals.tabs_for(owner).collect(),
        None => Vec::new(),
    };
    let active = owner
        .as_deref()
        .and_then(|owner| l.panels.terminals.get(active_id(l, owner)?));
    let mono = TextStyle {
        size: 11.5,
        line_height: terminal::CELL_H,
        ..k.ty.mono
    };

    let close = active.map(|tab| (tab.owner.clone(), tab.id));
    let header = row()
        .w_full()
        .px(10.0)
        .py(5.0)
        .center_y()
        .gap(4.0)
        .child(ui::caption(project, k).truncate().grow(1.0).min_w(0.0))
        .children(
            active
                .filter(|tab| tab.session.has_exited() && available.is_ok())
                .map(|_| ui::caption("Exited", k).color(k.c.text_faint)),
        );

    let mut content = col()
        .key("inspector-terminal")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(ui::divider(k));
    if !tabs.is_empty() {
        let spawn_owner = owner.clone();
        let mut strip = row()
            .w_full()
            .px(8.0)
            .py(4.0)
            .gap(2.0)
            .center_y()
            .flex_wrap()
            .role("tablist")
            .label("Terminal sessions");
        for tab in &tabs {
            let id = tab.id;
            let owner = tab.owner.clone();
            let selected = active.is_some_and(|active| active.id == id);
            strip = strip.child(
                ui::tab(&tab.title, selected, k)
                    .h(26.0)
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        select_terminal(s, owner.clone(), id, tx);
                    })
                    .key(format!("terminal-tab-{}", id.0)),
            );
        }
        strip = strip
            .child(
                quiet_button(&crate::PLUS, "New terminal")
                    .disabled(available.is_err() || tabs.len() >= terminal::MAX_TABS)
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        if let Some(owner) = spawn_owner.clone() {
                            new_terminal(s, owner, tx);
                        }
                    })
                    .build(k)
                    .key("terminal-new")
                    .help("Open another shell in this checkout"),
            )
            .child(rune::el().grow(1.0).min_w(0.0))
            .child(
                quiet_button(&glyphs::CLOSE, "Close terminal")
                    .disabled(close.is_none())
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        if let Some((owner, id)) = close.clone() {
                            close_terminal(s, owner, id, tx);
                        }
                    })
                    .build(k)
                    .key("terminal-close")
                    .help("Close this shell; the dock stays open"),
            );
        content = content.child(strip).child(ui::divider(k));
    }
    let pending = owner
        .as_deref()
        .is_some_and(|owner| l.panels.terminal.pending.as_deref() == Some(owner));
    if let Some(notice) = &l.panels.terminal.notice
        && l.panels.terminal.notice_owner.as_deref() == owner.as_deref()
    {
        content = content.child(
            ui::caption(notice, k)
                .color(k.c.danger.fg)
                .padding(10.0)
                .wrap(),
        );
    } else if pending {
        content = content.child(
            ui::caption("Connecting to the VM…", k)
                .color(k.c.text_muted)
                .padding(10.0)
                .wrap(),
        );
    } else if let Err(reason) = &available {
        content = content.child(
            ui::caption(reason, k)
                .color(k.c.text_faint)
                .padding(10.0)
                .wrap(),
        );
    }

    let focused = l.focus_key.as_deref() == Some("terminal-screen");
    let scroll = active
        .and_then(|tab| l.panels.terminal.scrollback.get(&tab.id))
        .copied()
        .unwrap_or(0.0);
    let screen = if let Some(tab) = active {
        terminal_screen(tab, &mono, focused, scroll, k)
    } else if available.is_ok() {
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .padding(10.0)
            .child(ui::caption("No terminal open.", k).color(k.c.text_faint))
    } else {
        col().w_full().grow(1.0).min_h(0.0)
    };
    content.child(screen)
}

fn terminal_screen(
    tab: &terminal::Tab,
    mono: &TextStyle,
    focused: bool,
    scroll: f32,
    k: &Kit,
) -> El {
    let mut parser = tab.session.parser();
    let max_scroll = parser.screen().scrollback_len();
    let scroll = scroll.round().clamp(0.0, max_scroll as f32) as usize;
    parser.screen_mut().set_scrollback(scroll);
    let screen = parser.screen();
    let (rows, cols) = screen.size();
    let (cursor_row, cursor_col) = screen.cursor_position();
    let view = terminal::ScreenView {
        screen,
        cols: cols.get(),
        cursor_row,
        cursor_col,
        cursor_visible: scroll == 0 && !screen.hide_cursor(),
        focused,
        mono,
        k,
    };
    let mut lines = col().w_full().gap(0.0);
    for row in 0..rows.get() {
        lines = lines.child(view.line(row).key(format!("terminal-line-{row}")));
    }
    drop(parser);
    let owner = tab.owner.clone();
    let id = tab.id;
    let key_owner = owner.clone();
    let layout_owner = owner.clone();
    let focus_owner = owner.clone();
    let press_owner = owner.clone();
    let wheel_owner = owner.clone();
    col()
        .key("terminal-screen")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(SCREEN_PAD)
        .fill(k.c.bg_base)
        .role("log")
        .label("Terminal output")
        .focusable(true)
        .focus_ring(1.0, -1.0, k.c.border_focus)
        .on_wheel(move |s: &mut Workspace, ev, _| scroll_terminal(s, &wheel_owner, id, ev.dy))
        .on_key(move |s: &mut Workspace, ev, tx| terminal_key(s, &key_owner, id, ev, tx))
        .on_layout_tx(move |s: &mut Workspace, rect, _| resize(s, &layout_owner, id, rect))
        .on_focus_change(move |s: &mut Workspace, focused, _| {
            let state = &mut live_mut(s).panels.terminal;
            if focused {
                state.focused = Some((focus_owner.clone(), id));
            } else if state
                .focused
                .as_ref()
                .is_some_and(|(owner, focused)| owner == &focus_owner && *focused == id)
            {
                state.focused = None;
            }
        })
        .on_press_tx(move |s: &mut Workspace, _| {
            live_mut(s).panels.terminal.focused = Some((press_owner.clone(), id));
        })
        .scroll(rune::ScrollSpec { stick_bottom: true })
        .child(lines)
        .scroll_bar(k)
}

/// Offline first-run scene: a parsed prompt and result, with no child process.
pub(crate) fn scene(s: &mut Workspace) {
    {
        let l = s.live.as_mut().expect("live workspace");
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
        l.panels.terminal.active.insert(owner, first);
        l.panels.terminal.notice = None;
        l.panels.terminal.notice_owner = None;
    }
    super::show(s, Screen::Terminal);
}

const FIXTURE: &[u8] = b"\x1b[36m$\x1b[0m git status\r\n\
\x1b[1mOn branch main\x1b[0m\r\n\
Your branch is up to date with \x1b[32m'origin/main'\x1b[0m.\r\n\
\r\n\
Changes not staged for commit:\r\n\
  \x1b[31mmodified:   src/workspace.rs\x1b[0m\r\n\
  \x1b[31mmodified:   apps/desktop/src/panels/terminal.rs\x1b[0m\r\n\
\r\n\
\x1b[36m$\x1b[0m cargo test --workspace\r\n\
   Compiling caelum-desktop v0.1.250\r\n\
    Finished `test` profile [optimized] target(s) in 2.31s\r\n\
     Running unittests src/main.rs\r\n\
\r\n\
running 432 tests\r\n\
test application::session::restores_draft ... \x1b[32mok\x1b[0m\r\n\
test application::workspace::keeps_owner ... \x1b[32mok\x1b[0m\r\n\
test terminal::pty::resizes_screen ... \x1b[32mok\x1b[0m\r\n\
\r\n\
\x1b[32mtest result: ok.\x1b[0m 432 passed; 0 failed\r\n\
\r\n\
\x1b[36m$\x1b[0m ";

#[cfg(test)]
mod tests {
    use super::*;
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
        let l = state.live.as_mut().unwrap();
        l.app.remote.saved.selected = Some("machine".into());
        l.panels.screen = Screen::Remote;
        l.panels.inspector = Screen::Terminal;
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
        let l = state.live.as_mut().unwrap();
        l.app.active_project = Some("/projects/local".into());
        l.app.remote.saved.selected = None;
        l.panels.screen = Screen::Remote;
        assert_eq!(terminal_owner(l), None);
        assert!(availability(l, None).is_err());
    }

    #[test]
    fn a_runner_lane_is_pinned_to_its_base_checkout() {
        let mut state = Workspace::live(None);
        let l = state.live.as_mut().unwrap();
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
        let l = state.live.as_mut().unwrap();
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
        let l = state.live.as_mut().unwrap();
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
            l.panels.inspector = Screen::Terminal;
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
        state.inspector.set_open(true);
        assert!(scroll_terminal(&mut state, "/projects/history", id, 120.0));
        let scrolled = *state
            .live
            .as_ref()
            .unwrap()
            .panels
            .terminal
            .scrollback
            .get(&id)
            .unwrap();
        assert!(scrolled > 0.0);
        assert!(scroll_terminal(
            &mut state,
            "/projects/history",
            id,
            -10_000.0
        ));
        assert_eq!(
            state
                .live
                .as_ref()
                .unwrap()
                .panels
                .terminal
                .scrollback
                .get(&id),
            Some(&0.0)
        );
    }

    #[test]
    fn key_and_paste_from_a_hidden_tab_or_closed_inspector_are_ignored() {
        let mut state = Workspace::live(None);
        let (first, second) = {
            let l = state.live.as_mut().unwrap();
            l.app.active_project = Some("/projects/history".into());
            l.panels.screen = Screen::Files;
            l.panels.inspector = Screen::Terminal;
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
        state.inspector.set_open(true);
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
        state.inspector.set_open(false);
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
            l.panels.inspector = Screen::Terminal;
            l.panels.terminal.pending = Some("boat://checkout/machine".into());
        }
        state.inspector.set_open(true);
        let l = state.live.as_mut().unwrap();
        assert!(!poll_open(l, true, &mut Tx::default()));
        assert_eq!(l.panels.terminal.pending, None);
        assert_eq!(l.panels.terminals.tabs_for("/projects/local").count(), 0);
    }

    #[test]
    fn a_pending_vm_open_waits_only_for_the_signed_in_owners_ready_lane() {
        let mut state = crate::evaluation::design();
        crate::remote::scene(&mut state, "remote-changes");
        state.inspector.set_open(true);
        let owner = "boat://checkout/checkout-example";
        {
            let l = state.live.as_mut().unwrap();
            l.panels.screen = Screen::Remote;
            l.panels.inspector = Screen::Terminal;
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
        assert!(!poll_open(l, true, &mut Tx::default()));
        assert_eq!(
            l.panels.terminal.pending, None,
            "changing the account drops the stale pending request"
        );
        assert_eq!(l.panels.terminals.tabs_for(owner).count(), 0);
    }

    #[test]
    fn a_pending_open_never_spawns_once_the_dock_is_hidden() {
        let mut state = Workspace::live(None);
        {
            let l = state.live.as_mut().unwrap();
            l.app.active_project = Some("/projects/local".into());
            l.panels.screen = Screen::Files;
            l.panels.inspector = Screen::Terminal;
            l.panels.terminal.pending = Some("/projects/local".into());
        }
        state.inspector.set_open(false);
        let l = state.live.as_mut().unwrap();
        assert!(!poll_open(l, false, &mut Tx::default()));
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
}

use std::{path::PathBuf, thread, time::Duration};

use caelum_core::application::{Provider, Scope};
use rune::{Key, Mods};

use super::*;
use crate::{
    panels::Screen,
    split::{ActivePane, SecondaryPane, SplitOrientation},
    terminal::{self, TerminalId},
};

mod clipboard;
mod native;

fn open_inspector(rt: &mut Runtime<Workspace>) {
    key(
        rt,
        Key::Command('i'),
        Mods {
            cmd: true,
            alt: true,
            ..Default::default()
        },
    );
    advance(rt, 0.3);
}

fn ctrl_backtick(rt: &mut Runtime<Workspace>) {
    key(
        rt,
        Key::Text("`".into()),
        Mods {
            ctrl: true,
            ..Default::default()
        },
    );
    advance(rt, 0.3);
}

fn composer_focused(rt: &Runtime<Workspace>) -> bool {
    rt.elements().into_iter().any(|element| {
        !element.exiting
            && element.focused
            && element
                .key
                .as_deref()
                .is_some_and(|key| key == "composer-editor" || key.starts_with("live-draft-"))
    })
}

fn ui_text(rt: &Runtime<Workspace>) -> String {
    rt.elements()
        .into_iter()
        .filter(|element| !element.exiting)
        .filter_map(|element| element.text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn pane_text(rt: &Runtime<Workspace>) -> String {
    let pane = element(rt, "terminal-pane").path;
    rt.elements()
        .into_iter()
        .filter(|element| !element.exiting && element.path.starts_with(&pane))
        .filter_map(|element| element.text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn terminal_text(rt: &Runtime<Workspace>) -> String {
    rt.elements()
        .into_iter()
        .filter(|element| {
            !element.exiting
                && element
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("terminal-line-"))
        })
        .filter_map(|element| element.text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn wait_terminal(rt: &mut Runtime<Workspace>, needle: &str) {
    for _ in 0..600 {
        if terminal_text(rt).contains(needle) {
            return;
        }
        thread::sleep(Duration::from_millis(2));
        advance(rt, 0.05);
    }
    panic!("missing {needle:?} in {:?}", terminal_text(rt));
}

fn wait_exited(rt: &mut Runtime<Workspace>, id: TerminalId) {
    for _ in 0..600 {
        let exited = rt
            .state
            .live
            .as_ref()
            .and_then(|live| live.panels.terminals.get(id))
            .is_some_and(|tab| tab.session.has_exited());
        if exited {
            return;
        }
        thread::sleep(Duration::from_millis(2));
        advance(rt, 0.05);
    }
    panic!("terminal {} did not exit", id.0);
}

fn wait_pane(rt: &mut Runtime<Workspace>) {
    for _ in 0..60 {
        if rt.state.live.as_ref().is_some_and(|live| {
            live.panels.terminal.is_open() && rt.find("terminal-pane").is_some()
        }) {
            return;
        }
        advance(rt, 0.05);
    }
    panic!("terminal pane did not open");
}

fn wait_shell(rt: &mut Runtime<Workspace>, owner: &str) {
    for _ in 0..600 {
        let ready = rt.state.live.as_ref().is_some_and(|live| {
            live.panels.terminals.tabs_for(owner).next().is_some()
                && rt.find("terminal-screen").is_some()
        });
        if ready {
            return;
        }
        thread::sleep(Duration::from_millis(2));
        advance(rt, 0.05);
    }
    panic!("terminal shell did not start for {owner}");
}

fn open_terminal(rt: &mut Runtime<Workspace>, owner: &str) {
    choose_workspace_action(rt, "Open Terminal");
    wait_pane(rt);
    wait_shell(rt, owner);
    advance(rt, 0.3);
}

fn hide_terminal(rt: &mut Runtime<Workspace>) {
    click(rt, "terminal-hide");
    advance(rt, 0.3);
    assert!(!rt.state.live.as_ref().unwrap().panels.terminal.is_open());
    assert!(rt.find("terminal-pane").is_none());
}

fn pty_runtime_size(name: &str, size: (f32, f32)) -> (Runtime<Workspace>, PathBuf) {
    let root = std::env::temp_dir().join(format!("caelum-pty-ui-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut state = Workspace::live(None);
    let live = state.live.as_mut().unwrap();
    live.app.projects.push(caelum_protocol::ProjectInfo {
        name: "pty".into(),
        path: root.to_string_lossy().into_owned(),
    });
    let index = live.app.new_session(Scope {
        project: root.to_string_lossy().into_owned(),
        provider: Provider::Codex,
    });
    live.app.select(index);
    live.poll(&mut rune::Tx::default());
    let app = spec();
    let mut rt = Runtime::new(state, app.view, size, Env::new(true, 1.0));
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    rt.set_font_families(app.families.0, app.families.1);
    advance(&mut rt, 0.4);
    (rt, root)
}

fn pty_runtime(name: &str) -> (Runtime<Workspace>, PathBuf) {
    pty_runtime_size(name, (1280.0, 1000.0))
}

fn pty_two_checkouts(name: &str) -> (Runtime<Workspace>, PathBuf, String, String, usize, usize) {
    let root = std::env::temp_dir().join(format!("caelum-pty-two-{}-{name}", std::process::id()));
    let first = root.join("checkout-a");
    let second = root.join("checkout-b");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let mut state = Workspace::live(None);
    let live = state.live.as_mut().unwrap();
    for project in [&first, &second] {
        live.app.projects.push(caelum_protocol::ProjectInfo {
            name: project.file_name().unwrap().to_string_lossy().into_owned(),
            path: project.to_string_lossy().into_owned(),
        });
    }
    let first_index = live.app.new_session(Scope {
        project: first.to_string_lossy().into_owned(),
        provider: Provider::Codex,
    });
    let second_index = live.app.new_session(Scope {
        project: second.to_string_lossy().into_owned(),
        provider: Provider::Codex,
    });
    live.app.select(first_index);
    live.poll(&mut rune::Tx::default());
    let app = spec();
    let mut rt = Runtime::new(state, app.view, (1280.0, 1000.0), Env::new(true, 1.0));
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    rt.set_font_families(app.families.0, app.families.1);
    advance(&mut rt, 0.4);
    (
        rt,
        root,
        first.to_string_lossy().into_owned(),
        second.to_string_lossy().into_owned(),
        first_index,
        second_index,
    )
}

fn paste_line(rt: &mut Runtime<Workspace>, text: &str) {
    rt.paste(text);
    advance(rt, 0.05);
    key(rt, Key::Enter, Mods::default());
}

/// Print a marker as two quoted pieces so the echoed command never contains the
/// whole marker; only the executed shell output can satisfy the wait.
fn print_marker(rt: &mut Runtime<Workspace>, marker: &str) {
    let split = marker.len() / 2;
    paste_line(
        rt,
        &format!(
            "printf '\\033[2J\\033[H%s%s\\n' '{}' '{}'",
            &marker[..split],
            &marker[split..]
        ),
    );
    wait_terminal(rt, marker);
}

fn terminal_ids(rt: &Runtime<Workspace>, owner: &str) -> Vec<TerminalId> {
    rt.state
        .live
        .as_ref()
        .unwrap()
        .panels
        .terminals
        .tabs_for(owner)
        .map(|tab| tab.id)
        .collect()
}

fn tab_size(rt: &Runtime<Workspace>, id: TerminalId) -> (u16, u16) {
    let size = rt
        .state
        .live
        .as_ref()
        .unwrap()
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

fn assert_screen_fits(rt: &Runtime<Workspace>, id: TerminalId) {
    let (rows, cols) = tab_size(rt, id);
    let screen = element(rt, "terminal-screen").rect;
    let usable_width = screen[2] - 16.0;
    let usable_height = screen[3] - 16.0;
    let fitted = (usable_width / terminal::CELL_W).floor() as i64;
    assert!(
        (fitted - i64::from(cols)).abs() <= 1,
        "columns {cols} do not follow the visible screen {screen:?}"
    );
    let fitted = (usable_height / terminal::CELL_H).floor() as i64;
    assert!(
        (fitted - i64::from(rows)).abs() <= 1,
        "rows {rows} do not follow the visible screen {screen:?}"
    );
}

fn assert_inside(rt: &Runtime<Workspace>, key: &str, pane: [f32; 4]) {
    let control = element(rt, key);
    assert!(
        control.rect[0] >= pane[0] - 1.0
            && control.rect[1] >= pane[1] - 1.0
            && control.rect[0] + control.rect[2] <= pane[0] + pane[2] + 1.0
            && control.rect[1] + control.rect[3] <= pane[1] + pane[3] + 1.0,
        "{key} leaves the terminal pane: {control:?} outside {pane:?}"
    );
}

#[test]
fn terminal_pane_reads_the_prompt_and_coexists_with_files_and_changes() {
    let mut rt = design_runtime("terminal", (1280.0, 1000.0));
    wait_pane(&mut rt);

    let screen = element(&rt, "terminal-screen");
    assert!(screen.focusable);
    assert!(screen.rect[2] > 0.0 && screen.rect[3] > 0.0);
    assert_eq!(screen.label.as_deref(), Some("Terminal output"));
    assert!(
        element(&rt, "terminal-line-0")
            .text
            .as_deref()
            .unwrap()
            .contains("git status")
    );
    assert!(
        element(&rt, "terminal-line-1")
            .text
            .as_deref()
            .unwrap()
            .contains("On branch main")
    );
    assert!(rt.find("open-terminal").is_none());
    assert!(rt.find("nav-terminal").is_none());

    click(&mut rt, "terminal-tab-1");
    advance(&mut rt, 0.2);
    assert!(
        element(&rt, "terminal-line-0")
            .text
            .as_deref()
            .unwrap()
            .contains("cargo test")
    );
    assert!(rt.state.live.as_ref().unwrap().panels.terminal.is_open());
    assert!(crate::panels::terminal_panel_visible(
        rt.state.live.as_ref().unwrap()
    ));

    open_inspector(&mut rt);
    click(&mut rt, "nav-files");
    advance(&mut rt, 0.2);
    assert!(rt.find("terminal-pane").is_some());
    assert!(rt.state.live.as_ref().unwrap().panels.terminal.is_open());
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.inspector,
        Screen::Files
    );
    assert!(
        element(&rt, "terminal-line-0")
            .text
            .as_deref()
            .unwrap()
            .contains("cargo test")
    );

    click(&mut rt, "nav-changes");
    advance(&mut rt, 0.2);
    assert!(rt.find("terminal-pane").is_some());
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.inspector,
        Screen::Changes
    );
    assert!(
        element(&rt, "terminal-line-0")
            .text
            .as_deref()
            .unwrap()
            .contains("cargo test")
    );
    assert!(rt.find("nav-terminal").is_none());
}

#[test]
fn checkout_wide_login_error_stays_out_of_the_terminal_pane() {
    fn login_error(rt: &mut Runtime<Workspace>) {
        rt.update(|s, _| {
            let l = s.live.as_mut().unwrap();
            l.app.active_project = Some("/projects/caelum".into());
            l.app
                .services
                .checkouts
                .entry("/projects/caelum".into())
                .or_default()
                .error = Some("GitHub request failed: run gh auth login.".into());
        });
        rt.frame(1.0 / 60.0);
    }

    let mut rt = design_runtime("terminal", (1280.0, 1000.0));
    wait_pane(&mut rt);
    assert!(rt.find("terminal-screen").is_some());
    login_error(&mut rt);
    assert!(
        !pane_text(&rt).contains("GitHub request failed"),
        "a checkout-wide login failure must not cover a working shell"
    );

    open_inspector(&mut rt);
    click(&mut rt, "nav-files");
    advance(&mut rt, 0.2);
    login_error(&mut rt);
    assert!(
        pane_text(&rt).contains("git status"),
        "the shell survives the file surface"
    );
    assert!(
        !pane_text(&rt).contains("GitHub request failed"),
        "the login banner belongs to the file surface, not the pane: {:?}",
        pane_text(&rt)
    );
    assert!(
        ui_text(&rt).contains("GitHub request failed"),
        "the checkout banner still belongs on the file surfaces: {:?}",
        ui_text(&rt)
    );
}

#[test]
fn terminal_pane_fills_the_bottom_work_area_at_compact_and_wide_sizes() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("terminal", size);
        wait_pane(&mut rt);
        assert!(rt.find("open-terminal").is_none());
        assert!(rt.find("nav-terminal").is_none());

        let pane = element(&rt, "terminal-pane").rect;
        assert!(
            pane[2] >= size.0 - 48.0,
            "{size:?}: pane must span the bottom work area, got {pane:?}"
        );
        assert!(
            pane[2] >= 80.0 * terminal::CELL_W,
            "{size:?}: pane is narrower than 80 columns: {pane:?}"
        );
        assert!(
            pane[1] + pane[3] >= size.1 - 12.0,
            "{size:?}: pane must reach the bottom edge, got {pane:?}"
        );

        let screen = element(&rt, "terminal-screen").rect;
        assert!(
            screen[1] >= pane[1] - 1.0 && screen[1] + screen[3] <= pane[1] + pane[3] + 1.0,
            "{size:?}: terminal surface leaves the pane: {screen:?} in {pane:?}"
        );
        assert!(
            screen[3] >= 6.0 * terminal::CELL_H,
            "{size:?}: terminal surface is not usable: {screen:?}"
        );
        let ids = terminal_ids(&rt, "/projects/caelum");
        let (rows, cols) = tab_size(&rt, ids[0]);
        assert!(cols >= 80, "{size:?}: only {cols} real columns");
        assert_screen_fits(&rt, ids[0]);
        let last = format!("terminal-line-{}", rows - 1);
        let line = element(&rt, &last);
        assert!(
            line.visible[3] > 0.0,
            "{size:?}: last row clipped: {line:?}"
        );

        for key in [
            format!("terminal-tab-{}", ids[0].0),
            format!("terminal-tab-{}", ids[1].0),
            "terminal-new".into(),
            "terminal-close".into(),
            "terminal-hide".into(),
            "terminal-resize".into(),
        ] {
            assert_inside(&rt, &key, pane);
        }

        let before = terminal_ids(&rt, "/projects/caelum");
        hide_terminal(&mut rt);
        assert!(!crate::panels::terminal_panel_visible(
            rt.state.live.as_ref().unwrap()
        ));
        assert_eq!(terminal_ids(&rt, "/projects/caelum"), before);
        assert!(rt.find("terminal-screen").is_none());
        ctrl_backtick(&mut rt);
        wait_pane(&mut rt);
        assert_eq!(terminal_ids(&rt, "/projects/caelum"), before);
        assert!(element(&rt, "terminal-screen").focused);
    }
}

#[test]
fn terminal_resize_drag_and_tab_switch_keep_the_visible_grid() {
    let mut rt = design_runtime("terminal", (1280.0, 1000.0));
    wait_pane(&mut rt);
    let ids = terminal_ids(&rt, "/projects/caelum");
    let (rows_before, _) = tab_size(&rt, ids[0]);
    let height_before = element(&rt, "terminal-pane").rect[3];

    let (x, y) = rt.find("terminal-resize").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x, y - 110.0);
    rt.pointer_up(x, y - 110.0);
    advance(&mut rt, 0.3);

    let height_after = element(&rt, "terminal-pane").rect[3];
    assert!(
        height_after >= height_before + 60.0,
        "drag should raise the pane: {height_before} -> {height_after}"
    );
    let (rows_after, cols_after) = tab_size(&rt, ids[0]);
    assert!(rows_after > rows_before);
    assert_screen_fits(&rt, ids[0]);

    // Switching to a tab that was hidden during the resize fits it immediately.
    click(&mut rt, &format!("terminal-tab-{}", ids[1].0));
    advance(&mut rt, 0.3);
    assert_eq!(tab_size(&rt, ids[1]), (rows_after, cols_after));
    assert_screen_fits(&rt, ids[1]);

    hide_terminal(&mut rt);
    rt.set_viewport((900.0, 700.0), 1.0);
    advance(&mut rt, 0.4);
    ctrl_backtick(&mut rt);
    wait_pane(&mut rt);
    assert_eq!(terminal_ids(&rt, "/projects/caelum"), ids);
    assert!(element(&rt, "terminal-screen").focused);
    let (rows, cols) = tab_size(&rt, ids[1]);
    assert_screen_fits(&rt, ids[1]);
    click(&mut rt, &format!("terminal-tab-{}", ids[0].0));
    advance(&mut rt, 0.3);
    assert_eq!(tab_size(&rt, ids[0]), (rows, cols));
    assert!(
        terminal_text(&rt).contains("git status"),
        "the hidden tab keeps its transcript"
    );
}

#[test]
fn hiding_terminal_after_switching_conversations_focuses_the_displayed_draft() {
    let mut rt = design_runtime("terminal", (800.0, 620.0));
    hide_terminal(&mut rt);
    click(&mut rt, "live-draft-0");
    ctrl_backtick(&mut rt);
    click(&mut rt, "live-session-1");
    hide_terminal(&mut rt);
    assert!(element(&rt, "live-draft-1").focused);
}

#[test]
fn workspace_terminal_command_matches_the_displayed_checkout_owner() {
    let mut rt = live_runtime_size((800.0, 620.0));
    assert!(rt.find("open-terminal").is_none());
    assert!(rt.find("terminal-pane").is_none());

    click(&mut rt, "workspace-trigger");
    advance(&mut rt, 0.2);
    assert!(
        menu_item(&rt, "workspace-menu", "Open Terminal").focusable,
        "a local conversation owns a terminal target"
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);

    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.panels.screen = Screen::Home;
        l.app.home_select_general();
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("open-terminal").is_none());
    click(&mut rt, "workspace-trigger");
    advance(&mut rt, 0.2);
    assert!(
        !menu_item(&rt, "workspace-menu", "Open Terminal").focusable,
        "Home General has no checkout to own a terminal"
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);

    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.home.draft.project = Some("boat://checkout/machine".into());
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "workspace-trigger");
    advance(&mut rt, 0.2);
    assert!(
        menu_item(&rt, "workspace-menu", "Open Terminal").focusable,
        "Home VM targets expose the same Terminal command as the pane"
    );
}

#[test]
fn palette_and_workspace_menu_open_the_same_terminal_pane() {
    let (mut rt, root) = pty_runtime("palette-terminal");
    let owner = root.to_string_lossy().into_owned();
    assert!(rt.find("open-terminal").is_none());

    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "terminal");
    assert_eq!(
        element(&rt, "palette-item-0").label.as_deref(),
        Some("Open Terminal"),
        "searching terminal must lead with the PTY action, not the one-shot runner"
    );
    click(&mut rt, "palette-item-0");
    wait_pane(&mut rt);
    wait_shell(&mut rt, &owner);
    advance(&mut rt, 0.3);
    let ids = terminal_ids(&rt, &owner);
    assert_eq!(ids.len(), 1);
    let id = ids[0];
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.screen,
        Screen::Conversation,
        "opening the pane never replaces the workspace screen"
    );
    assert!(element(&rt, "terminal-screen").focused);

    hide_terminal(&mut rt);
    open_terminal(&mut rt, &owner);
    assert_eq!(
        terminal_ids(&rt, &owner),
        vec![id],
        "the workspace command reuses the displayed checkout's shell"
    );
    assert!(element(&rt, "terminal-screen").focused);

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

fn negative_runtime(secondary: Scope, unbound: bool) -> (Runtime<Workspace>, PathBuf) {
    let root = std::env::temp_dir().join(format!("caelum-pty-ui-{}-negative", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut state = Workspace::live(None);
    let live = state.live.as_mut().unwrap();
    live.app.projects.push(caelum_protocol::ProjectInfo {
        name: "pty".into(),
        path: root.to_string_lossy().into_owned(),
    });
    let primary = live.app.new_session(Scope {
        project: root.to_string_lossy().into_owned(),
        provider: Provider::Codex,
    });
    live.app.select(primary);
    live.app.active_project = Some(root.to_string_lossy().into_owned());
    let secondary = live.app.new_session(secondary);
    if unbound {
        live.app.sessions[secondary].unbound = true;
    }
    live.split.deck = vec![SecondaryPane::Session(secondary)];
    live.split.orientation = SplitOrientation::Vertical;
    live.split.active = ActivePane::Secondary;
    live.poll(&mut rune::Tx::default());
    let app = spec();
    let mut rt = Runtime::new(state, app.view, (1280.0, 1000.0), Env::new(true, 1.0));
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    rt.set_font_families(app.families.0, app.families.1);
    advance(&mut rt, 0.4);
    rt.update(|s, _| {
        s.live.as_mut().unwrap().panels.terminal.show_for_test();
    });
    advance(&mut rt, 0.3);
    (rt, root)
}

#[test]
fn focused_general_and_vm_split_panes_never_borrow_the_primary_checkout() {
    for (scope, unbound, expected) in [
        (
            Scope {
                project: "/tmp/caelum-general".into(),
                provider: Provider::Codex,
            },
            true,
            "No checkout is selected.",
        ),
        (
            Scope {
                project: "boat://checkout/machine".into(),
                provider: Provider::Codex,
            },
            false,
            "Reconnect to the VM",
        ),
    ] {
        let (mut rt, root) = negative_runtime(scope, unbound);
        wait_pane(&mut rt);
        assert!(pane_text(&rt).contains(expected), "{:?}", pane_text(&rt));
        assert!(
            rt.state
                .live
                .as_ref()
                .unwrap()
                .panels
                .terminals
                .tabs_for(&root.to_string_lossy())
                .next()
                .is_none()
        );
        drop(rt);
        std::fs::remove_dir_all(root).unwrap();
    }
}

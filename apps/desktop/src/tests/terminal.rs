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
    let line = element(rt, "terminal-line-0");
    let style = line.text_style.unwrap();
    assert_eq!((style.size, style.line_height), (13.0, 20.0));
    let _fonts = rune::text::with_families(rt.font_families().0, rt.font_families().1);
    let font = rune::TextStyle::new(style.size, 400.0)
        .mono()
        .lh(style.line_height);
    let cell_width = rune::text::measure("0000000000", &[], font, None).0 / 10.0;
    let fitted = (line.rect[2] / cell_width).floor() as i64;
    assert!(
        (fitted - i64::from(cols)).abs() <= 1,
        "columns {cols} do not follow the visible screen {screen:?}"
    );
    let inset = line.rect[1] - screen[1];
    let fitted = ((screen[3] - 2.0 * inset) / line.rect[3]).floor() as i64;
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

fn rect_right(rect: [f32; 4]) -> f32 {
    rect[0] + rect[2]
}

fn rect_bottom(rect: [f32; 4]) -> f32 {
    rect[1] + rect[3]
}

fn drag_terminal_divider(rt: &mut Runtime<Workspace>, dx: f32) {
    let (x, y) = rt.find("terminal-resize").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + dx, y);
    rt.pointer_up(x + dx, y);
    advance(rt, 0.3);
}

/// The terminal is a right-hand column sharing the workspace's full vertical
/// span; both sides start below the shared toolbar.
fn assert_terminal_dock(rt: &Runtime<Workspace>) -> ([f32; 4], [f32; 4]) {
    let main = element(rt, "main-pane").rect;
    let pane = element(rt, "terminal-pane").rect;
    assert!(
        pane[0] >= rect_right(main) - 1.0,
        "terminal must dock right of the workspace column: main={main:?} pane={pane:?}"
    );
    assert!(
        (pane[1] - main[1]).abs() <= 1.0 && (rect_bottom(pane) - rect_bottom(main)).abs() <= 1.0,
        "terminal and workspace must share a vertical span: main={main:?} pane={pane:?}"
    );
    (main, pane)
}

#[test]
fn resizing_the_terminal_leaves_room_for_the_conversation_and_review() {
    let mut rt = design_runtime("review", (1280., 900.));
    click(&mut rt, "review-split-right");
    rt.update(|s, _| crate::live::live_mut(s).panels.terminal.show_for_test());
    advance(&mut rt, 0.4);
    click(&mut rt, "review-composer-toggle");
    fill(&mut rt, "review-summary-input", "Keep this review");
    for width in [1280., 1100., 1600.] {
        rt.set_viewport((width, 900.), 1.);
        advance(&mut rt, 0.4);
        drag_terminal_divider(&mut rt, -400.);
        let (main, terminal) = assert_terminal_dock(&rt);
        assert!(
            main[2] >= 798. && terminal[2] >= 290.,
            "{main:?} {terminal:?}"
        );
        let divider = element(&rt, "split-divider").rect;
        assert!(rect_right(element(&rt, "send").rect) < divider[0]);
        assert!(rect_right(element(&rt, "review-submit").rect) < terminal[0]);
    }
    open_inspector(&mut rt);
    assert!(element(&rt, "inspector-pane").visible[2] >= 280.);
    assert!(element(&rt, "split-workspace").visible[2] >= 798.);
    assert_eq!(
        element(&rt, "review-summary-input").text.as_deref(),
        Some("Keep this review")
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
    assert!(terminal_text(&rt).contains("git status"));
    assert!(terminal_text(&rt).contains("On branch main"));
    assert!(rt.find("open-terminal").is_none());
    assert!(rt.find("nav-terminal").is_none());

    click(&mut rt, "terminal-tab-1");
    advance(&mut rt, 0.2);
    assert!(terminal_text(&rt).contains("cargo test"));
    assert!(rt.state.live.as_ref().unwrap().panels.terminal.is_open());
    assert!(crate::panels::terminal_panel_visible(
        rt.state.live.as_ref().unwrap()
    ));

    open_inspector(&mut rt);
    click(&mut rt, "nav-files");
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.inspector,
        Screen::Files
    );
    let (_, pane) = assert_terminal_dock(&rt);
    let inspector = element(&rt, "inspector-surface").rect;
    assert!(
        inspector[2] >= 280.0 - 16. && (pane[0] - rect_right(inspector)).abs() <= 1.0,
        "wide Files/Changes keep an independent inspector beside the terminal: {inspector:?} pane={pane:?}"
    );

    click(&mut rt, "nav-changes");
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.inspector,
        Screen::Changes
    );

    // At compact width Files/Changes fold into the left column and leave the
    // terminal where it is.
    rt.set_viewport((800.0, 620.0), 1.0);
    advance(&mut rt, 0.5);
    let (main, pane) = assert_terminal_dock(&rt);
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.inspector,
        Screen::Changes
    );
    assert!(element(&rt, "inspector-pane").rect[2] <= 1.0);
    let panel = element(&rt, "inspector-panel");
    assert!(
        panel.path.starts_with(&element(&rt, "main-pane").path)
            && rect_right(panel.rect) <= pane[0] + 1.0,
        "compact Files/Changes use the left workspace column: panel={:?} main={main:?} pane={pane:?}",
        panel.rect
    );
    assert!(terminal_text(&rt).contains("cargo test"));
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
fn terminal_pane_docks_beside_the_workspace_at_compact_and_wide_sizes() {
    let mut compact = None;
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("terminal", size);
        wait_pane(&mut rt);
        let (main, pane) = assert_terminal_dock(&rt);
        assert!(
            main[2] > pane[2],
            "the default split leaves the workspace wider"
        );
        assert_inside(&rt, "message-composer", main);
        assert_inside(&rt, "terminal-surface", pane);
        let surface = element(&rt, "terminal-surface").rect;
        assert_eq!(surface[0] - rect_right(main), 8.);
        assert_eq!(rect_right(surface), size.0 - 8.);
        assert_eq!(surface[1], main[1]);
        assert_eq!(rect_bottom(surface), size.1 - 8.);
        assert_inside(&rt, "terminal-resize", pane);
        let grip = element(&rt, "terminal-resize").rect;
        assert!(
            grip[0] < surface[0]
                && rect_right(grip) > surface[0]
                && rect_right(grip) < element(&rt, "terminal-line-0").rect[0],
            "the resize target must straddle the edge and leave the first cell selectable"
        );

        let ids = terminal_ids(&rt, "/projects/caelum");
        let (rows, cols) = tab_size(&rt, ids[0]);
        assert_screen_fits(&rt, ids[0]);
        if size.0 < 1100.0 {
            assert!(
                cols >= 40 && rows >= 24,
                "{size:?}: compact side terminal needs a usable grid, got {rows}x{cols}"
            );
            compact = Some((rows, cols));
        } else {
            let (compact_rows, compact_cols) = compact.unwrap();
            assert!(
                rows > compact_rows && cols > compact_cols,
                "{size:?}: wide split exposes a taller/larger grid: compact={compact:?} wide=({rows}, {cols})"
            );
        }

        for item in [
            "terminal-screen".to_owned(),
            format!("terminal-tab-{}", ids[0].0),
            format!("terminal-tab-{}", ids[1].0),
            "terminal-new".into(),
            "terminal-close".into(),
            "terminal-hide".into(),
        ] {
            assert_inside(&rt, &item, surface);
        }
    }
}

#[test]
fn background_approval_docks_outside_the_resized_terminal_and_composer() {
    let mut rt = design_runtime("vercel-workspace", (800., 620.));
    drag_terminal_divider(&mut rt, 150.);
    let (main, pane) = assert_terminal_dock(&rt);
    assert_inside(&rt, "message-composer", main);
    let approval = element(&rt, "floating-approval-overlay").rect;
    assert!(approval[1] >= rect_bottom(pane) - 1.);
    assert!(approval[1] >= rect_bottom(main) - 1.);
    assert_eq!(approval[2], 800.);
    for key in [
        "floating-approval-command",
        "floating-approval-deny",
        "floating-approval-approve",
    ] {
        assert_inside(&rt, key, approval);
    }
    rt.set_viewport((1280., 1000.), 1.);
    advance(&mut rt, 0.5);
    let approval = element(&rt, "floating-approval-overlay").rect;
    assert!(rect_right(approval) <= element(&rt, "main-pane").rect[0]);
    assert_eq!(
        element(&rt, "floating-approval-project").text.as_deref(),
        Some("website")
    );
}

#[test]
fn minimum_width_keeps_the_checkout_and_six_tabs_readable_after_shell_exit() {
    let (mut rt, root) = pty_runtime_size("compact-tabs", (800.0, 620.0));
    let owner = root.to_str().unwrap();
    let name = "A checkout with a long project name";
    open_terminal(&mut rt, owner);
    let first = terminal_ids(&rt, owner)[0];
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        let project = l.app.projects.iter_mut().find(|p| p.path == owner).unwrap();
        project.name = name.into();
        for n in 2..=terminal::MAX_TABS {
            l.panels
                .terminals
                .fixture(owner, format!("Terminal {n}"), 40, 24, b"$ ");
        }
    });
    drag_terminal_divider(&mut rt, 200.0);
    assert_eq!(element(&rt, "terminal-pane").rect[2], 300.0);
    let checkout = element(&rt, "terminal-checkout");
    assert_eq!(checkout.text.as_deref(), Some(name));
    assert!(checkout.rect[2] >= 42.0, "checkout collapsed: {checkout:?}");
    let elements = rt.elements();
    for (index, id) in terminal_ids(&rt, owner).iter().enumerate() {
        let tab = element(&rt, &format!("terminal-tab-{}", id.0));
        let number = (index + 1).to_string();
        assert_eq!(tab.label, Some(format!("Terminal {number}")));
        assert!(tab.rect[2] >= 24.0, "tab {number} is too narrow: {tab:?}");
        assert!(
            elements.iter().any(|e| !e.exiting
                && e.path.starts_with(&tab.path)
                && e.text.as_deref() == Some(&number)
                && e.rect[2] >= 5.0),
            "tab {number} needs a visible digit inside its hit target"
        );
    }

    paste_line(&mut rt, "exit");
    wait_exited(&mut rt, first);
    advance(&mut rt, 0.2);
    let tab = element(&rt, &format!("terminal-tab-{}", first.0));
    assert_eq!(tab.description.as_deref(), Some("Shell exited"));
    assert_eq!(element(&rt, "terminal-checkout").rect, checkout.rect);
    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn terminal_horizontal_drag_resizes_columns_and_keeps_rows_and_focus() {
    let mut rt = design_runtime("terminal", (1280.0, 1000.0));
    wait_pane(&mut rt);
    let ids = terminal_ids(&rt, "/projects/caelum");
    let (rows_before, cols_before) = tab_size(&rt, ids[0]);
    let pane_before = element(&rt, "terminal-pane").rect;
    click(&mut rt, "terminal-screen");
    advance(&mut rt, 0.2);
    assert!(element(&rt, "terminal-screen").focused);

    drag_terminal_divider(&mut rt, -120.0);

    let pane = element(&rt, "terminal-pane").rect;
    assert!(
        pane[2] >= pane_before[2] + 60.0,
        "dragging left should widen the pane: {pane_before:?} -> {pane:?}"
    );
    assert!((pane[3] - pane_before[3]).abs() <= 1.0);
    assert!(element(&rt, "terminal-screen").focused);
    let (rows_wide, cols_wide) = tab_size(&rt, ids[0]);
    assert_eq!(rows_wide, rows_before, "horizontal drag must keep rows");
    assert!(
        cols_wide > cols_before,
        "horizontal drag did not add columns"
    );
    assert_screen_fits(&rt, ids[0]);
    assert_terminal_dock(&rt);

    drag_terminal_divider(&mut rt, 90.0);
    assert!(element(&rt, "terminal-pane").rect[2] < pane[2]);
    assert!(element(&rt, "terminal-screen").focused);
    let (rows_narrow, cols_narrow) = tab_size(&rt, ids[0]);
    assert_eq!(rows_narrow, rows_before);
    assert!(
        cols_narrow < cols_wide,
        "dragging right did not remove columns"
    );
    assert_screen_fits(&rt, ids[0]);

    // A tab hidden during the resize is fitted as soon as it becomes visible.
    click(&mut rt, &format!("terminal-tab-{}", ids[1].0));
    advance(&mut rt, 0.3);
    assert_eq!(tab_size(&rt, ids[1]), (rows_narrow, cols_narrow));
    assert_screen_fits(&rt, ids[1]);

    click(&mut rt, "terminal-resize");
    click(&mut rt, "terminal-resize");
    advance(&mut rt, 0.3);
    assert_eq!(tab_size(&rt, ids[1]), (rows_before, cols_before));
    assert!(element(&rt, "terminal-screen").focused);
}

#[test]
fn hiding_terminal_after_switching_conversations_focuses_the_displayed_draft() {
    let mut rt = design_runtime("terminal", (800.0, 620.0));
    assert_eq!(
        element(&rt, "sidebar-toggle").label.as_deref(),
        Some("Show sidebar")
    );
    assert!(rt.find("live-session-1").is_none());
    hide_terminal(&mut rt);
    assert_eq!(
        element(&rt, "sidebar-toggle").label.as_deref(),
        Some("Hide sidebar")
    );

    click(&mut rt, "live-draft-0");
    ctrl_backtick(&mut rt);
    assert!(element(&rt, "terminal-screen").focused);
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.3);
    assert!(rt.find("live-session-1").is_some());
    click(&mut rt, "live-session-1");
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "sidebar-toggle").label.as_deref(),
        Some("Show sidebar")
    );
    assert!(rt.find("live-session-1").is_none());
    assert!(rt.find("terminal-pane").is_some());

    hide_terminal(&mut rt);
    assert!(
        element(&rt, "sidebar-pane").rect[2] >= 200.0,
        "hiding the terminal restores the docked sidebar"
    );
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
fn titlebar_palette_and_workspace_menu_open_the_same_terminal_pane() {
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

    assert_eq!(element(&rt, "terminal-toggle").expanded, Some(true));
    click(&mut rt, "terminal-toggle");
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, "terminal-toggle").expanded, Some(false));
    assert!(rt.find("terminal-pane").is_none());
    click(&mut rt, "terminal-toggle");
    wait_pane(&mut rt);
    assert_eq!(terminal_ids(&rt, &owner), vec![id]);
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

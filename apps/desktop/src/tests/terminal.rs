use std::path::PathBuf;

use caelum_core::application::{Provider, Scope};
use rune::{Key, Mods};

use super::*;
use crate::{
    panels::Screen,
    split::{ActivePane, SecondaryPane, SplitOrientation},
};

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

fn ui_text(rt: &Runtime<Workspace>) -> String {
    rt.elements()
        .into_iter()
        .filter(|element| !element.exiting)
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
    for _ in 0..120 {
        if terminal_text(rt).contains(needle) {
            return;
        }
        advance(rt, 0.05);
    }
    panic!("missing {needle:?} in {:?}", terminal_text(rt));
}

fn wait_exited(rt: &mut Runtime<Workspace>, id: crate::terminal::TerminalId) {
    for _ in 0..200 {
        let exited = rt
            .state
            .live
            .as_ref()
            .and_then(|live| live.panels.terminals.get(id))
            .is_some_and(|tab| tab.session.has_exited());
        if exited {
            return;
        }
        advance(rt, 0.05);
    }
    panic!("terminal {} did not exit", id.0);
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
    let (mut rt, root) = pty_runtime_size(name, (1280.0, 1000.0));
    open_inspector(&mut rt);
    (rt, root)
}

fn paste_line(rt: &mut Runtime<Workspace>, text: &str) {
    rt.paste(text);
    advance(rt, 0.05);
    key(rt, Key::Enter, Mods::default());
}

fn terminal_ids(rt: &Runtime<Workspace>, owner: &str) -> Vec<crate::terminal::TerminalId> {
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

#[test]
fn terminal_preview_reads_the_prompt_and_keeps_each_transcript() {
    let mut rt = design_runtime("terminal", (1280.0, 1000.0));
    let screen = element(&rt, "terminal-screen");
    assert!(screen.focusable);
    assert!(screen.rect[2] > 0.0 && screen.rect[3] > 0.0);
    assert!(screen.label.as_deref() == Some("Terminal output"));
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

    click(&mut rt, "terminal-tab-1");
    advance(&mut rt, 0.2);
    assert!(
        element(&rt, "terminal-line-0")
            .text
            .as_deref()
            .unwrap()
            .contains("cargo test")
    );

    click(&mut rt, "nav-files");
    advance(&mut rt, 0.2);
    click(&mut rt, "nav-terminal");
    advance(&mut rt, 0.2);
    assert!(
        element(&rt, "terminal-line-0")
            .text
            .as_deref()
            .unwrap()
            .contains("cargo test")
    );
    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(live.panels.inspector, crate::panels::Screen::Terminal);
}

#[test]
fn checkout_wide_login_error_stays_out_of_the_terminal_dock() {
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
    assert!(rt.find("terminal-screen").is_some());
    login_error(&mut rt);
    assert!(
        !ui_text(&rt).contains("GitHub request failed"),
        "a checkout-wide login failure must not cover a working shell"
    );

    click(&mut rt, "nav-files");
    login_error(&mut rt);
    assert!(
        ui_text(&rt).contains("GitHub request failed"),
        "the checkout banner still belongs on the file surfaces: {:?}",
        ui_text(&rt)
    );
}

#[test]
fn native_terminal_tabs_type_paste_isolate_and_close_real_shells() {
    let (mut rt, root) = pty_runtime("tabs");
    let owner = root.to_string_lossy().into_owned();
    let checkout_name = root.file_name().unwrap().to_string_lossy().into_owned();
    let first_marker = format!("CAELUM_PTY_FIRST_{}", std::process::id());
    let second_marker = format!("CAELUM_PTY_SECOND_{}", std::process::id());

    click(&mut rt, "nav-terminal");
    advance(&mut rt, 0.4);
    click(&mut rt, "terminal-screen");
    advance(&mut rt, 0.2);

    paste_line(
        &mut rt,
        &format!("printf '\\033[2J\\033[H%s\\n' '{first_marker}'"),
    );
    wait_terminal(&mut rt, &first_marker);
    key(
        &mut rt,
        Key::Text("basename \"$PWD\"".into()),
        Mods::default(),
    );
    advance(&mut rt, 0.05);
    key(&mut rt, Key::Enter, Mods::default());
    wait_terminal(&mut rt, &checkout_name);

    click(&mut rt, "terminal-new");
    advance(&mut rt, 0.3);
    click(&mut rt, "terminal-screen");
    advance(&mut rt, 0.2);
    paste_line(
        &mut rt,
        &format!("printf '\\033[2J\\033[H%s\\n' '{second_marker}'"),
    );
    wait_terminal(&mut rt, &second_marker);
    assert!(!terminal_text(&rt).contains(&first_marker));

    let ids = terminal_ids(&rt, &owner);
    assert_eq!(ids.len(), 2);
    click(&mut rt, &format!("terminal-tab-{}", ids[0].0));
    advance(&mut rt, 0.2);
    wait_terminal(&mut rt, &first_marker);
    assert!(!terminal_text(&rt).contains(&second_marker));

    // A delayed paste pinned to the hidden tab must not reach the visible one.
    rt.state
        .live
        .as_mut()
        .unwrap()
        .panels
        .terminal
        .focus_for_test(&owner, ids[1]);
    rt.paste("STALE_PASTE_MARKER");
    advance(&mut rt, 0.2);
    assert!(!terminal_text(&rt).contains("STALE_PASTE_MARKER"));

    click(&mut rt, &format!("terminal-tab-{}", ids[1].0));
    advance(&mut rt, 0.2);
    wait_terminal(&mut rt, &second_marker);
    assert!(!terminal_text(&rt).contains("STALE_PASTE_MARKER"));
    assert!(!terminal_text(&rt).contains(&first_marker));

    let pid = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .panels
        .terminals
        .get(ids[1])
        .unwrap()
        .session
        .process_id()
        .expect("shell pid");
    click(&mut rt, "terminal-close");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while unsafe { libc::kill(pid as i32, 0) } == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "shell {pid} survived close"
        );
        advance(&mut rt, 0.05);
    }
    let ids = terminal_ids(&rt, &owner);
    assert_eq!(ids.len(), 1);
    wait_terminal(&mut rt, &first_marker);

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn opening_terminal_prefers_a_live_owner_shell_then_uses_a_new_shell_when_all_exited() {
    let (mut rt, root) = pty_runtime("live-reopen");
    let owner = root.to_string_lossy().into_owned();
    let first_marker = format!("CAELUM_LIVE_FIRST_{}", std::process::id());
    let second_marker = format!("CAELUM_LIVE_SECOND_{}", std::process::id());

    click(&mut rt, "nav-terminal");
    advance(&mut rt, 0.4);
    let first = terminal_ids(&rt, &owner)[0];
    click(&mut rt, "terminal-screen");
    paste_line(
        &mut rt,
        &format!("printf '\\033[2J\\033[H%s\\n' '{first_marker}'"),
    );
    wait_terminal(&mut rt, &first_marker);

    click(&mut rt, "terminal-new");
    advance(&mut rt, 0.4);
    let second = terminal_ids(&rt, &owner)[1];
    click(&mut rt, "terminal-screen");
    paste_line(
        &mut rt,
        &format!("printf '\\033[2J\\033[H%s\\n' '{second_marker}'"),
    );
    wait_terminal(&mut rt, &second_marker);

    // The selected shell exits, but it remains as a transcript. An explicit
    // open should enter the other live shell rather than the dead one.
    paste_line(&mut rt, "exit");
    wait_exited(&mut rt, second);
    assert_eq!(terminal_ids(&rt, &owner), vec![first, second]);
    click(&mut rt, "close-inspector");
    advance(&mut rt, 0.3);
    click(&mut rt, "open-terminal");
    advance(&mut rt, 0.3);
    assert_eq!(terminal_ids(&rt, &owner), vec![first, second]);
    assert!(
        terminal_text(&rt).contains(&first_marker),
        "Open Terminal focuses the checkout's remaining live shell"
    );
    assert!(
        !terminal_text(&rt).contains(&second_marker),
        "the exited tab is not selected for input"
    );

    // With every owned shell exited, open a new usable one and keep both dead
    // transcripts at their previous ids.
    click(&mut rt, &format!("terminal-tab-{}", first.0));
    advance(&mut rt, 0.2);
    paste_line(&mut rt, "exit");
    wait_exited(&mut rt, first);
    click(&mut rt, "close-inspector");
    advance(&mut rt, 0.3);
    click(&mut rt, "open-terminal");
    advance(&mut rt, 0.4);
    let ids = terminal_ids(&rt, &owner);
    assert_eq!(ids.len(), 3, "a new shell replaces the selected dead one");
    assert_eq!(&ids[..2], &[first, second]);
    assert!(element(&rt, "terminal-screen").focused);

    click(&mut rt, &format!("terminal-tab-{}", first.0));
    advance(&mut rt, 0.2);
    assert!(
        terminal_text(&rt).contains(&first_marker),
        "the first exited transcript is preserved"
    );
    click(&mut rt, &format!("terminal-tab-{}", second.0));
    advance(&mut rt, 0.2);
    assert!(
        terminal_text(&rt).contains(&second_marker),
        "the second exited transcript is preserved"
    );

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn local_to_home_vm_and_general_never_reuse_the_previous_local_terminal() {
    let (mut rt, root) = pty_runtime("home");
    let owner = root.to_string_lossy().into_owned();
    let marker = format!("CAELUM_PTY_HOME_{}", std::process::id());

    click(&mut rt, "nav-terminal");
    advance(&mut rt, 0.4);
    click(&mut rt, "terminal-screen");
    advance(&mut rt, 0.2);
    paste_line(
        &mut rt,
        &format!("printf '\\033[2J\\033[H%s\\n' '{marker}'"),
    );
    wait_terminal(&mut rt, &marker);
    let tab = terminal_ids(&rt, &owner)[0];

    let focus_owner = owner.clone();
    rt.update(|s, _| {
        let live = s.live.as_mut().unwrap();
        live.panels.screen = Screen::Home;
        live.app.home.draft.project = Some("boat://checkout/machine".into());
        live.panels.terminal.focus_for_test(&focus_owner, tab);
    });
    advance(&mut rt, 0.3);
    assert!(!terminal_text(&rt).contains(&marker));
    assert!(
        ui_text(&rt).contains("Reconnect to the VM"),
        "{:?}",
        ui_text(&rt)
    );
    rt.paste("STALE_HOME_PASTE");
    advance(&mut rt, 0.2);

    rt.update(|s, _| {
        let live = s.live.as_mut().unwrap();
        live.app.home_select_general();
    });
    advance(&mut rt, 0.3);
    assert!(!terminal_text(&rt).contains(&marker));
    assert!(
        ui_text(&rt).contains("No checkout is selected."),
        "{:?}",
        ui_text(&rt)
    );
    rt.paste("STALE_GENERAL_PASTE");
    advance(&mut rt, 0.2);

    rt.update(|s, _| {
        let live = s.live.as_mut().unwrap();
        live.panels.screen = Screen::Conversation;
        live.app.home_select_general();
    });
    advance(&mut rt, 0.3);
    wait_terminal(&mut rt, &marker);
    assert!(!terminal_text(&rt).contains("STALE_HOME_PASTE"));
    assert!(!terminal_text(&rt).contains("STALE_GENERAL_PASTE"));

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn workspace_terminal_command_matches_the_displayed_checkout_owner() {
    let mut rt = live_runtime_size((800.0, 620.0));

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
    assert!(!element(&rt, "open-terminal").focusable);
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
        "Home VM targets expose the same Terminal command as the dock"
    );
}

#[test]
fn titlebar_terminal_opens_reuses_and_leaves_no_duplicate_when_docked() {
    let (mut rt, root) = pty_runtime_size("discover", (800.0, 620.0));
    let owner = root.to_string_lossy().into_owned();

    let control = element(&rt, "open-terminal");
    assert_eq!(control.label.as_deref(), Some("Open Terminal"));
    assert_eq!(control.role, "button");
    assert!(control.focusable);
    assert!(
        control.visible[2] >= control.rect[2] - 1.0 && control.visible[3] >= control.rect[3] - 1.0,
        "compact titlebar terminal is clipped: {control:?}"
    );
    assert!(
        control.rect[0] >= 0.0 && control.rect[0] + control.rect[2] <= 800.0,
        "compact titlebar terminal leaves the window: {control:?}"
    );
    let label = rt
        .elements()
        .into_iter()
        .find(|element| {
            !element.exiting
                && element.path.starts_with(&control.path)
                && element.text.as_deref() == Some("Terminal")
        })
        .expect("the compact terminal control keeps its visible label");
    assert!(
        label.visible[2] > 0.0 && label.visible[3] > 0.0,
        "the compact terminal label is clipped: {label:?}"
    );
    assert!(rt.find("nav-terminal").is_none());

    click(&mut rt, "open-terminal");
    advance(&mut rt, 0.4);
    assert!(rt.state.inspector.is_open());
    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(live.panels.inspector, Screen::Terminal);
    let ids = terminal_ids(&rt, &owner);
    assert_eq!(ids.len(), 1, "first explicit open creates one shell");
    let id = ids[0];
    assert!(
        element(&rt, "terminal-screen").focused,
        "the opened shell takes keyboard focus"
    );
    assert!(
        rt.find("open-terminal").is_none(),
        "the dock's Terminal tab replaces the titlebar control"
    );

    click(&mut rt, "close-inspector");
    advance(&mut rt, 0.4);
    assert!(rt.find("open-terminal").is_some());
    assert!(rt.find("nav-terminal").is_none());
    click(&mut rt, "open-terminal");
    advance(&mut rt, 0.4);
    assert_eq!(
        terminal_ids(&rt, &owner),
        vec![id],
        "reopening focuses the owner's existing shell instead of spawning"
    );
    assert!(element(&rt, "terminal-screen").focused);

    click(&mut rt, "terminal-new");
    advance(&mut rt, 0.4);
    let ids = terminal_ids(&rt, &owner);
    assert_eq!(ids.len(), 2, "+ adds a second instance");
    for key in [
        format!("terminal-tab-{}", ids[0].0),
        format!("terminal-tab-{}", ids[1].0),
        "terminal-new".into(),
        "terminal-close".into(),
    ] {
        let control = element(&rt, &key);
        assert!(
            control.visible[2] >= control.rect[2] - 1.0
                && control.visible[3] >= control.rect[3] - 1.0,
            "compact terminal control is clipped: {control:?}"
        );
    }

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn palette_and_workspace_menu_open_the_same_terminal() {
    let (mut rt, root) = pty_runtime("palette-terminal");
    let owner = root.to_string_lossy().into_owned();
    click(&mut rt, "close-inspector");
    advance(&mut rt, 0.3);

    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "terminal");
    assert_eq!(
        element(&rt, "palette-item-0").label.as_deref(),
        Some("Open Terminal"),
        "searching terminal must lead with the PTY action, not the one-shot runner"
    );
    click(&mut rt, "palette-item-0");
    advance(&mut rt, 0.4);
    let ids = terminal_ids(&rt, &owner);
    assert_eq!(ids.len(), 1);
    let id = ids[0];
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.inspector,
        Screen::Terminal
    );

    click(&mut rt, "close-inspector");
    advance(&mut rt, 0.3);
    choose_workspace_action(&mut rt, "Open Terminal");
    advance(&mut rt, 0.4);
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
    open_inspector(&mut rt);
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
        click(&mut rt, "nav-terminal");
        advance(&mut rt, 0.3);
        let text = rt
            .elements()
            .into_iter()
            .filter_map(|element| element.text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains(expected), "{text:?}");
        advance(&mut rt, 0.2);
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

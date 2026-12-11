use super::*;

#[test]
fn native_terminal_tabs_type_isolate_and_close_real_shells() {
    let (mut rt, root) = pty_runtime("tabs");
    let owner = root.to_string_lossy().into_owned();
    open_terminal(&mut rt, &owner);
    assert!(
        element(&rt, "terminal-screen").focused,
        "the opened shell takes keyboard focus"
    );

    let first_marker = format!("CAELUM_PTY_FIRST_{}", std::process::id());
    let second_marker = format!("CAELUM_PTY_SECOND_{}", std::process::id());
    key(
        &mut rt,
        Key::Text(r#"printf 'TYPED:%s\n' "${PWD##*/}""#.into()),
        Mods::default(),
    );
    key(&mut rt, Key::Enter, Mods::default());
    let checkout = root.file_name().unwrap().to_string_lossy().into_owned();
    wait_terminal(&mut rt, &format!("TYPED:{checkout}"));
    print_marker(&mut rt, &first_marker);

    click(&mut rt, "terminal-new");
    advance(&mut rt, 0.4);
    wait_shell(&mut rt, &owner);
    click(&mut rt, "terminal-screen");
    advance(&mut rt, 0.2);
    print_marker(&mut rt, &second_marker);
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
    assert_eq!(ids.len(), 1, "close removes only the active tab");
    wait_terminal(&mut rt, &first_marker);
    assert!(rt.state.live.as_ref().unwrap().panels.terminal.is_open());

    click(&mut rt, "terminal-close");
    advance(&mut rt, 0.4);
    assert!(!rt.state.live.as_ref().unwrap().panels.terminal.is_open());
    assert!(rt.find("terminal-pane").is_none());
    assert!(rt.find("terminal-screen").is_none());
    assert!(
        composer_focused(&rt),
        "the final tab folds the pane and restores composer focus"
    );

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn native_terminal_ctrl_c_interrupts_foreground_sleep_and_keeps_the_shell() {
    let (mut rt, root) = pty_runtime("interrupt");
    let owner = root.to_string_lossy().into_owned();
    open_terminal(&mut rt, &owner);
    let before = format!("CAELUM_BEFORE_INTERRUPT_{}", std::process::id());
    let after = format!("CAELUM_AFTER_INTERRUPT_{}", std::process::id());
    print_marker(&mut rt, &before);

    // The marker comes from the foreground job, not from its echoed command.
    paste_line(
        &mut rt,
        r#"PS1='ready> '; sh -c 'printf "\033[2J\033[HSLEEP_%s\n" STARTED; exec sleep 30'"#,
    );
    wait_terminal(&mut rt, "SLEEP_STARTED");
    // This is the native Linux event: Ctrl is also the primary modifier.
    key(
        &mut rt,
        Key::Command('c'),
        Mods {
            cmd: true,
            ctrl: true,
            ..Default::default()
        },
    );
    wait_terminal(&mut rt, "ready> ");
    paste_line(&mut rt, r#"printf 'INTERRUPT_%s\n' "$?""#);
    wait_terminal(&mut rt, "INTERRUPT_130");
    print_marker(&mut rt, &after);
    assert_eq!(terminal_ids(&rt, &owner).len(), 1);
    assert!(element(&rt, "terminal-screen").focused);
    click(&mut rt, "terminal-close");
    advance(&mut rt, 0.4);

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn native_terminal_tracks_viewport_geometry_across_hidden_and_new_tabs() {
    let (mut rt, root) = pty_runtime_size("geometry", (1280.0, 1000.0));
    let owner = root.to_string_lossy().into_owned();
    open_terminal(&mut rt, &owner);
    let first = terminal_ids(&rt, &owner)[0];
    assert_terminal_dock(&rt);
    assert_screen_fits(&rt, first);
    let (wide_rows, wide_cols) = tab_size(&rt, first);
    paste_line(&mut rt, "printf 'SIZE:%s\\n' \"$(stty size)\"");
    wait_terminal(&mut rt, &format!("SIZE:{wide_rows} {wide_cols}"));

    let marker = format!("CAELUM_GEOMETRY_{}", std::process::id());
    print_marker(&mut rt, &marker);
    hide_terminal(&mut rt);
    assert!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .panels
            .terminals
            .get(first)
            .is_some_and(|tab| tab.session.is_running()),
        "hiding keeps the shell alive"
    );
    assert!(composer_focused(&rt), "hiding restores composer focus");

    rt.set_viewport((800.0, 620.0), 1.0);
    advance(&mut rt, 0.5);
    ctrl_backtick(&mut rt);
    wait_shell(&mut rt, &owner);
    assert_eq!(terminal_ids(&rt, &owner), vec![first]);
    assert!(element(&rt, "terminal-screen").focused);
    assert!(
        terminal_text(&rt).contains(&marker),
        "the hidden tab keeps its screen"
    );
    let (compact_rows, compact_cols) = tab_size(&rt, first);
    assert_terminal_dock(&rt);
    assert!(
        compact_cols >= 40 && compact_rows >= 24,
        "compact side terminal must stay usable: ({compact_rows}, {compact_cols})"
    );
    assert!(
        compact_rows < wide_rows && compact_cols < wide_cols,
        "compact grid should be smaller: wide=({wide_rows}, {wide_cols}) compact=({compact_rows}, {compact_cols})"
    );
    assert_screen_fits(&rt, first);
    paste_line(&mut rt, "printf 'SIZE:%s\\n' \"$(stty size)\"");
    wait_terminal(&mut rt, &format!("SIZE:{compact_rows} {compact_cols}"));

    click(&mut rt, "terminal-new");
    advance(&mut rt, 0.4);
    wait_shell(&mut rt, &owner);
    let ids = terminal_ids(&rt, &owner);
    assert_eq!(ids.len(), 2);
    assert_eq!(tab_size(&rt, ids[1]), (compact_rows, compact_cols));
    click(&mut rt, "terminal-screen");
    advance(&mut rt, 0.2);
    paste_line(&mut rt, "printf 'SIZE:%s\\n' \"$(stty size)\"");
    wait_terminal(&mut rt, &format!("SIZE:{compact_rows} {compact_cols}"));

    rt.set_viewport((1100.0, 760.0), 1.0);
    advance(&mut rt, 0.5);
    assert!(element(&rt, "terminal-screen").focused);
    let (rows, cols) = tab_size(&rt, ids[1]);
    assert!(
        rows >= compact_rows && cols >= compact_cols,
        "resizing keeps a usable grid: compact=({compact_rows}, {compact_cols}) resized=({rows}, {cols})"
    );
    assert_screen_fits(&rt, ids[1]);
    paste_line(&mut rt, "printf 'SIZE:%s\\n' \"$(stty size)\"");
    wait_terminal(&mut rt, &format!("SIZE:{rows} {cols}"));

    // The hidden first tab is fitted when it becomes active again.
    click(&mut rt, &format!("terminal-tab-{}", ids[0].0));
    advance(&mut rt, 0.3);
    assert_eq!(tab_size(&rt, ids[0]), (rows, cols));
    assert_screen_fits(&rt, ids[0]);
    paste_line(&mut rt, "printf 'SIZE:%s\\n' \"$(stty size)\"");
    wait_terminal(&mut rt, &format!("SIZE:{rows} {cols}"));

    click(&mut rt, "terminal-close");
    advance(&mut rt, 0.4);
    assert_eq!(terminal_ids(&rt, &owner), vec![ids[1]]);
    assert!(
        rt.state.live.as_ref().unwrap().panels.terminal.is_open(),
        "closing the active tab keeps the remaining tab open"
    );
    click(&mut rt, "terminal-close");
    advance(&mut rt, 0.4);
    assert!(!rt.state.live.as_ref().unwrap().panels.terminal.is_open());
    assert!(rt.find("terminal-pane").is_none());
    assert!(composer_focused(&rt));

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn opening_terminal_prefers_a_live_owner_shell_then_uses_a_new_shell_when_all_exited() {
    let (mut rt, root) = pty_runtime("live-reopen");
    let owner = root.to_string_lossy().into_owned();
    let first_marker = format!("CAELUM_LIVE_FIRST_{}", std::process::id());
    let second_marker = format!("CAELUM_LIVE_SECOND_{}", std::process::id());

    open_terminal(&mut rt, &owner);
    let first = terminal_ids(&rt, &owner)[0];
    print_marker(&mut rt, &first_marker);

    click(&mut rt, "terminal-new");
    advance(&mut rt, 0.4);
    let second = terminal_ids(&rt, &owner)[1];
    click(&mut rt, "terminal-screen");
    print_marker(&mut rt, &second_marker);

    // The selected shell exits, but it remains as a transcript. An explicit
    // open should enter the other live shell rather than the dead one.
    paste_line(&mut rt, "exit");
    wait_exited(&mut rt, second);
    assert_eq!(terminal_ids(&rt, &owner), vec![first, second]);
    hide_terminal(&mut rt);
    open_terminal(&mut rt, &owner);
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
    hide_terminal(&mut rt);
    open_terminal(&mut rt, &owner);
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

    open_terminal(&mut rt, &owner);
    print_marker(&mut rt, &marker);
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
    advance(&mut rt, 0.4);
    wait_terminal(&mut rt, &marker);
    assert!(!terminal_text(&rt).contains("STALE_HOME_PASTE"));
    assert!(!terminal_text(&rt).contains("STALE_GENERAL_PASTE"));

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn keyboard_toggle_follows_the_displayed_checkout_and_preserves_drafts() {
    let (mut rt, root, first_owner, second_owner, first_index, second_index) =
        pty_two_checkouts("keyboard");
    fill(&mut rt, "live-draft-0", "Draft for checkout A");
    let first_draft = rt.state.live.as_ref().unwrap().drafts[first_index]
        .text
        .clone();

    ctrl_backtick(&mut rt);
    wait_pane(&mut rt);
    wait_shell(&mut rt, &first_owner);
    assert!(element(&rt, "terminal-screen").focused);
    let first_marker = format!("CAELUM_DISPLAY_A_{}", std::process::id());
    print_marker(&mut rt, &first_marker);
    let first = terminal_ids(&rt, &first_owner)[0];

    // The shortcut is app-reserved while the shell itself is focused.
    ctrl_backtick(&mut rt);
    assert!(!rt.state.live.as_ref().unwrap().panels.terminal.is_open());
    assert!(composer_focused(&rt));
    assert_eq!(terminal_ids(&rt, &first_owner), vec![first]);
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[first_index].text,
        first_draft
    );

    crate::live::select_session(&mut rt.state, second_index);
    advance(&mut rt, 0.4);
    fill(
        &mut rt,
        &format!("live-draft-{second_index}"),
        "Draft for checkout B",
    );
    let second_draft = rt.state.live.as_ref().unwrap().drafts[second_index]
        .text
        .clone();

    ctrl_backtick(&mut rt);
    wait_pane(&mut rt);
    wait_shell(&mut rt, &second_owner);
    let second_marker = format!("CAELUM_DISPLAY_B_{}", std::process::id());
    print_marker(&mut rt, &second_marker);
    assert!(!terminal_text(&rt).contains(&first_marker));
    let second = terminal_ids(&rt, &second_owner)[0];
    assert_ne!(first, second);
    assert_eq!(terminal_ids(&rt, &first_owner), vec![first]);

    ctrl_backtick(&mut rt);
    crate::live::select_session(&mut rt.state, first_index);
    advance(&mut rt, 0.4);
    ctrl_backtick(&mut rt);
    wait_pane(&mut rt);
    wait_shell(&mut rt, &first_owner);
    assert_eq!(terminal_ids(&rt, &first_owner), vec![first]);
    assert!(
        terminal_text(&rt).contains(&first_marker),
        "reopening re-enters the displayed checkout's existing shell"
    );
    assert!(!terminal_text(&rt).contains(&second_marker));
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[first_index].text,
        first_draft
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[second_index].text,
        second_draft
    );

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

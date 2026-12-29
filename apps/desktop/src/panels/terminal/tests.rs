use super::*;
use crate::panels::Screen;
use rune::{Key, KeyEvent};

mod checkout;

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
    l.panels.screen = Screen::Conversation;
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
        let first =
            l.panels
                .terminals
                .fixture("/projects/history", "Terminal 1", 40, 8, b"$ first\r\n");
        let second =
            l.panels
                .terminals
                .fixture("/projects/history", "Terminal 2", 40, 8, b"$ second\r\n");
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
fn callbacks_from_the_previous_checkout_cannot_touch_the_next_one() {
    let mut state = Workspace::live(None);
    let id = {
        let l = state.live.as_mut().unwrap();
        l.app.active_project = Some("/projects/previous".into());
        l.panels.screen = Screen::Conversation;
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

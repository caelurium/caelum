use super::*;

#[test]
fn terminal_clipboard_chords_copy_output_and_paste_into_the_requesting_tab() {
    let (mut rt, root) = pty_runtime("clipboard");
    let owner = root.to_string_lossy().into_owned();
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    open_terminal(&mut rt, &owner);

    // Rune's Linux event has both the primary (cmd) and physical Ctrl bits set.
    let ctrl_shift = Mods {
        cmd: true,
        ctrl: true,
        shift: true,
        ..Default::default()
    };
    board.set_text("printf '\\033[2J\\033[H%s%s\\n' copied- output");
    key(&mut rt, Key::Command('v'), ctrl_shift);
    advance(&mut rt, 0.1);
    key(&mut rt, Key::Enter, Mods::default());
    wait_terminal(&mut rt, "copied-output");

    let [x, y, _, height] = element(&rt, "terminal-line-0").visible;
    let y = y + height / 2.0;
    rt.pointer_down(x + 1.0, y);
    rt.pointer_move(x + 55.0, y);
    rt.pointer_up(x + 55.0, y);
    let selection = rt.selected_text().expect("selected terminal output");
    assert!(!selection.is_empty() && "copied-output".contains(&selection));
    key(&mut rt, Key::Command('c'), ctrl_shift);
    assert_eq!(board.text().unwrap().as_str(), selection);

    // Switch tabs in the same event batch as a paste. The OS's reply is
    // delivered on a later frame and must not type into the new prompt.
    board.set_text("PASTE_FOR_FIRST_TAB");
    rt.key(KeyEvent {
        key: Key::Command('v'),
        mods: ctrl_shift,
    });
    click(&mut rt, "terminal-new");
    let ids = terminal_ids(&rt, &owner);
    assert_eq!(ids.len(), 2);
    print_marker(&mut rt, "SECOND_TAB_READY");
    click(&mut rt, &format!("terminal-tab-{}", ids[0].0));
    assert!(!terminal_text(&rt).contains("PASTE_FOR_FIRST_TAB"));

    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

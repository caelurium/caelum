//! Key and paste encoding for a VT100 screen.
use rune::{Key, KeyEvent, Mods};

/// Bytes for a key event, or `None` when the desktop should keep the chord
/// (application shortcuts such as Cmd-K). `base` is Rune's layout base character
/// for Option/Alt text; `application_cursor` comes from the screen's DECCKM mode.
pub(crate) fn encode(
    ev: &KeyEvent,
    base: Option<char>,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    let mods = ev.mods;
    // macOS Command belongs to the app, not the shell. Off macOS Ctrl is also
    // the primary modifier, so only a primary chord without Ctrl is a shortcut.
    if mods.cmd && !mods.ctrl {
        return None;
    }
    match &ev.key {
        Key::Command(key) => command_bytes(*key, base, mods),
        Key::Text(text) => text_bytes(text, base, mods),
        Key::Enter => Some(prefix_esc(b"\r".to_vec(), mods.alt)),
        Key::Tab if mods.shift => Some(b"\x1b[Z".to_vec()),
        Key::Tab if mods.alt || mods.ctrl || mods.cmd => None,
        Key::Tab => Some(vec![b'\t']),
        Key::Backspace => Some(prefix_esc(
            vec![if mods.ctrl { 0x08 } else { 0x7f }],
            mods.alt,
        )),
        Key::Escape => Some(vec![0x1b]),
        key => named(key, mods, application_cursor),
    }
}

/// Off macOS, Ctrl chords arrive as [`Key::Command`] with `mods.ctrl` (Rune's
/// platform primary modifier). Cmd/Super chords on macOS have `mods.ctrl` clear,
/// and desktop chords such as Ctrl+Shift+C/V are left for the app to handle.
fn command_bytes(key: char, base: Option<char>, mods: Mods) -> Option<Vec<u8>> {
    if !mods.ctrl || mods.logo {
        return None;
    }
    // Ctrl+Shift+C/V is the desktop's terminal copy/paste on Linux. Returning
    // None lets the chord reach the app instead of the shell.
    if mods.shift && !mods.alt && matches!(key.to_ascii_lowercase(), 'c' | 'v') {
        return None;
    }
    // Ctrl+Alt can be AltGr on Linux. Rune reports the laid-out character as
    // the command when it is a symbol rather than the key's base letter
    // (German AltGr+Q is Command('@') with base 'q'); that is text, not a
    // control chord. A plain Ctrl+Alt+letter still sends ESC + the control.
    if mods.alt
        && !key.is_ascii_alphabetic()
        && (!key.is_ascii() || base.is_some_and(|base| !base.eq_ignore_ascii_case(&key)))
    {
        return Some(key.to_string().into_bytes());
    }
    control(key).map(|byte| prefix_esc(vec![byte], mods.alt))
}

fn text_bytes(text: &str, base: Option<char>, mods: Mods) -> Option<Vec<u8>> {
    // AltGr on Linux reports Ctrl+Alt with the composed character; it is text,
    // not a control chord. Shift is part of some AltGr levels too.
    if cfg!(target_os = "linux") && mods.ctrl && mods.alt {
        return Some(text.as_bytes().to_vec());
    }
    if mods.ctrl {
        let first = base.or_else(|| text.chars().next())?;
        let byte = control(first)?;
        return Some(prefix_esc(vec![byte], mods.alt));
    }
    let bytes = base
        .filter(|_| mods.alt)
        .map(|base| base.to_string().into_bytes())
        .unwrap_or_else(|| text.as_bytes().to_vec());
    Some(prefix_esc(bytes, mods.alt))
}

fn control(c: char) -> Option<u8> {
    let c = c.to_ascii_lowercase();
    Some(match c {
        'a'..='z' => c as u8 - b'a' + 1,
        '2' | '@' | ' ' | '`' => 0,
        '3' | '[' => 0x1b,
        '4' | '\\' => 0x1c,
        '5' | ']' => 0x1d,
        '6' | '^' => 0x1e,
        '7' | '_' | '/' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    })
}

fn prefix_esc(mut bytes: Vec<u8>, alt: bool) -> Vec<u8> {
    if alt {
        bytes.insert(0, 0x1b);
    }
    bytes
}

fn named(key: &Key, mods: Mods, application_cursor: bool) -> Option<Vec<u8>> {
    let cursor = |letter: u8| {
        if modified(mods) {
            csi(letter, mods)
        } else if application_cursor {
            vec![0x1b, b'O', letter]
        } else {
            vec![0x1b, b'[', letter]
        }
    };
    Some(match key {
        Key::Up => cursor(b'A'),
        Key::Down => cursor(b'B'),
        Key::Right => cursor(b'C'),
        Key::Left => cursor(b'D'),
        Key::Home if modified(mods) => csi(b'H', mods),
        Key::End if modified(mods) => csi(b'F', mods),
        Key::Home if application_cursor => vec![0x1b, b'O', b'H'],
        Key::End if application_cursor => vec![0x1b, b'O', b'F'],
        Key::Home => vec![0x1b, b'[', b'H'],
        Key::End => vec![0x1b, b'[', b'F'],
        Key::Insert => tilde(2, mods),
        Key::Delete => tilde(3, mods),
        Key::PageUp => tilde(5, mods),
        Key::PageDown => tilde(6, mods),
        Key::Function(1) => ss3(b'P', mods),
        Key::Function(2) => ss3(b'Q', mods),
        Key::Function(3) => ss3(b'R', mods),
        Key::Function(4) => ss3(b'S', mods),
        Key::Function(5) => tilde(15, mods),
        Key::Function(6) => tilde(17, mods),
        Key::Function(7) => tilde(18, mods),
        Key::Function(8) => tilde(19, mods),
        Key::Function(9) => tilde(20, mods),
        Key::Function(10) => tilde(21, mods),
        Key::Function(11) => tilde(23, mods),
        Key::Function(12) => tilde(24, mods),
        _ => return None,
    })
}

fn modified(mods: Mods) -> bool {
    mods.shift || mods.alt || mods.ctrl
}

fn modifier(mods: Mods) -> u8 {
    1 + u8::from(mods.shift) + u8::from(mods.alt) * 2 + u8::from(mods.ctrl) * 4
}

fn csi(letter: u8, mods: Mods) -> Vec<u8> {
    if modified(mods) {
        format!("\x1b[1;{}{}", modifier(mods), letter as char).into_bytes()
    } else {
        vec![0x1b, b'[', letter]
    }
}

fn tilde(number: u8, mods: Mods) -> Vec<u8> {
    if modified(mods) {
        format!("\x1b[{number};{}~", modifier(mods)).into_bytes()
    } else {
        format!("\x1b[{number}~").into_bytes()
    }
}

fn ss3(letter: u8, mods: Mods) -> Vec<u8> {
    if modified(mods) {
        format!("\x1b[1;{}{}", modifier(mods), letter as char).into_bytes()
    } else {
        vec![0x1b, b'O', letter]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(key: Key, mods: Mods) -> KeyEvent {
        KeyEvent { key, mods }
    }

    #[test]
    fn plain_text_and_enter_reach_the_shell() {
        assert_eq!(
            encode(&event(Key::Text("l".into()), Mods::default()), None, false),
            Some(b"l".to_vec())
        );
        assert_eq!(
            encode(&event(Key::Enter, Mods::default()), None, false),
            Some(b"\r".to_vec())
        );
    }

    #[test]
    fn control_letters_become_signal_bytes() {
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Default::default()
        };
        assert_eq!(
            encode(&event(Key::Text("c".into()), ctrl), Some('c'), false),
            Some(vec![0x03])
        );
    }

    #[test]
    fn linux_control_commands_reach_the_shell_as_raw_bytes() {
        // Pinned Rune on Linux reports Ctrl+C as Command('c') with cmd and ctrl
        // set, not as Text("\u{3}"). Ctrl+D and Ctrl+Z take the same path.
        let ctrl = Mods {
            ctrl: true,
            cmd: true,
            ..Default::default()
        };
        for (key, byte) in [('c', 0x03), ('d', 0x04), ('z', 0x1a)] {
            assert_eq!(
                encode(&event(Key::Command(key), ctrl), Some(key), false),
                Some(vec![byte]),
                "Ctrl+{key}"
            );
        }
        // A non-US layout still sends the US key's control byte.
        assert_eq!(
            encode(&event(Key::Command('v'), ctrl), Some('м'), false),
            Some(vec![0x16])
        );
    }

    #[test]
    fn linux_ctrl_shift_copy_paste_stays_with_the_desktop() {
        let copy = Mods {
            ctrl: true,
            cmd: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(encode(&event(Key::Command('c'), copy), None, false), None);
        assert_eq!(encode(&event(Key::Command('v'), copy), None, false), None);
        // Only the copy/paste pair is reserved; other Ctrl+Shift chords are
        // still control bytes for the shell.
        assert_eq!(
            encode(&event(Key::Command('d'), copy), None, false),
            Some(vec![0x04])
        );
    }

    #[test]
    fn linux_altgr_composed_text_is_not_a_control_chord() {
        let altgr = Mods {
            ctrl: true,
            cmd: true,
            alt: true,
            ..Default::default()
        };
        // German AltGr+Q arrives as Command('@') with base 'q'.
        assert_eq!(
            encode(&event(Key::Command('@'), altgr), Some('q'), false),
            Some(b"@".to_vec())
        );
        // A symbol with no ASCII base (Euro on AltGr+E) is composed too.
        assert_eq!(
            encode(&event(Key::Command('€'), altgr), Some('e'), false),
            Some("€".as_bytes().to_vec())
        );
        // Plain Ctrl+Alt+Q stays an ESC-prefixed control chord.
        assert_eq!(
            encode(&event(Key::Command('q'), altgr), Some('q'), false),
            Some(b"\x1b\x11".to_vec())
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_ctrl_alt_composed_text_is_text_even_with_shift() {
        let altgr = Mods {
            ctrl: true,
            cmd: true,
            alt: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            encode(&event(Key::Text("€".into()), altgr), Some('e'), false),
            Some("€".as_bytes().to_vec())
        );
    }

    #[test]
    fn option_prefixes_escape_with_the_layout_base() {
        let alt = Mods {
            alt: true,
            ..Default::default()
        };
        assert_eq!(
            encode(&event(Key::Text("∫".into()), alt), Some('b'), false),
            Some(b"\x1bb".to_vec())
        );
    }

    #[test]
    fn arrows_follow_application_cursor_mode() {
        assert_eq!(
            encode(&event(Key::Up, Mods::default()), None, true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            encode(&event(Key::Up, Mods::default()), None, false),
            Some(b"\x1b[A".to_vec())
        );
    }

    #[test]
    fn modified_arrows_use_xterm_parameters() {
        let shift = Mods {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            encode(&event(Key::Left, shift), None, false),
            Some(b"\x1b[1;2D".to_vec())
        );
    }

    #[test]
    fn command_chords_stay_with_the_desktop() {
        let cmd = Mods {
            cmd: true,
            logo: true,
            ..Default::default()
        };
        assert_eq!(encode(&event(Key::Command('k'), cmd), None, false), None);
        assert_eq!(
            encode(&event(Key::Text("k".into()), cmd), None, false),
            None
        );
    }

    #[test]
    fn shift_tab_is_back_tab_and_plain_tab_is_completion() {
        assert_eq!(
            encode(&event(Key::Tab, Mods::default()), None, false),
            Some(b"\t".to_vec())
        );
        let shift = Mods {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            encode(&event(Key::Tab, shift), None, false),
            Some(b"\x1b[Z".to_vec())
        );
    }
}

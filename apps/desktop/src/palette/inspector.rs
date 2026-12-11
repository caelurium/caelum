//! Palette commands for the workspace's Terminal and Files/Changes inspector.
use super::{Action, Entry, Section};

pub(super) fn append_terminal(entries: &mut Vec<Entry>) {
    entries.push(Entry::cmd(
        "Open Terminal",
        "Open or focus a shell in the current checkout",
        Some(crate::keys::TERMINAL_SHORTCUT_LABEL),
        "console shell pty ssh bash zsh",
        Action::Terminal,
    ));
}

pub(super) fn append_toggle(entries: &mut Vec<Entry>, open: bool) {
    entries.push(Entry::new(
        Section::Commands,
        if open {
            "Hide inspector"
        } else {
            "Show inspector"
        },
        "Toggle the files and changes inspector",
        Some("⌥⌘I"),
        None,
        "toggle inspector panel",
        Action::ToggleInspector,
    ));
}

//! Palette commands for the inspector dock and its Terminal tab.
use super::{Action, Entry, Section};

pub(super) fn append_terminal(entries: &mut Vec<Entry>) {
    entries.push(Entry::cmd(
        "Open Terminal",
        "Open or focus a shell in the current checkout",
        None,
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
        "Toggle the right files, changes, and terminal inspector",
        Some("⌥⌘I"),
        None,
        "toggle inspector panel terminal",
        Action::ToggleInspector,
    ));
}

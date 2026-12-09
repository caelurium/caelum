use std::process::Command;

use rune::{El, Key, ScrollSpec, TextEdit, TextStyle, col, row, text, text_input};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    ui,
};

const MAX_ENTRIES: usize = 32;
const MAX_OUTPUT_BYTES: usize = 16_000;

#[derive(Clone)]
pub(crate) struct Entry {
    pub command: String,
    pub output: String,
    pub exit_code: Option<i32>,
}

#[derive(Default)]
pub(crate) struct SessionHistory {
    entries: Vec<usize>,
    cursor: usize,
}

impl SessionHistory {
    pub(crate) fn record(&mut self, index: usize) {
        if self.entries.get(self.cursor) == Some(&index) {
            return;
        }
        if !self.entries.is_empty() && self.cursor + 1 < self.entries.len() {
            self.entries.truncate(self.cursor + 1);
        }
        self.entries.push(index);
        if self.entries.len() > 32 {
            self.entries.remove(0);
        }
        self.cursor = self.entries.len().saturating_sub(1);
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    pub(crate) fn step_back(&mut self) -> Option<usize> {
        if !self.can_go_back() {
            return None;
        }
        self.cursor -= 1;
        self.entries.get(self.cursor).copied()
    }

    pub(crate) fn step_forward(&mut self) -> Option<usize> {
        if !self.can_go_forward() {
            return None;
        }
        self.cursor += 1;
        self.entries.get(self.cursor).copied()
    }
}

pub(crate) struct State {
    pub input: TextEdit,
    pub entries: Vec<Entry>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            input: TextEdit::new(""),
            entries: Vec::new(),
        }
    }
}

fn run_current(s: &mut Workspace) {
    let l = live_mut(s);
    let command = l.panels.terminal.input.text.trim().to_owned();
    if command.is_empty() {
        return;
    }
    l.panels.terminal.input.clear();
    let cwd = l
        .app
        .active_project
        .as_deref()
        .map(|p| l.app.checkout_directory(p).into_owned())
        .unwrap_or_else(|| ".".to_owned());
    let (output, exit_code) = match Command::new("sh")
        .arg("-c")
        .arg(&command)
        .current_dir(&cwd)
        .output()
    {
        Ok(out) => {
            let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
            let err = String::from_utf8_lossy(&out.stderr);
            if !err.is_empty() {
                if !combined.is_empty() && !combined.ends_with('\n') {
                    combined.push('\n');
                }
                combined.push_str(&err);
            }
            if combined.len() > MAX_OUTPUT_BYTES {
                combined.truncate(MAX_OUTPUT_BYTES);
                combined.push_str("\n… (truncated)");
            }
            (combined.trim_end().to_owned(), out.status.code())
        }
        Err(err) => (format!("Failed to run command: {err}"), Some(1)),
    };
    let entries = &mut l.panels.terminal.entries;
    entries.push(Entry {
        command,
        output,
        exit_code,
    });
    if entries.len() > MAX_ENTRIES {
        let drop = entries.len() - MAX_ENTRIES;
        entries.drain(..drop);
    }
}

pub(super) fn view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let project = l
        .app
        .active_project
        .as_deref()
        .map(|p| crate::checkouts::project_name(&l.app, l.app.group_path(p)))
        .unwrap_or("workspace");
    let mono = TextStyle {
        size: 11.5,
        line_height: 17.0,
        ..k.ty.mono
    };

    let mut log = col().w_full().gap(10.0).padding(12.0);
    if l.panels.terminal.entries.is_empty() {
        log = log.child(
            ui::caption(format!("Run commands in {project}."), k)
                .color(k.c.text_faint)
                .wrap(),
        );
    } else {
        for (idx, entry) in l.panels.terminal.entries.iter().enumerate() {
            let ok = entry.exit_code.unwrap_or(0) == 0;
            let mut block = col().w_full().gap(4.0).key(format!("terminal-entry-{idx}"));
            block = block.child(
                row()
                    .w_full()
                    .center_y()
                    .justify_between()
                    .gap(6.0)
                    .child(
                        text(format!("$ {}", entry.command))
                            .font(mono)
                            .color(k.c.text_base)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .children((!ok).then(|| {
                        text(format!("exit {}", entry.exit_code.unwrap_or(1)))
                            .font(k.ty.small)
                            .color(k.c.danger.fg)
                    })),
            );
            if !entry.output.is_empty() {
                block = block.child(
                    text(&entry.output)
                        .font(mono)
                        .color(if ok { k.c.text_muted } else { k.c.danger.fg })
                        .wrap_anywhere()
                        .w_full()
                        .selectable(true),
                );
            }
            log = log.child(block);
        }
    }

    let header = row()
        .w_full()
        .px(12.0)
        .py(6.0)
        .center_y()
        .justify_between()
        .gap(8.0)
        .child(ui::caption(project, k).truncate())
        .children((!l.panels.terminal.entries.is_empty()).then(|| {
            ui::Button::new("Clear")
                .variant(ButtonVariant::GhostMuted)
                .on_press(|s: &mut Workspace| live_mut(s).panels.terminal.entries.clear())
                .build(k)
                .h(22.0)
                .px(8.0)
                .key("terminal-clear")
        }));

    let prompt = row()
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .center_y()
        .fill(k.c.bg_base)
        .child(text("$").font(mono).color(k.c.text_faint))
        .child(
            text_input(&l.panels.terminal.input, mono)
                .single_line()
                .label("Terminal command")
                .placeholder("Run command…", k.c.text_faint)
                .color(k.c.text_base)
                .selection_color(k.selection())
                .grow(1.0)
                .min_w(0.0)
                .h(24.0)
                .edit_menu("terminal-input", |s| {
                    Some(&mut live_mut(s).panels.terminal.input)
                })
                .on_input_key(|s: &mut Workspace, ev, _| {
                    if ev.key == Key::Enter {
                        run_current(s);
                        true
                    } else {
                        false
                    }
                }),
        );

    col()
        .key("inspector-terminal")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(ui::divider(k))
        .child(
            col()
                .key("terminal-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .child(log)
                .scroll_bar(k),
        )
        .child(ui::divider(k))
        .child(prompt)
}

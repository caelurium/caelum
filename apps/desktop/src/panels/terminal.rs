use std::{path::Path, process::Command};

use caelum_core::application::Workspace as Application;
use rune::{El, Key, ScrollSpec, TextEdit, TextStyle, col, row, text, text_input};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

use crate::{
    Workspace,
    context::EditMenu,
    live::{Live, live, live_mut},
    panels::Screen,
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

/// A console command always runs on the local machine. VM project keys and
/// checkouts that are no longer present must never fall back to a local process.
fn owned_local_checkout<'a>(
    app: &Application,
    project: Option<&'a str>,
) -> Result<&'a str, &'static str> {
    let project = project.ok_or("No local checkout is selected.")?;
    if caelum_core::remote::native::checkout_id(project).is_some() {
        return Err("This checkout runs on a VM. Local commands are unavailable.");
    }
    if !app.project_is_open(project) || !app.checkout_available(project) {
        return Err("This checkout is no longer available locally.");
    }
    Ok(project)
}

pub(crate) fn local_cwd(app: &Application, project: Option<&str>) -> Result<String, &'static str> {
    let project = owned_local_checkout(app, project)?;
    if !Path::new(project).is_dir() {
        return Err("This checkout is no longer available locally.");
    }
    Ok(project.to_owned())
}

fn console_project(l: &Live) -> Option<&str> {
    if l.panels.screen == Screen::Remote {
        return None;
    }
    crate::checkouts::navigation_path(l)
}

fn run_current(s: &mut Workspace, owner: &str) {
    let l = live_mut(s);
    let command = l.panels.terminal.input.text.trim().to_owned();
    if command.is_empty() || console_project(l) != Some(owner) {
        return;
    }
    let Ok(cwd) = local_cwd(&l.app, Some(owner)) else {
        return;
    };
    l.panels.terminal.input.clear();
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
    let path = console_project(l);
    let project = path
        .map(|p| crate::checkouts::project_name(&l.app, l.app.group_path(p)))
        .unwrap_or("workspace");
    let local = owned_local_checkout(&l.app, path);
    let mono = TextStyle {
        size: 11.5,
        line_height: 17.0,
        ..k.ty.mono
    };

    let mut log = col().w_full().gap(10.0).padding(12.0);
    if l.panels.terminal.entries.is_empty() {
        if local.is_ok() {
            log = log.child(
                ui::caption(format!("Run commands in {project}."), k)
                    .color(k.c.text_faint)
                    .wrap(),
            );
        }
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

    let prompt = if let Ok(owner) = local {
        let owner = owner.to_owned();
        row()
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
                    .on_input_key(move |s: &mut Workspace, ev, _| {
                        if ev.key == Key::Enter {
                            run_current(s, &owner);
                            true
                        } else {
                            false
                        }
                    }),
            )
    } else {
        row()
            .w_full()
            .px(10.0)
            .py(8.0)
            .gap(6.0)
            .center_y()
            .fill(k.c.bg_base)
            .child(text("$").font(mono).color(k.c.text_faint))
            .child(
                ui::caption("Local terminal unavailable", k)
                    .color(k.c.text_faint)
                    .grow(1.0),
            )
    };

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_console_cannot_run_in_the_previous_conversations_checkout() {
        let mut state = crate::evaluation::design();
        let previous = checkout("previous");
        let previous = previous.to_str().unwrap();
        let l = live_mut(&mut state);
        l.app.projects.push(caelum_protocol::ProjectInfo {
            name: "Previous checkout".into(),
            path: previous.into(),
        });
        l.app.active_project = Some(previous.into());
        l.panels.terminal.input.replace_text("pwd");
        l.panels.screen = Screen::Home;
        for owner in [Some("boat://checkout/example"), None] {
            live_mut(&mut state).app.home.draft.project = owner.map(str::to_owned);
            run_current(&mut state, previous);
            assert!(live(&state).panels.terminal.entries.is_empty());
        }
        live_mut(&mut state).panels.screen = Screen::Remote;
        run_current(&mut state, previous);
        assert_eq!(live(&state).panels.terminal.input.text, "pwd");
        assert!(live(&state).panels.terminal.entries.is_empty());
        std::fs::remove_dir(previous).unwrap();
    }

    fn checkout(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "caelum-terminal-guard-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn app(project: &Path) -> Application {
        let mut app = Application::default();
        app.projects.push(caelum_protocol::ProjectInfo {
            name: "fixture".into(),
            path: project.to_string_lossy().into_owned(),
        });
        app
    }

    #[test]
    fn local_commands_never_run_at_a_vm_project_key() {
        let app = Application::default();
        assert!(local_cwd(&app, Some("boat://checkout/machine/project")).is_err());
    }

    #[test]
    fn local_commands_require_an_open_checkout() {
        let app = Application::default();
        assert!(local_cwd(&app, Some("/tmp/caelum-not-open")).is_err());
        assert!(local_cwd(&app, None).is_err());
    }

    #[test]
    fn local_commands_reject_a_checkout_that_disappeared() {
        let path = checkout("disappeared");
        let app = app(&path);
        std::fs::remove_dir_all(&path).unwrap();
        assert!(local_cwd(&app, Some(path.to_str().unwrap())).is_err());
    }

    #[test]
    fn local_commands_accept_an_open_checkout_on_disk() {
        let path = checkout("open");
        let app = app(&path);
        assert_eq!(
            local_cwd(&app, Some(path.to_str().unwrap())).unwrap(),
            path.to_string_lossy()
        );
    }

    #[test]
    fn handler_rechecks_before_each_run() {
        let path = checkout("recheck");
        let app = app(&path);
        assert!(local_cwd(&app, Some(path.to_str().unwrap())).is_ok());
        // The active checkout can change between drawing the prompt and Enter.
        assert!(local_cwd(&app, Some("boat://checkout/machine/project")).is_err());
    }
}

//! Checkout commands and output for the draft that opened the reader.

use caelum_core::{
    application::presentation::{duration, now},
    runner::RunState,
};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};

use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    panels::Screen,
    quiet_button,
    ui::{self, Button},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Unset,
    Selected(usize),
    Choosing,
}

struct ActivePanel {
    project: String,
    destination: Destination,
    history_open: bool,
}

pub struct State {
    pub command: TextEdit,
    active: Option<ActivePanel>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            command: TextEdit::new(""),
            active: None,
        }
    }
}

impl State {
    pub fn project(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.project.as_str())
    }
}

pub fn active_project(s: &Workspace) -> Option<String> {
    let l = live(s);
    if l.managed_thread() {
        return None;
    }
    crate::split::composer_target(l)
        .map(|i| l.app.sessions[i].scope.project.clone())
        .or_else(|| l.app.active_project.clone())
        .or_else(|| {
            l.app
                .projects
                .iter()
                .find(|p| caelum_core::remote::native::checkout_id(&p.path).is_none())
                .map(|p| p.path.clone())
        })
        .filter(|p| caelum_core::remote::native::checkout_id(p).is_none())
}

pub fn open(s: &mut Workspace) {
    let Some(project) = active_project(s) else {
        return;
    };
    open_for(s, project);
}

pub fn open_for(s: &mut Workspace, project: String) {
    let l = live_mut(s);
    if l.runner.project() != Some(project.as_str()) {
        l.runner.command.clear();
    }
    let destination = crate::split::composer_target(l)
        .filter(|&i| l.app.sessions[i].scope.project == project)
        .map_or(Destination::Unset, Destination::Selected);
    l.runner.active = Some(ActivePanel {
        project: project.clone(),
        destination,
        history_open: false,
    });
    l.app.refresh_project_config(&project);
    if l.runner.command.text.trim().is_empty()
        && let Some(last) = l
            .app
            .runner
            .get(&project)
            .and_then(|r| r.history.first())
            .cloned()
    {
        l.runner.command.replace_text(last);
    }
    l.runner.command.focused = true;
    crate::panels::open_detail(l, Screen::Runner);
    l.panels.focus_route("runner-command");
}

pub fn run(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(project) = l.runner.project().map(str::to_owned) else {
        return;
    };
    if l.app.runner.running_id(&project).is_none() {
        let command = l.runner.command.text.clone();
        l.app.run_checkout_command(project, command);
    }
}

pub fn stop(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(project) = l.runner.project().map(str::to_owned) else {
        return;
    };
    l.app.stop_checkout_command(&project);
}

pub fn rerun(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(project) = l.runner.project().map(str::to_owned) else {
        return;
    };
    let command = l
        .app
        .runner
        .get(&project)
        .and_then(|r| {
            r.state
                .command()
                .map(str::to_owned)
                .or_else(|| r.history.first().cloned())
        })
        .unwrap_or_else(|| l.runner.command.text.clone());
    if !command.trim().is_empty() {
        l.runner.command.replace_text(command.clone());
        l.app.run_checkout_command(project, command);
    }
}

fn valid_draft(l: &crate::live::Live, index: usize, project: &str) -> bool {
    l.app.sessions.get(index).is_some_and(|session| {
        session.scope.project == project && !session.archived() && !session.forgotten()
    })
}

fn attach(s: &mut Workspace, index: usize, project: &str, tx: &mut Tx) {
    let l = live_mut(s);
    if l.panels.overlay() == Some(Screen::Runner)
        && l.runner.project() == Some(project)
        && valid_draft(l, index, project)
        && l.app.attach_runner_output(index, project)
    {
        crate::panels::back(s, tx);
    }
}

fn destinations(s: &Workspace, project: &str, k: &Kit) -> El {
    let l = live(s);
    let mut list = col()
        .w_full()
        .child(ui::caption("Attach output to draft", k));
    for (index, session) in l
        .app
        .sessions
        .iter()
        .enumerate()
        .filter(|(i, _)| valid_draft(l, *i, project))
    {
        let project = project.to_owned();
        list = list.child(
            ui::choice(&session.title, "", false, k)
                .key(format!("runner-destination-{index}"))
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    attach(s, index, &project, tx)
                }),
        );
    }
    let project = project.to_owned();
    list.child(
        Button::new("New draft in checkout")
            .variant(ButtonVariant::GhostMuted)
            .on_press_tx(move |s: &mut Workspace, tx| {
                let l = live_mut(s);
                let provider = l.app.default_provider_for(Some(&project));
                let index = l.app.new_session(caelum_core::application::Scope {
                    project: project.clone(),
                    provider,
                });
                l.sync_editors();
                attach(s, index, &project, tx);
            })
            .build(k),
    )
}

pub fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if live(s).panels.overlay() != Some(Screen::Runner) || !tx.focus_within("runner-command") {
        return false;
    }
    if ev.key == Key::Enter && !ev.mods.shift {
        run(s);
        return true;
    }
    false
}

pub fn panel(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(active) = l.runner.active.as_ref() else {
        return ui::empty(
            "No local checkout selected",
            "Open a project to run commands.",
            k,
        );
    };
    let project = active.project.as_str();
    let checkout = l.app.runner.get(project);
    let state = checkout.map(|c| &c.state).unwrap_or(&RunState::Idle);
    let running = state.running();
    let has_output = state.output().is_some();
    let destination = match active.destination {
        Destination::Selected(i) if valid_draft(l, i, project) => Destination::Selected(i),
        Destination::Choosing => Destination::Choosing,
        _ => Destination::Unset,
    };
    let can_rerun =
        !running && (state.command().is_some() || checkout.is_some_and(|c| !c.history.is_empty()));

    let input = ui::field(
        &l.runner.command,
        "Checkout command",
        "e.g. cargo test, make check…",
        k,
    )
    .grow(1.0)
    .min_w(0.0)
    .edit_menu("runner-command", |s| Some(&mut live_mut(s).runner.command))
    .on_input_key(crate::on_key);

    let action_btn = if running {
        Button::new("Stop")
            .variant(ButtonVariant::Danger)
            .on_press(stop)
            .build(k)
            .key("runner-stop")
    } else {
        Button::new("Run")
            .variant(ButtonVariant::Contrast)
            .disabled(l.runner.command.text.trim().is_empty())
            .on_press(run)
            .build(k)
            .key("runner-run")
    };

    let controls = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(input)
        .child(action_btn)
        .child(
            Button::new("Rerun")
                .variant(ButtonVariant::Neutral)
                .disabled(!can_rerun)
                .on_press(rerun)
                .build(k)
                .key("runner-rerun"),
        );

    let mut body = col()
        .key("runner-panel")
        .w_full()
        .min_h(0.0)
        .gap(8.0)
        .child(ui::caption(project, k).truncate())
        .child(controls);

    if let Some(error) = l.app.runner.stop_error(project) {
        body = body.child(
            text(format!("Could not stop: {error}"))
                .font(k.ty.small)
                .color(k.c.danger.fg)
                .wrap()
                .role("alert")
                .key("runner-stop-error"),
        );
    }

    if let Some(error) = l.app.project_config_error(project) {
        body = body.child(
            text(error)
                .font(k.ty.small)
                .color(k.c.warning.fg)
                .wrap()
                .key("runner-config-error"),
        );
    }

    if let Some(presets) = l
        .app
        .project_config(project)
        .map(|c| c.runner_presets.as_slice())
        .filter(|p| !p.is_empty())
    {
        let mut chips = row().w_full().gap(6.0).wrap().center_y();
        chips = chips.child(ui::caption("Presets", k));
        for (i, preset) in presets.iter().enumerate() {
            let cmd_run = preset.command.clone();
            chips = chips.child(
                Button::new(preset.name.clone())
                    .variant(ButtonVariant::Neutral)
                    .disabled(running)
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        l.runner.command.replace_text(cmd_run.clone());
                        run(s);
                    })
                    .build(k)
                    .help(preset.command.clone())
                    .key(format!("runner-preset-{i}")),
            );
        }
        body = body.child(chips);
    }

    if let Some(history) = checkout.map(|c| &c.history).filter(|h| !h.is_empty()) {
        body = body.child(
            Button::new(format!("History ({})", history.len()))
                .variant(ButtonVariant::GhostMuted)
                .on_press(|s: &mut Workspace| {
                    if let Some(active) = live_mut(s).runner.active.as_mut() {
                        active.history_open = !active.history_open;
                    }
                })
                .build(k)
                .px(6.0)
                .h(24.0)
                .expanded(active.history_open)
                .key("runner-history-toggle"),
        );
        if active.history_open {
            for (i, cmd) in history.iter().enumerate() {
                let cmd_run = cmd.clone();
                body = body.child(
                    ui::choice(cmd, "", false, k)
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s).runner.command.replace_text(cmd_run.clone());
                            run(s);
                        })
                        .help(cmd)
                        .key(format!("runner-history-{i}")),
                );
            }
        }
    }

    let (status_label, status_color, elapsed) = match state {
        RunState::Idle => ("Idle".to_owned(), k.c.text_muted, None),
        RunState::Running { started_at, .. } => (
            "Running".to_owned(),
            k.c.text_accent,
            Some(duration(now().saturating_sub(*started_at))),
        ),
        RunState::Exited {
            code: Some(0),
            duration_ms,
            ..
        } => (
            "Exit 0".to_owned(),
            k.c.success.fg,
            Some(duration(*duration_ms)),
        ),
        RunState::Exited {
            code: Some(c),
            duration_ms,
            ..
        } => (
            format!("Exit {c}"),
            k.c.danger.fg,
            Some(duration(*duration_ms)),
        ),
        RunState::Exited {
            code: None,
            duration_ms,
            ..
        } => (
            "Exited".to_owned(),
            k.c.text_muted,
            Some(duration(*duration_ms)),
        ),
        RunState::Cancelled { duration_ms, .. } => (
            "Stopped".to_owned(),
            k.c.warning.fg,
            Some(duration(*duration_ms)),
        ),
        RunState::Failed { .. } => ("Failed".to_owned(), k.c.danger.fg, None),
    };

    let copy_text = state.output().map(|(o, _)| o.to_owned());
    let header = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(status_label)
                .font(k.ty.small_medium)
                .color(status_color)
                .px(6.0)
                .py(2.0)
                .radius(5.0)
                .fill(k.c.layer_02),
        )
        .children(elapsed.map(|d| ui::caption(d, k)))
        .child(
            ui::caption(state.command().unwrap_or_default(), k)
                .min_w(0.0)
                .grow(1.0)
                .truncate(),
        )
        .children(copy_text.map(|copy| {
            quiet_button(&glyphs::COPY, "Copy output")
                .on_press(move |_: &mut Workspace, tx: &mut rune::Tx| tx.copy(copy.clone()))
                .build(k)
                .key("runner-copy")
        }));

    body = body.child(ui::divider(k)).child(header);

    match state {
        RunState::Idle => {}
        RunState::Failed { error, .. } => {
            body = body.child(
                text(error.clone())
                    .font(k.ty.mono)
                    .color(k.c.danger.fg)
                    .wrap()
                    .selectable(true),
            );
        }
        RunState::Running {
            output, truncated, ..
        }
        | RunState::Exited {
            output, truncated, ..
        }
        | RunState::Cancelled {
            output, truncated, ..
        } => {
            if *truncated {
                body = body.child(ui::caption("Last 64 KiB", k));
            }
            let display = if output.is_empty() {
                if running {
                    "Waiting for output…".to_owned()
                } else {
                    "(no output)".to_owned()
                }
            } else {
                output.clone()
            };
            body = body.child(
                col()
                    .key("runner-output")
                    .w_full()
                    .max_h(420.0)
                    .scroll(ScrollSpec { stick_bottom: true })
                    .child(
                        text(display)
                            .font(k.ty.mono)
                            .color(k.c.text_base)
                            .wrap_anywhere()
                            .selectable(true),
                    )
                    .scroll_bar(k),
            );
        }
    }

    if has_output {
        if destination == Destination::Choosing {
            body = body.child(destinations(s, project, k));
        } else {
            let project = project.to_owned();
            let label = match destination {
                Destination::Selected(index) => {
                    format!("Attach output to {}", l.app.sessions[index].title)
                }
                Destination::Unset | Destination::Choosing => "Choose destination draft…".into(),
            };
            body = body.child(
                k.interactive(
                    row().w_full().center_y().min_h(32.0).child(
                        ui::caption(&label, k)
                            .color(k.c.text_accent)
                            .truncate()
                            .min_w(0.0)
                            .grow(1.0),
                    ),
                )
                .role("button")
                .label(&label)
                .help(&label)
                .key("runner-attach")
                .focusable(true)
                .focus_ring(1.5, 0.0, k.c.border_focus)
                .on_press(
                    move |s: &mut Workspace, tx: &mut rune::Tx| match destination {
                        Destination::Selected(index) => attach(s, index, &project, tx),
                        Destination::Unset | Destination::Choosing => {
                            if let Some(active) = live_mut(s).runner.active.as_mut() {
                                active.destination = Destination::Choosing;
                            }
                        }
                    },
                ),
            );
        }
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(body)
        .scroll_bar(k)
}

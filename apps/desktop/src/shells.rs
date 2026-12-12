//! Bounded command previews and a captured-session output reader.
use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    quiet_button, ui,
};
use caelum_core::application::{
    Scope, Task, Workspace as Application,
    presentation::{duration, excerpt, now},
};
use caelum_protocol::OpenCodeBackgroundShell;
use rune::{El, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};

pub struct Panel {
    pub index: usize,
    scope: Scope,
    remote: String,
    title: String,
    commands: Vec<OpenCodeBackgroundShell>,
    selected: String,
    output: std::collections::HashMap<String, String>,
    revision: u64,
}
impl Panel {
    fn running(&self, app: &Application, id: &str) -> bool {
        app.sessions.get(self.index).is_some_and(|session| {
            session.scope == self.scope
                && session.remote_id.as_deref() == Some(&self.remote)
                && session.shells.iter().any(|command| command.id == id)
        })
    }

    pub fn sync(&mut self, app: &Application) {
        if let Some(session) = app
            .sessions
            .get(self.index)
            .filter(|s| s.scope == self.scope && s.remote_id.as_deref() == Some(&self.remote))
        {
            for command in &session.shells {
                if !self.commands.iter().any(|c| c.id == command.id) {
                    self.commands.push(command.clone());
                }
            }
        }
        if self.revision == app.services.revision {
            return;
        }
        self.revision = app.services.revision;
        for shell in &self.commands {
            if let Some(output) =
                output(app, &self.scope.project, &self.remote, &shell.id).filter(|v| !v.is_empty())
            {
                self.output.insert(shell.id.clone(), output.into());
            }
        }
    }
}
fn output<'a>(app: &'a Application, project: &str, remote: &str, id: &str) -> Option<&'a str> {
    let key = format!("opencode-shell-{id}");
    if let Some(entry) = app
        .sessions
        .iter()
        .filter(|session| {
            session.scope.provider == caelum_core::application::Provider::OpenCode
                && session.scope.project == project
                && session.remote_id.as_deref() == Some(remote)
                && !session.shells.iter().any(|shell| shell.id == id)
        })
        .flat_map(|session| session.conversation.entries.iter().rev())
        .find(|entry| entry.id == key && entry.background() && entry.complete())
    {
        return Some(&entry.output);
    }
    app.services
        .checkouts
        .get(project)?
        .shell_output
        .get(&(remote.into(), id.into()))
        .map(String::as_str)
}
fn task(project: &str, remote: &str, id: &str, stop: bool) -> Task {
    Task::Shell {
        project: project.into(),
        session: remote.into(),
        id: id.into(),
        stop,
    }
}
pub fn open(s: &mut Workspace, index: usize, id: String) {
    let l = live_mut(s);
    let session = &l.app.sessions[index];
    let Some(remote) = session.remote_id.clone() else {
        return;
    };
    let mut panel = Panel {
        index,
        scope: session.scope.clone(),
        remote,
        title: session.title.clone(),
        commands: session.shells.clone(),
        selected: id,
        output: Default::default(),
        revision: u64::MAX,
    };
    panel.sync(&l.app);
    l.app.task(task(
        &panel.scope.project,
        &panel.remote,
        &panel.selected,
        false,
    ));
    l.shell_panel = Some(panel);
    crate::panels::open_detail(l, Screen::Shells);
}
fn header(
    app: &Application,
    shell: &OpenCodeBackgroundShell,
    project: &str,
    remote: &str,
    running: bool,
    copy_output: Option<&str>,
    k: &Kit,
) -> El {
    let prefix = if copy_output.is_some() { "output-" } else { "" };
    let read = task(project, remote, &shell.id, false);
    let stop = task(project, remote, &shell.id, true);
    let status = if running {
        row()
            .center_y()
            .gap(5.0)
            .px(6.0)
            .py(2.0)
            .radius(5.0)
            .fill(k.alpha(k.c.text_accent, 0.12))
            .child(
                rune::el()
                    .size(5.0, 5.0)
                    .radius(2.5)
                    .fill(k.c.text_accent)
                    .a11y_hidden(),
            )
            .child(ui::busy_text("Running", k.ty.small, k))
    } else {
        text("Finished")
            .font(k.ty.small)
            .color(k.c.text_muted)
            .px(6.0)
            .py(2.0)
            .radius(5.0)
            .fill(k.c.layer_02)
    };
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(rune::icon(&ui::TERMINAL, 14.0).color(k.c.icon_muted))
        .child(
            text(excerpt(&shell.command))
                .font(k.ty.mono)
                .color(k.c.text_base)
                .truncate()
                .min_w(0.0)
                .grow(1.0)
                .help(&shell.command)
                .key(format!("{prefix}shell-command-{}", shell.id)),
        )
        .child(status)
        .children(
            running.then(|| ui::metadata(duration(now().saturating_sub(shell.started_at)), k)),
        )
        .children(copy_output.map(|value| {
            let copy = value.to_owned();
            quiet_button(&glyphs::COPY, "Copy command output")
                .disabled(value.is_empty())
                .on_press_tx(move |_: &mut Workspace, tx| tx.copy(copy.clone()))
                .build(k)
                .key(format!("{prefix}copy-shell-{}", shell.id))
        }))
        .child(
            quiet_button(&ui::REFRESH, "Refresh command output")
                .disabled(!running || app.services.busy(&read))
                .on_press(move |s: &mut Workspace| live_mut(s).app.task(read.clone()))
                .build(k)
                .key(format!("{prefix}refresh-shell-{}", shell.id)),
        )
        .child(
            ui::Button::new(if app.services.busy(&stop) {
                "Stopping…"
            } else {
                "Stop"
            })
            .icon(&crate::STOP)
            .variant(ButtonVariant::Neutral)
            .disabled(!running || app.services.busy(&stop))
            .on_press(move |s: &mut Workspace| live_mut(s).app.task(stop.clone()))
            .build(k)
            .h(26.0)
            .px(8.0)
            .key(format!("{prefix}stop-shell-{}", shell.id)),
        )
}
pub fn view(s: &Workspace, k: &Kit, index: usize) -> El {
    let l = live(s);
    if l.panels.overlay() == Some(Screen::Shells)
        && l.shell_panel.as_ref().is_some_and(|p| p.index == index)
    {
        return col();
    }
    let session = &l.app.sessions[index];
    let (Some(shell), Some(remote)) = (session.shells.first(), session.remote_id.as_ref()) else {
        return col();
    };
    let collapsed = l.collapsed_shells.contains(&index);
    let title = if session.shells.len() > 1 {
        format!("{} background commands", session.shells.len())
    } else {
        "Background command".into()
    };
    let mut summary = row()
        .key("background-shell-summary")
        .w_full()
        .center_y()
        .gap(4.0);
    if collapsed || session.shells.len() > 1 {
        summary = summary
            .child(rune::icon(&ui::TERMINAL, 13.0).color(k.c.icon_muted))
            .child(
                ui::caption(&title, k)
                    .truncate()
                    .min_w(0.0)
                    .grow(1.0)
                    .help(&title),
            );
    } else {
        summary = summary.child(rune::el().grow(1.0));
    }
    if !collapsed {
        let id = shell.id.clone();
        summary = summary.child(
            ui::Button::new(if session.shells.len() > 1 {
                "View all"
            } else {
                "Output"
            })
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| open(s, index, id.clone()))
            .build(k)
            .h(24.0)
            .px(6.0)
            .key("view-shell-output")
            .label("View command output"),
        );
    }
    summary = summary.child(
        ui::Button::new(if collapsed { "Show" } else { "Hide" })
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut Workspace| {
                let hidden = &mut live_mut(s).collapsed_shells;
                if !hidden.remove(&index) {
                    hidden.insert(index);
                }
            })
            .build(k)
            .h(24.0)
            .px(6.0)
            .key("toggle-background-shells")
            .label(if collapsed {
                "Show background commands"
            } else {
                "Hide background commands"
            })
            .expanded(!collapsed),
    );
    let body = col()
        .key("background-shells")
        .w_full()
        .gap(4.0)
        .py(if collapsed { 0.0 } else { 4.0 });
    if collapsed {
        return body.child(summary);
    }
    let mut preview = col()
        .w_full()
        .gap(1.0)
        .key("shell-preview")
        .max_h(50.0)
        .clip_rounded(0.0);
    let value = output(&l.app, &session.scope.project, remote, &shell.id)
        .filter(|v| !v.trim().is_empty())
        .unwrap_or("Waiting for output…");
    let lines: Vec<_> = value.lines().rev().take(3).collect();
    for line in lines.into_iter().rev() {
        preview = preview.child(
            text(line)
                .font(rune::TextStyle {
                    size: 11.0,
                    line_height: 16.0,
                    ..k.ty.mono
                })
                .color(k.c.text_muted)
                .truncate()
                .w_full()
                .h(16.0),
        );
    }
    let mut body = body
        .child(header(
            &l.app,
            shell,
            &session.scope.project,
            remote,
            true,
            None,
            k,
        ))
        .child(preview)
        .child(summary);
    for stop in [true, false] {
        if let Some(error) =
            l.app
                .services
                .error(&task(&session.scope.project, remote, &shell.id, stop))
        {
            body = body.child(
                ui::caption(excerpt(error), k)
                    .truncate()
                    .color(k.c.danger.fg)
                    .help(error),
            );
            break;
        }
    }
    body.child(ui::divider(k))
}
pub fn panel(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(panel) = &l.shell_panel else {
        return col();
    };
    let mut body = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .child(ui::caption(&panel.title, k).truncate().help(&panel.title));
    if panel.commands.len() > 1 {
        let mut list = col().w_full().gap(2.0).focus_group();
        for command in &panel.commands {
            let id = command.id.clone();
            let route = l.panels.route_id();
            list = list.child(
                ui::choice(&excerpt(&command.command), "", panel.selected == id, k)
                    .help(&command.command)
                    .on_press(move |s: &mut Workspace| {
                        let l = live_mut(s);
                        let Some(panel) = l
                            .shell_panel
                            .as_mut()
                            .filter(|_| l.panels.route_id() == route)
                        else {
                            return;
                        };
                        panel.selected.clone_from(&id);
                        if panel.running(&l.app, &id) {
                            l.app
                                .task(task(&panel.scope.project, &panel.remote, &id, false));
                        }
                    }),
            );
        }
        body = body.child(
            col()
                .w_full()
                .max_h(110.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(list)
                .scroll_bar(k),
        );
    }
    let Some(command) = panel.commands.iter().find(|c| c.id == panel.selected) else {
        return body;
    };
    let running = panel.running(&l.app, &command.id);
    let output = output(&l.app, &panel.scope.project, &panel.remote, &command.id)
        .filter(|value| !value.is_empty())
        .or_else(|| panel.output.get(&command.id).map(String::as_str))
        .unwrap_or_default();
    body = body.child(header(
        &l.app,
        command,
        &panel.scope.project,
        &panel.remote,
        running,
        Some(output),
        k,
    ));
    if let Some(error) = l
        .app
        .services
        .error(&task(
            &panel.scope.project,
            &panel.remote,
            &command.id,
            false,
        ))
        .or_else(|| {
            l.app.services.error(&task(
                &panel.scope.project,
                &panel.remote,
                &command.id,
                true,
            ))
        })
    {
        body = body.child(ui::caption(error, k).color(k.c.danger.fg));
    }
    body.child(
        col()
            .key(format!("shell-output-{}", command.id))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .radius(8.0)
            .fill(k.c.bg_base)
            .border(1.0, k.c.border_base)
            .clip_rounded(8.0)
            .scroll(rune::ScrollSpec { stick_bottom: true })
            .child(
                text(if !output.is_empty() {
                    output
                } else if running {
                    "Waiting for output…"
                } else {
                    "(no output)"
                })
                .font(k.ty.mono)
                .color(k.c.text_base)
                .wrap_anywhere()
                .selectable(true)
                .padding(12.0),
            )
            .scroll_bar(k),
    )
}

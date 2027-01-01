//! Session-owned background commands in the composer's context scroller.
use crate::{
    Workspace, copy_feedback,
    live::{Live, live, live_mut},
    quiet_button, ui,
};
use caelum_core::application::{
    Session, SessionKey, Task, Workspace as Application,
    presentation::{Outcome, duration, entry_outcome, excerpt, now},
};
use caelum_protocol::OpenCodeBackgroundShell as Shell;
use rune::{El, Key, ScrollSpec, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

/// Only the inspected command survives removal from the running list. Its last
/// tail bridges the gap between list retirement and the final transcript event.
pub(crate) enum Open {
    List,
    Output {
        shell: Shell,
        position: usize,
        tail: String,
    },
}

fn task(owner: &SessionKey, id: &str, stop: bool) -> Task {
    Task::Shell {
        project: owner.scope.project.clone(),
        session: owner.id.clone(),
        id: id.into(),
        stop,
    }
}

fn cached<'a>(app: &'a Application, owner: &SessionKey, id: &str) -> Option<&'a str> {
    app.services
        .checkouts
        .get(&owner.scope.project)?
        .shell_output
        .get(&(owner.id.clone(), id.into()))
        .map(String::as_str)
        .filter(|value| !value.is_empty())
}

pub(crate) fn remember_tails(l: &mut Live) {
    for (owner, open) in &mut l.open_shells {
        if let Open::Output { shell, tail, .. } = open
            && let Some(value) = cached(&l.app, owner, &shell.id)
            && tail != value
        {
            value.clone_into(tail);
        }
    }
}

fn available(l: &Live, index: usize) -> bool {
    let session = &l.app.sessions[index];
    session.shell_controls_available()
        && crate::remote::native::git_ready(l, &session.scope.project)
}

pub(crate) fn refresh(l: &mut Live, index: usize) {
    let session = &l.app.sessions[index];
    if available(l, index)
        && let Some(owner) = session.key()
        && let Some(Open::Output { shell, .. }) = l.open_shells.get(&owner)
        && session.shells.iter().any(|c| c.id == shell.id)
        && session.conversation.shell_result(&shell.id).is_none()
        && !l.app.services.busy(&task(&owner, &shell.id, true))
        && l.app
            .services
            .error(&task(&owner, &shell.id, false))
            .is_none()
    {
        l.app.task(task(&owner, &shell.id, false));
    }
}

/// Reconcile collapsed and off-screen commands too, without fetching their logs.
pub(crate) fn poll_lists(l: &mut Live) {
    for index in 0..l.app.sessions.len() {
        if !l.app.sessions[index].shells.is_empty() && available(l, index) {
            l.app.poll_shells(index);
        }
    }
}

pub(crate) fn open(l: &mut Live, index: usize, id: &str) {
    let session = &l.app.sessions[index];
    let Some(owner) = session.key() else { return };
    let Some(position) = session.shells.iter().position(|c| c.id == id) else {
        return;
    };
    let shell = session.shells[position].clone();
    let tail = cached(&l.app, &owner, id).unwrap_or_default().into();
    l.open_shells.insert(
        owner,
        Open::Output {
            shell,
            position,
            tail,
        },
    );
    refresh(l, index);
}

fn close_output(l: &mut Live, owner: &SessionKey, many: bool) {
    if many {
        l.open_shells.insert(owner.clone(), Open::List);
    } else {
        l.open_shells.remove(owner);
    }
}

fn summary(k: &Kit, owner: &SessionKey, count: usize, open: bool) -> El {
    let owner = owner.clone();
    let label = format!("{count} background commands");
    ui::composer_disclosure(k, open)
        .key("toggle-background-shells")
        .w_full()
        .label(&label)
        .child(ui::busy_icon(&ui::TERMINAL, 14., k))
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(k.c.text_base)
                .truncate()
                .min_w(0.),
        )
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
            let l = live_mut(s);
            if open {
                l.open_shells.remove(&owner);
            } else {
                l.open_shells.insert(owner.clone(), Open::List);
            }
            tx.scroll_key_to("background-shells", 0.);
        })
}

pub(crate) fn view(s: &Workspace, k: &Kit, index: usize) -> Option<El> {
    let l = live(s);
    let session = &l.app.sessions[index];
    if session.shells.is_empty() && l.open_shells.is_empty() {
        return None;
    }
    let owner = session.key()?;
    let open = l.open_shells.get(&owner);
    let body = col()
        .key("background-shells")
        .w_full()
        .role("group")
        .label("Background commands");
    let header = |count| {
        col()
            .w_full()
            .child(summary(k, &owner, count, open.is_some()))
    };
    let rows = command_rows(session, open, available(l, index));
    if open.is_none() && rows.len() > 1 {
        return Some(body.child(header(rows.len())));
    }
    match rows.as_slice() {
        [] => return None,
        [single] => {
            return Some(
                body.child(single.view(s, k, index, &owner, false))
                    .child(ui::divider(k)),
            );
        }
        _ => {}
    }
    let list = col()
        .w_full()
        .children(rows.iter().map(|row| row.view(s, k, index, &owner, true)));
    let list = ui::composer_list(s, body, header(rows.len()), list, k);
    Some(list.on_key(move |s: &mut Workspace, ev, tx| {
        if ev.key != Key::Escape {
            return false;
        }
        live_mut(s).open_shells.remove(&owner);
        tx.focus("toggle-background-shells", true);
        true
    }))
}

struct CommandRow<'a> {
    shell: &'a Shell,
    status: Outcome,
    output: Option<&'a str>,
}

fn command_rows<'a>(
    session: &'a Session,
    open: Option<&'a Open>,
    available: bool,
) -> Vec<CommandRow<'a>> {
    let mut rows: Vec<_> = session
        .shells
        .iter()
        .filter(|shell| available && session.conversation.shell_result(&shell.id).is_none())
        .map(|shell| CommandRow {
            shell,
            status: Outcome::Running,
            output: None,
        })
        .collect();
    let Some(Open::Output {
        shell,
        position,
        tail,
    }) = open
    else {
        return rows;
    };
    if let Some(row) = rows.iter_mut().find(|row| row.shell.id == shell.id) {
        row.output = Some(tail);
    } else {
        let entry = session.conversation.shell_result(&shell.id);
        let status = entry.map_or(Outcome::Unknown, entry_outcome);
        let output = entry
            .filter(|e| !e.output.is_empty())
            .map_or(tail, |e| &e.output);
        rows.insert(
            (*position).min(rows.len()),
            CommandRow {
                shell,
                status,
                output: Some(output),
            },
        );
    }
    rows
}

impl CommandRow<'_> {
    fn toggle(&self, k: &Kit, index: usize, owner: &SessionKey, many: bool) -> El {
        let owner = owner.clone();
        let shell = self.shell;
        let id = shell.id.clone();
        let expanded = self.output.is_some();
        let running = self.status == Outcome::Running;
        let label = excerpt(&shell.command);
        let detail = match self.status {
            Outcome::Running => duration(now().saturating_sub(shell.started_at)),
            Outcome::Failure => "Failed".into(),
            Outcome::Interrupted => "Stopped".into(),
            Outcome::Unknown => "Exit unknown".into(),
            _ => "Finished".into(),
        };
        let command = text(&label)
            .key(format!("shell-command-{id}"))
            .font(crate::activity::output_font(k))
            .color(k.c.text_base)
            .help_above()
            .truncate()
            .min_w(0.)
            .grow(1.);
        ui::composer_disclosure(k, expanded)
            .key(format!("toggle-shell-{id}"))
            .grow(1.)
            .label(&label)
            .description(format!(
                "{} command output · {detail}",
                if expanded { "Hide" } else { "Show" }
            ))
            .children((!many).then(|| {
                if running {
                    ui::busy_icon(&ui::TERMINAL, 14., k)
                } else {
                    rune::icon(&ui::TERMINAL, 14.).color(k.c.icon_muted)
                }
            }))
            .child(if label == shell.command {
                command.help_when_truncated(&shell.command)
            } else {
                command.help(&shell.command)
            })
            .child(if self.status == Outcome::Failure {
                ui::caption(detail, k).color(k.c.danger.fg)
            } else {
                ui::metadata(detail, k)
            })
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                let l = live_mut(s);
                if !expanded {
                    open(l, index, &id);
                    tx.scroll_key_to(format!("shell-row-{id}"), if many { 28. } else { 0. });
                } else {
                    close_output(l, &owner, many);
                    if !running {
                        tx.focus(format!("live-draft-{index}"), false);
                    }
                }
            })
    }

    fn view(&self, s: &Workspace, k: &Kit, index: usize, owner: &SessionKey, many: bool) -> El {
        let app = &live(s).app;
        let id = &self.shell.id;
        let running = self.status == Outcome::Running;
        let mut header = row()
            .w_full()
            .center_y()
            .gap(2.)
            .child(self.toggle(k, index, owner, many));
        let mut body =
            col()
                .key(format!("shell-row-{id}"))
                .w_full()
                .pl(if many { 18. } else { 0. });
        if let Some(value) = self.output {
            let key = format!("copy-shell-{index}-{id}");
            let copy_key = key.clone();
            let copy = value.to_owned();
            header = header.child(
                copy_feedback::button(s, &key, "Copy command output")
                    .disabled(value.is_empty())
                    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                        copy_feedback::text(s, tx, copy_key.clone(), copy.clone())
                    })
                    .build(k)
                    .key(key),
            );
        }
        let mut error = None;
        if running && (!many || self.output.is_some()) {
            let read = task(owner, id, false);
            let stop = task(owner, id, true);
            let stopping = app.services.busy(&stop);
            error = app
                .services
                .error(&stop)
                .or_else(|| app.services.error(&read));
            if self.output.is_some() {
                header = header.child(
                    quiet_button(&ui::REFRESH, "Refresh command output")
                        .disabled(stopping || app.services.busy(&read))
                        .on_press(move |s: &mut Workspace| live_mut(s).app.task(read.clone()))
                        .build(k)
                        .key(format!("refresh-shell-{id}")),
                );
            }
            header = header.child(
                ui::Button::new(if stopping { "Stopping…" } else { "Stop" })
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(stopping)
                    .on_press(move |s: &mut Workspace| live_mut(s).app.task(stop.clone()))
                    .build(k)
                    .h(24.)
                    .px(8.)
                    .label("Stop background command")
                    .key(format!("stop-shell-{id}")),
            );
        }
        body = body.child(header);
        if let Some(error) = error {
            body = body.child(
                ui::caption(excerpt(error), k)
                    .truncate()
                    .color(k.c.danger.fg)
                    .help(error),
            );
        }
        let Some(value) = self.output else {
            return body;
        };
        let owner = owner.clone();
        let focus = if running {
            format!("toggle-shell-{id}")
        } else {
            format!("live-draft-{index}")
        };
        let key = format!("shell-output-{id}");
        body.child(log(k, id, value, running, many))
            .on_key(move |s: &mut Workspace, ev, tx| {
                match ev.key {
                    Key::Escape => {
                        close_output(live_mut(s), &owner, many);
                        tx.focus(&focus, true);
                    }
                    Key::PageUp => tx.scroll_page(&key, -1),
                    Key::PageDown => tx.scroll_page(&key, 1),
                    _ => return false,
                }
                true
            })
    }
}

fn log(k: &Kit, id: &str, value: &str, running: bool, many: bool) -> El {
    let log = col()
        .key(format!("shell-output-{id}"))
        .role("region")
        .label("Command output")
        .w_full()
        .max_h(if many { 100. } else { 140. })
        .scroll(ScrollSpec { stick_bottom: true })
        .child(
            ui::selectable(
                if !value.is_empty() {
                    value
                } else if running {
                    "Waiting for output…"
                } else {
                    "(no output)"
                },
                k,
            )
            .key(format!("shell-text-{id}"))
            .font(crate::activity::output_font(k))
            .color(k.c.text_muted)
            .wrap_anywhere()
            .pr(12.)
            .w_full(),
        )
        .scroll_bar(k);
    crate::activity::output_rail(log, k.c.border_base)
        .pl(11.)
        .mb(6.)
}

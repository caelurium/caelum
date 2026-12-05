//! VM-owned ChatGPT device sign-in. The VM's OpenCode service creates and keeps
//! the credential; this surface only carries its one-time code and link.

use crate::{
    Workspace,
    live::{Live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::{
    application::{Command, Event, Provider, Reply, Scope, Task, TaskReply},
    remote::native::{Status, checkout_id, project_key},
};
use caelum_protocol::{VmChatGptLoginAttempt, VmChatGptLoginStatus};
use rune::{El, Tx, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const POLL_EVERY: Duration = Duration::from_secs(2);
const START_TIMEOUT: Duration = Duration::from_secs(8);
const LOGIN_HOST: &str = "auth.openai.com";

#[derive(Default)]
pub(crate) struct State {
    sessions: BTreeMap<String, Session>,
    open: Option<String>,
}

struct Session {
    project: String,
    started: Instant,
    next_poll: Instant,
    attempt: Option<VmChatGptLoginAttempt>,
    phase: Phase,
    request: Option<u64>,
}

#[derive(Clone, PartialEq, Eq)]
enum Phase {
    Starting,
    Pending,
    Complete,
    Failed(String),
    Expired,
}

impl Phase {
    fn active(&self) -> bool {
        matches!(self, Self::Starting | Self::Pending)
    }
}

impl Session {
    fn starting(project: String) -> Self {
        let now = Instant::now();
        Self {
            project,
            started: now,
            next_poll: now,
            attempt: None,
            phase: Phase::Starting,
            request: None,
        }
    }
}

fn runner_id(l: &Live) -> Option<String> {
    let id = if l.panels.screen == Screen::Remote {
        l.app.remote.saved.selected.clone()?
    } else {
        checkout_id(l.app.active_project.as_deref()?)?.to_owned()
    };
    l.app
        .remote
        .saved
        .checkouts
        .get(&id)
        .filter(|c| c.opencode_runner)
        .map(|_| id)
}

fn runner_project(id: &str) -> String {
    project_key(&format!("{id}/opencode"))
}

pub(crate) fn target(l: &Live) -> Option<String> {
    runner_id(l).filter(|id| l.app.can_open_vm_session(id))
}

pub(crate) fn open_for(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    if !l.app.remote.saved.checkouts.get(id).is_some_and(|c| {
        c.opencode_runner && matches!(c.phase, caelum_core::remote::Phase::Ready { .. })
    }) {
        return;
    }
    if !l
        .remote
        .login
        .sessions
        .get(id)
        .is_some_and(|session| session.phase.active())
    {
        let project = runner_project(id);
        l.remote
            .login
            .sessions
            .insert(id.into(), Session::starting(project.clone()));
        l.app.task(Task::VmChatGptLoginStart { project });
    }
    l.remote.login.open = Some(id.into());
    l.panels.set_overlay(Some(Screen::VmLogin));
    l.schedule();
}

pub(crate) fn cancel(l: &mut Live) {
    if let Some(id) = l.remote.login.open.take() {
        l.remote.login.sessions.remove(&id);
    }
}

pub(crate) fn close(s: &mut Workspace) {
    let l = live_mut(s);
    cancel(l);
    if l.panels.overlay() == Some(Screen::VmLogin) {
        l.panels.set_overlay(None);
    }
    l.focus();
}

fn retry(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let project = runner_project(id);
    l.remote.login.sessions.remove(id);
    l.remote
        .login
        .sessions
        .insert(id.into(), Session::starting(project.clone()));
    l.app.task(Task::VmChatGptLoginStart { project });
    l.remote.login.open = Some(id.into());
    l.panels.set_overlay(Some(Screen::VmLogin));
    l.schedule();
}

pub(crate) fn observe_command(l: &mut Live, request: u64, command: &Command) {
    let Command::Task(task) = command else {
        return;
    };
    match task {
        Task::VmChatGptLoginStart { project } => {
            if let Some(session) = l.remote.login.sessions.values_mut().find(|session| {
                session.project == *project
                    && session.phase == Phase::Starting
                    && session.request.is_none()
            }) {
                session.request = Some(request);
            }
        }
        Task::VmChatGptLoginPoll {
            project,
            attempt_id,
        } => {
            if let Some(session) = l.remote.login.sessions.values_mut().find(|session| {
                session.project == *project
                    && session.phase == Phase::Pending
                    && session
                        .attempt
                        .as_ref()
                        .is_some_and(|attempt| attempt.attempt_id == *attempt_id)
                    && session.request.is_none()
            }) {
                session.request = Some(request);
            }
        }
        _ => {}
    }
}

pub(crate) fn submit_failed(l: &mut Live, request: u64, error: &str) {
    if let Some(session) = l
        .remote
        .login
        .sessions
        .values_mut()
        .find(|session| session.request == Some(request) && session.phase.active())
    {
        session.request = None;
        session.phase = Phase::Failed(error.into());
    }
}

pub(crate) fn events(l: &mut Live, events: &[Event]) -> bool {
    let mut changed = false;
    for event in events {
        let Event::Completed(request, result) = event else {
            continue;
        };
        let Some(id) = l
            .remote
            .login
            .sessions
            .iter()
            .find_map(|(id, session)| (session.request == Some(*request)).then(|| id.clone()))
        else {
            continue;
        };
        let mut refresh = None;
        {
            let Some(session) = l.remote.login.sessions.get_mut(&id) else {
                continue;
            };
            session.request = None;
            match result {
                Ok(Reply::Task(TaskReply::VmChatGptLogin(attempt))) => {
                    if attempt.url.is_empty() || !safe_url(&attempt.url) {
                        session.phase =
                            Phase::Failed("The VM returned an unsafe sign-in link.".into());
                    } else {
                        let now = Instant::now();
                        session.next_poll = now + POLL_EVERY;
                        session.attempt = Some(attempt.clone());
                        session.phase = Phase::Pending;
                    }
                }
                Ok(Reply::Task(TaskReply::VmChatGptLoginStatus(status))) => match status {
                    VmChatGptLoginStatus::Pending { time } => {
                        if let Some(attempt) = &mut session.attempt {
                            attempt.time = *time;
                        }
                        session.next_poll = Instant::now() + POLL_EVERY;
                        session.phase = Phase::Pending;
                    }
                    VmChatGptLoginStatus::Complete { time } => {
                        if let Some(attempt) = &mut session.attempt {
                            attempt.time = *time;
                        }
                        session.phase = Phase::Complete;
                        refresh = Some(session.project.clone());
                    }
                    VmChatGptLoginStatus::Failed { message, time } => {
                        if let Some(attempt) = &mut session.attempt {
                            attempt.time = *time;
                        }
                        session.phase = Phase::Failed(message.clone());
                    }
                    VmChatGptLoginStatus::Expired { time } => {
                        if let Some(attempt) = &mut session.attempt {
                            attempt.time = *time;
                        }
                        session.phase = Phase::Expired;
                    }
                },
                Ok(_) => {
                    session.phase = Phase::Failed("Unexpected ChatGPT login response.".into());
                }
                Err(error) => session.phase = Phase::Failed(error.clone()),
            }
        }
        if let Some(project) = refresh
            && l.app.remote.saved.checkouts.contains_key(&id)
        {
            l.app.refresh_choices_for(Scope {
                project,
                provider: Provider::OpenCode,
            });
            l.schedule();
        }
        changed = true;
    }
    changed
}

pub(crate) fn poll(l: &mut Live, tx: &mut Tx) -> bool {
    if l.fixture || l.evaluation {
        return false;
    }
    let now = Instant::now();
    let mut changed = false;
    let mut requests = Vec::new();
    let mut wake = false;
    for session in l.remote.login.sessions.values_mut() {
        if session.phase.active()
            && let Some(Status::Disconnected(error)) = l.native.status(&session.project)
        {
            session.request = None;
            session.phase = Phase::Failed(error.clone());
            changed = true;
        }
        match session.phase {
            Phase::Starting => {
                if session.request.is_none() && now.duration_since(session.started) >= START_TIMEOUT
                {
                    session.phase = Phase::Failed("The VM did not start a ChatGPT sign-in.".into());
                    changed = true;
                } else {
                    wake = true;
                }
            }
            Phase::Pending => {
                if session.request.is_none()
                    && now >= session.next_poll
                    && let Some(attempt) = &session.attempt
                {
                    session.next_poll = now + POLL_EVERY;
                    requests.push(Task::VmChatGptLoginPoll {
                        project: session.project.clone(),
                        attempt_id: attempt.attempt_id.clone(),
                    });
                }
                wake = true;
            }
            Phase::Complete | Phase::Failed(_) | Phase::Expired => {}
        }
    }
    for task in requests {
        l.app.task(task);
        changed = true;
    }
    if wake {
        tx.wake_after(Duration::from_millis(250));
    }
    changed
}

pub(crate) fn view(s: &Workspace, k: &Kit) -> El {
    let l = crate::live::live(s);
    let Some(id) = l.remote.login.open.as_deref() else {
        return col();
    };
    let Some(session) = l.remote.login.sessions.get(id) else {
        return col();
    };
    let checkout = l.app.remote.saved.checkouts.get(id);
    let name = checkout.map_or("this VM", |checkout| checkout.title());
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(icon(&ui::SERVER, 15.0).color(k.c.icon_muted))
                .child(
                    text(name)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .grow(1.0),
                ),
        )
        .child(ui::caption(
            "Signs in the OpenCode service on this VM. This computer's OpenCode login is unchanged.",
            k,
        ))
        .child(ui::divider(k));
    body = match &session.phase {
        Phase::Starting => body.child(
            ui::busy_text("Starting ChatGPT sign-in on the VM…", k.ty.small_medium, k)
                .role("status"),
        ),
        Phase::Pending => {
            let attempt = session.attempt.as_ref();
            let url = attempt
                .map(|attempt| attempt.url.as_str())
                .unwrap_or_default();
            let safe = safe_url(url);
            if let Some(instructions) = attempt.map(|attempt| attempt.instructions.as_str()) {
                if let Some(code) = device_code(instructions) {
                    let copy = code.to_owned();
                    body = body.child(
                        row()
                            .w_full()
                            .center_y()
                            .gap(8.0)
                            .child(ui::caption("Device code", k))
                            .child(
                                text(code)
                                    .font(k.ty.mono)
                                    .color(k.c.text_base)
                                    .selectable(true),
                            )
                            .child(rune::el().grow(1.0))
                            .child(
                                ui::Button::new("Copy code")
                                    .variant(ButtonVariant::GhostMuted)
                                    .on_press_tx(move |_: &mut Workspace, tx| tx.copy(copy.clone()))
                                    .build(k)
                                    .key("vm-login-copy-code"),
                            ),
                    );
                } else {
                    body = body.child(ui::caption(instructions, k).selectable(true));
                }
            }
            body = body.child(
                row()
                    .w_full()
                    .min_h(34.0)
                    .px(10.0)
                    .py(6.0)
                    .gap(8.0)
                    .center_y()
                    .radius(7.0)
                    .fill(k.c.layer_01)
                    .child(
                        text(url)
                            .font(k.ty.small)
                            .color(if safe { k.c.text_base } else { k.c.danger.fg })
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0)
                            .selectable(true),
                    )
                    .children(safe.then(|| {
                        let open = url.to_owned();
                        ui::Button::new("Open sign-in page")
                            .variant(ButtonVariant::Contrast)
                            .on_press_tx(move |_: &mut Workspace, tx| {
                                if safe_url(&open) {
                                    let _ = tx.open_url(&open);
                                }
                            })
                            .build(k)
                            .key("vm-login-open")
                    })),
            );
            if !safe {
                body = body.child(
                    text("The sign-in link could not be verified. Start a new sign-in.")
                        .font(k.ty.small)
                        .color(k.c.danger.fg)
                        .wrap(),
                );
            }
            body.child(ui::busy_text("Waiting for ChatGPT…", k.ty.small_medium, k).role("status"))
        }
        Phase::Complete => body
            .child(
                row()
                    .center_y()
                    .gap(6.0)
                    .child(
                        rune::el()
                            .size(6.0, 6.0)
                            .radius(3.0)
                            .fill(k.c.success.fg)
                            .a11y_hidden(),
                    )
                    .child(
                        text("Signed in on the VM. OpenCode models were refreshed.")
                            .font(k.ty.small_medium)
                            .color(k.c.text_base)
                            .wrap(),
                    ),
            )
            .child(ui::caption(
                "Credentials remain in the VM's OpenCode service.",
                k,
            )),
        Phase::Failed(error) => body
            .child(
                text("ChatGPT sign-in failed")
                    .font(k.ty.ui_medium)
                    .color(k.c.danger.fg),
            )
            .child(
                text(error)
                    .font(k.ty.small)
                    .color(k.c.danger.fg)
                    .wrap()
                    .selectable(true),
            ),
        Phase::Expired => body
            .child(
                text("The device code expired")
                    .font(k.ty.ui_medium)
                    .color(k.c.warning.fg),
            )
            .child(ui::caption(
                "Start a new sign-in to get a fresh code for this VM.",
                k,
            )),
    };
    let id = id.to_owned();
    let mut actions = row().w_full().flex_wrap().gap(6.0).justify_end();
    match &session.phase {
        Phase::Starting | Phase::Pending => {
            actions = actions.child(
                ui::Button::new("Cancel")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(close)
                    .build(k)
                    .key("vm-login-cancel"),
            );
        }
        Phase::Complete | Phase::Failed(_) | Phase::Expired => {
            if !matches!(&session.phase, Phase::Complete) {
                let retry_id = id.clone();
                actions = actions.child(
                    ui::Button::new("Try again")
                        .variant(ButtonVariant::Contrast)
                        .on_press(move |s: &mut Workspace| retry(s, &retry_id))
                        .build(k)
                        .key("vm-login-retry"),
                );
            }
            actions = actions.child(
                ui::Button::new("Dismiss")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(close)
                    .build(k)
                    .key("vm-login-dismiss"),
            );
        }
    }
    body.child(ui::divider(k)).child(actions)
}

pub(crate) fn fixture(l: &mut Live, id: &str, failed: bool) {
    let project = runner_project(id);
    let attempt = VmChatGptLoginAttempt {
        attempt_id: "con_0123456789ABCDEFGHIJKLMNOPQR".into(),
        url: format!("https://{LOGIN_HOST}/codex/device"),
        instructions: "Enter code: ABCD-EFGH".into(),
        mode: "auto".into(),
        paste: false,
        time: caelum_protocol::VmChatGptLoginTime {
            created: 1,
            expires: u64::MAX,
        },
    };
    let phase = if failed {
        Phase::Failed("ChatGPT sign-in was denied.".into())
    } else {
        Phase::Pending
    };
    let now = Instant::now();
    l.remote.login.sessions.insert(
        id.into(),
        Session {
            project,
            started: now,
            next_poll: now + POLL_EVERY,
            attempt: Some(attempt),
            phase,
            request: None,
        },
    );
    l.remote.login.open = Some(id.into());
    l.panels.set_overlay(Some(Screen::VmLogin));
}

pub(crate) fn setup_button(s: &Workspace, k: &Kit, id: &str) -> El {
    let status = crate::live::live(s)
        .remote
        .login
        .sessions
        .get(id)
        .map(|session| session.phase.clone());
    let label = match status {
        Some(Phase::Starting) | Some(Phase::Pending) => "ChatGPT sign-in…",
        Some(Phase::Complete) => "Reconnect ChatGPT…",
        Some(Phase::Failed(_) | Phase::Expired) => "Retry ChatGPT sign-in…",
        None => "Sign in on VM…",
    };
    let id = id.to_owned();
    ui::Button::new(label)
        .variant(ButtonVariant::GhostMuted)
        .on_press(move |s: &mut Workspace| open_for(s, &id))
        .build(k)
        .key("runner-chatgpt-login")
}

pub(crate) fn settings_control(s: &Workspace, k: &Kit, id: &str) -> El {
    let live = crate::live::live(s);
    let session = live.remote.login.sessions.get(id);
    let enabled = live.app.can_open_vm_session(id);
    let (status, label) = match session.map(|session| &session.phase) {
        Some(Phase::Starting | Phase::Pending) => ("Waiting for code", "Show sign-in"),
        Some(Phase::Complete) => ("Signed in on VM", "Sign in again"),
        Some(Phase::Failed(_)) => ("Sign-in failed", "Retry"),
        Some(Phase::Expired) => ("Code expired", "Retry"),
        None => ("", "Sign in or reconnect…"),
    };
    let id = id.to_owned();
    let mut control = row().gap(8.0).center_y();
    if !status.is_empty() {
        control = control.child(
            text(status)
                .font(k.ty.small)
                .color(
                    if matches!(session.map(|session| &session.phase), Some(Phase::Complete)) {
                        k.c.success.fg
                    } else {
                        k.c.text_muted
                    },
                )
                .truncate(),
        );
    }
    control.child(
        ui::Button::new(label)
            .variant(ButtonVariant::Outline)
            .disabled(!enabled)
            .on_press(move |s: &mut Workspace| open_for(s, &id))
            .build(k),
    )
}

fn device_code(instructions: &str) -> Option<&str> {
    let lower = instructions.to_ascii_lowercase();
    let start = lower.find("code:")? + "code:".len();
    let value = instructions[start..].trim();
    let code = value.split_whitespace().next()?;
    (!code.is_empty()).then_some(code)
}

fn safe_url(value: &str) -> bool {
    if value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some(rest) = value.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority == LOGIN_HOST || authority == "auth.openai.com:443"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_codes_come_from_the_instruction_text() {
        assert_eq!(device_code("Enter code: ABCD-EFGH"), Some("ABCD-EFGH"));
        assert_eq!(device_code("Enter code:  ABCD-EFGH\n"), Some("ABCD-EFGH"));
        assert_eq!(device_code("Complete authorization in your browser."), None);
    }

    #[test]
    fn only_the_chatgpt_authorization_host_is_opened() {
        assert!(safe_url("https://auth.openai.com/codex/device"));
        assert!(safe_url("https://auth.openai.com:443/codex/device"));
        assert!(!safe_url("http://auth.openai.com/codex/device"));
        assert!(!safe_url("https://auth.openai.com.evil.test/codex/device"));
        assert!(!safe_url("https://user@auth.openai.com/codex/device"));
        assert!(!safe_url("https://auth.openai.com/codex/device code"));
    }
}

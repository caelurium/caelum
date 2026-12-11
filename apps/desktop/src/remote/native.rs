//! Normal session slots share the desktop; only their checkout-owned commands cross SSH.
mod connections;
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::{
    application::{Provider, Scope},
    remote::{
        Checkout, Job, VmProvider,
        native::{SessionIntent, Status, checkout_id, lane, project_key},
    },
};
pub(crate) use connections::Connections;
use rune::{El, icon, row, text};
use rune_kit::{ButtonVariant, Kit};

enum Blocked {
    Removed,
    Account,
    Stopped,
    SshRemoved,
}

impl Blocked {
    fn reason(&self) -> &'static str {
        match self {
            Self::Removed => "VM checkout removed.",
            Self::Account => "Connect the Boat account that owns this session in Settings.",
            Self::Stopped => "VM stopped. Your draft is saved.",
            Self::SshRemoved => "Saved SSH machine removed.",
        }
    }
}

pub(super) fn is_personal(c: &Checkout) -> bool {
    c.ssh_machine_id().is_some()
}

/// The last explicitly selected provider for a personal checkout. This must not
/// use `opencode_runner`: that only records whether the OpenCode lane is eligible.
pub(super) fn personal_provider(app: &caelum_core::application::Workspace, id: &str) -> Provider {
    match app.personal_provider(id) {
        Some(VmProvider::OpenCode) => Provider::OpenCode,
        _ => Provider::Codex,
    }
}

pub(super) fn personal_lane(app: &caelum_core::application::Workspace, id: &str) -> Option<String> {
    if !app.remote.saved.checkouts.get(id).is_some_and(is_personal) {
        return None;
    }
    Some(match personal_provider(app, id) {
        Provider::OpenCode => format!("{id}/opencode"),
        _ => id.to_owned(),
    })
}

fn personal(app: &caelum_core::application::Workspace, id: &str) -> bool {
    app.remote.saved.checkouts.get(id).is_some_and(is_personal)
}

fn can_open(app: &caelum_core::application::Workspace, id: &str) -> bool {
    let Some(c) = app.remote.saved.checkouts.get(id) else {
        return false;
    };
    if is_personal(c) {
        c.root.is_some()
            && !matches!(app.remote.jobs.get(id), Some(Job::Deleting(_)))
            && app
                .remote
                .saved
                .ssh_machines
                .contains_key(c.ssh_machine_id().unwrap())
    } else {
        app.can_open_vm_session(id)
    }
}

fn unavailable(app: &caelum_core::application::Workspace, id: &str) -> Option<Blocked> {
    let Some(c) = app.remote.saved.checkouts.get(id) else {
        return Some(Blocked::Removed);
    };
    if let Some(machine) = c.ssh_machine_id() {
        if !app.remote.saved.ssh_machines.contains_key(machine) {
            return Some(Blocked::SshRemoved);
        }
        return None;
    }
    if matches!(
        app.remote.connection,
        caelum_core::remote::Connection::SignedOut
    ) || app
        .remote
        .inventory
        .as_ref()
        .is_some_and(|i| i.account != c.source.account)
    {
        return Some(Blocked::Account);
    }
    if c.machine()
        .is_some_and(|m| matches!(m.state.as_str(), "stopped" | "archived" | "archiving"))
    {
        return Some(Blocked::Stopped);
    }
    None
}

pub(crate) fn selected(l: &Live) -> Option<&str> {
    checkout_id(l.app.active_project.as_deref()?)
}

pub(crate) fn ready(l: &Live) -> bool {
    let project = if l.panels.screen == Screen::Home {
        l.app.home.draft.project.as_deref()
    } else {
        if l.app
            .selected
            .is_some_and(|i| !l.app.sessions[i].scope.provider_available())
        {
            return false;
        }
        l.app.active_project.as_deref()
    };
    project.is_none_or(|p| project_ready(l, p))
}

pub(crate) fn project_ready(l: &Live, project: &str) -> bool {
    checkout_id(project).is_none_or(|id| {
        unavailable(&l.app, id).is_none()
            && (!caelum_core::remote::native::runner_project(project)
                || l.app.remote.saved.checkouts[id].opencode_runner)
            && !matches!(l.app.remote.jobs.get(id), Some(Job::Deleting(_)))
            && can_open(&l.app, id)
            && !matches!(
                l.native.status(lane(project).unwrap_or(id)),
                Some(Status::Disconnected(_))
            )
    })
}

fn finish_open(l: &mut Live, checkout: &str, id: &str) -> bool {
    l.panels.clear_routes();
    if l.fixture && l.native.status(id).is_none() {
        l.native.fixture(
            id,
            l.app.remote.saved.checkouts[checkout]
                .native_target()
                .unwrap(),
            false,
        );
    }
    l.reveal_new_session();
    l.panels.screen = Screen::Conversation;
    l.panels.set_overlay(None);
    l.panels.archived = false;
    l.session_menu = None;
    l.sync_editors();
    l.focus();
    l.schedule();
    true
}

pub(crate) fn open(l: &mut Live, id: &str, intent: SessionIntent) -> bool {
    let checkout = id.split('/').next().unwrap_or(id);
    if personal(&l.app, checkout) {
        return open_personal(l, id, intent);
    }
    let (checkout, opened) = if let Some(machine) = id.strip_suffix("/opencode") {
        (machine, l.app.open_runner_lead(machine, intent))
    } else {
        (id, l.app.open_vm_session(id, intent))
    };
    if opened.is_none() {
        return false;
    }
    finish_open(l, checkout, id)
}

/// Open a normal native session on a saved personal checkout. The machine is
/// not contacted here; the connection starts when the screen polls.
fn open_personal(l: &mut Live, id: &str, intent: SessionIntent) -> bool {
    let checkout = id.split('/').next().unwrap_or(id);
    if !personal(&l.app, checkout) {
        return false;
    }
    let provider = if id.ends_with("/opencode") {
        if let Some(c) = l.app.remote.saved.checkouts.get_mut(checkout) {
            c.opencode_runner = true;
        }
        Provider::OpenCode
    } else {
        Provider::Codex
    };
    if intent == SessionIntent::Reopen
        && let Some(index) = l.app.personal_session(
            checkout,
            match provider {
                Provider::OpenCode => VmProvider::OpenCode,
                _ => VmProvider::Codex,
            },
        )
    {
        l.app.select(index);
        return finish_open(l, checkout, id);
    }
    let opened = if provider == Provider::OpenCode {
        l.app.open_runner_lead(checkout, intent)
    } else {
        l.app.open_vm_session(checkout, intent)
    };
    let opened = opened.or_else(|| {
        let project = project_key(id);
        if intent == SessionIntent::Reopen
            && let Some(index) = l.app.sessions.iter().rposition(|s| {
                s.scope.project == project
                    && s.scope.provider == provider
                    && !s.archived()
                    && !s.forgotten()
            })
        {
            l.app.select(index);
            return Some(index);
        }
        Some(l.app.project_draft(Scope { project, provider }))
    });
    let Some(_) = opened else {
        return false;
    };
    finish_open(l, checkout, id)
}

/// Used by the saved-machine form to open the checkout it just registered.
pub(crate) fn open_ssh_checkout(
    s: &mut Workspace,
    checkout_id: &str,
    provider: Provider,
    intent: SessionIntent,
) -> bool {
    let l = live_mut(s);
    let Some(c) = l.app.remote.saved.checkouts.get_mut(checkout_id) else {
        return false;
    };
    if !is_personal(c) {
        return false;
    }
    let vm = match provider {
        Provider::Codex => VmProvider::Codex,
        Provider::OpenCode => VmProvider::OpenCode,
        Provider::Antigravity => return false,
    };
    if c.thread.is_blank() {
        c.thread.provider = vm;
    }
    let lane = if provider == Provider::OpenCode {
        c.opencode_runner = true;
        format!("{checkout_id}/opencode")
    } else {
        checkout_id.to_owned()
    };
    open_personal(l, &lane, intent)
}

pub(crate) fn poll(l: &mut Live) -> bool {
    if let Some(project) = l.app.active_project.as_deref()
        && let (Some(id), Some(key)) = (checkout_id(project), lane(project))
        && l.native.status(key).is_none()
        && can_open(&l.app, id)
        && unavailable(&l.app, id).is_none()
        && l.app
            .remote
            .saved
            .checkouts
            .get(id)
            .is_some_and(|c| key == id || c.opencode_runner)
        && let Some(wake) = l.waker()
    {
        l.native.ensure(&l.app, key, wake);
    }
    let mut changed = false;
    for (key, notice) in l.native.drain(&l.app) {
        let project = caelum_core::remote::native::project_key(&key);
        let id = checkout_id(&project).unwrap();
        match notice {
            caelum_core::remote::native::Notice::Event(mut e) => {
                l.app.merge_broker_event(Some(&project), &mut e);
                changed |= l.apply_events([*e]);
            }
            caelum_core::remote::native::Notice::Status(status) => {
                match status {
                    Status::Connected => l.app.native_connected(&project),
                    Status::Disconnected(_) => {
                        let retired = l.app.native_connection_lost(&project);
                        l.apply_events(retired);
                        if !personal(&l.app, id)
                            && unavailable(&l.app, id).is_none()
                            && !l.app.remote.jobs.contains_key(id)
                            && l.app.can_open_vm_session(id)
                        {
                            l.app.refresh_remote(id);
                        }
                    }
                    Status::Connecting => {}
                }
                changed = true;
            }
        }
    }
    changed
}

pub(crate) fn banner(s: &Workspace, k: &Kit) -> Option<El> {
    let l = live(s);
    if l.panels.screen != Screen::Conversation {
        return None;
    }
    let id = selected(l)?;
    let checkout = l.app.remote.saved.checkouts.get(id)?;
    let job = l.app.remote.jobs.get(id);
    enum Action {
        Resume,
        Refresh,
        Reconnect,
        NewCodex,
    }
    let personal = is_personal(checkout);
    let stopped = !personal
        && checkout
            .machine()
            .is_some_and(|m| matches!(m.state.as_str(), "stopped" | "archived"));
    let key = lane(l.app.active_project.as_deref()?)?.to_owned();
    let (message, action, warning) = match (unavailable(&l.app, id), job, l.native.status(&key)) {
        (_, Some(Job::Deleting(_)), _) if personal => ("Removing machine…", None, true),
        (_, Some(Job::Deleting(_)), _) => ("Deleting VM on Boat…", None, true),
        (Some(block), _, _) => (
            block.reason(),
            (stopped && matches!(block, Blocked::Stopped)).then_some(Action::Resume),
            true,
        ),
        _ if l
            .app
            .selected
            .is_some_and(|i| !l.app.sessions[i].scope.provider_available()) =>
        {
            (
                if personal {
                    "OpenCode is unavailable for native sessions. Your draft is saved."
                } else {
                    "OpenCode is unavailable for native VM sessions. Your draft is saved."
                },
                can_open(&l.app, id).then_some(Action::NewCodex),
                true,
            )
        }
        (_, _, Some(Status::Connected)) => return None,
        (_, _, Some(Status::Disconnected(e))) => (e.as_str(), Some(Action::Reconnect), true),
        (_, Some(Job::Failed(e)), _) if personal => (e.as_str(), Some(Action::Reconnect), true),
        (_, Some(Job::Failed(e)), _) => (e.as_str(), Some(Action::Refresh), true),
        _ if !can_open(&l.app, id) => (
            if personal {
                "SSH checkout needs a folder."
            } else {
                "Preparing VM checkout…"
            },
            (!personal && job.is_none()).then_some(Action::Refresh),
            personal,
        ),
        _ => (
            if personal {
                "Connecting over SSH…"
            } else {
                "Connecting to VM…"
            },
            None,
            false,
        ),
    };
    let title = format!("{} · {message}", checkout.title());
    let id = id.to_owned();
    Some(
        row()
            .w_full()
            .min_h(34.)
            .mx(12.)
            .mt(6.)
            .px(10.)
            .py(6.)
            .gap(8.)
            .radius(8.)
            .fill(if warning {
                k.alpha(k.c.warning.fg, 0.10)
            } else {
                k.c.layer_01
            })
            .border(
                1.0,
                if warning {
                    k.alpha(k.c.warning.fg, 0.25)
                } else {
                    k.c.border_base
                },
            )
            .center_y()
            .key("native-workspace-status")
            .role("status")
            .label(&title)
            .child(icon(&ui::SERVER, 13.).color(if warning {
                k.c.warning.fg
            } else {
                k.c.icon_muted
            }))
            .child(
                text(title)
                    .font(k.ty.small_medium)
                    .color(if warning {
                        k.c.text_base
                    } else {
                        k.c.text_muted
                    })
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            )
            .children(action.map(|action| {
                let (label, button_key) = match action {
                    Action::Resume => ("Resume VM", "resume-inline-vm"),
                    Action::Refresh => ("Refresh checkout", "refresh-inline-vm"),
                    Action::Reconnect => ("Reconnect", "native-workspace-reconnect"),
                    Action::NewCodex => ("New Codex session", "native-new-codex"),
                };
                ui::Button::new(label)
                    .variant(if warning {
                        ButtonVariant::Neutral
                    } else {
                        ButtonVariant::GhostMuted
                    })
                    .disabled(matches!(action, Action::Resume) && matches!(job, Some(Job::Busy(_))))
                    .on_press(move |s: &mut Workspace| match action {
                        Action::Reconnect => live_mut(s).native.retry(&key),
                        Action::Refresh => live_mut(s).app.refresh_remote(&id),
                        Action::Resume => live_mut(s).app.power_remote(&id, true),
                        Action::NewCodex => super::new_session(s, &id),
                    })
                    .build(k)
                    .key(button_key)
            })),
    )
}

pub(super) fn scene(s: &mut Workspace, offline: bool) {
    super::scene::scene(s, "remote");
    let l = live_mut(s);
    let id = "checkout-example";
    open(l, id, SessionIntent::New);
    let i = l.app.selected.unwrap();
    l.app.sessions[i].remote_id = Some("codex-thread-example".into());
    l.app.sessions[i].title = "Review the VM checkout".into();
    l.app.sessions[i].draft = "Check the tests for this change.".into();
    l.drafts[i].replace_text(&l.app.sessions[i].draft);
    l.app.sessions[i].conversation.history(Provider::Codex, &[serde_json::json!({
        "id":"turn-example","status":"completed","items":[
            {"type":"userMessage","id":"user-example","content":[{"type":"text","text":"Which branch is checked out on the VM?"}]},
            {"type":"agentMessage","id":"assistant-example","text":"The VM is on `feat/remote-checkout`. The changes are in `src/server.rs`."}
        ]
    })],false);
    l.native.fixture(
        id,
        l.app.remote.saved.checkouts[id].native_target().unwrap(),
        offline,
    );
    if offline {
        let events = l
            .app
            .native_connection_lost(&l.app.sessions[i].scope.project.clone());
        l.apply_events(events);
    }
}

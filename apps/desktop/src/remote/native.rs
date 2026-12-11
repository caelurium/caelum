//! Normal session slots share the desktop; only their checkout-owned commands cross SSH.
mod connections;
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::{
    application::Provider,
    remote::{
        Job,
        native::{SessionIntent, Status, checkout_id, lane},
    },
};
pub(crate) use connections::Connections;
use rune::{El, icon, row, text};
use rune_kit::{ButtonVariant, Kit};

enum Blocked {
    Removed,
    Account,
    Stopped,
}

impl Blocked {
    fn reason(&self) -> &'static str {
        match self {
            Self::Removed => "VM checkout removed.",
            Self::Account => "Connect the Boat account that owns this session in Settings.",
            Self::Stopped => "VM stopped. Your draft is saved.",
        }
    }
}

fn unavailable(app: &caelum_core::application::Workspace, id: &str) -> Option<Blocked> {
    let Some(c) = app.remote.saved.checkouts.get(id) else {
        return Some(Blocked::Removed);
    };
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
            && l.app.can_open_vm_session(id)
            && !matches!(
                l.native.status(lane(project).unwrap_or(id)),
                Some(Status::Disconnected(_))
            )
    })
}

pub(crate) fn open(l: &mut Live, id: &str, intent: SessionIntent) -> bool {
    open_for(l, id, intent, None)
}

/// Whether the displayed provider can start a native thread on this checkout. A new-thread
/// action must not let core fall back to another provider underneath the user.
pub(crate) fn supports(project: &str, provider: Provider) -> bool {
    crate::remote::native::lane(project).is_none()
        || caelum_core::application::Scope {
            project: project.into(),
            provider,
        }
        .provider_available()
}

/// Open a native VM editor with the provider the displayed conversation actually uses. The
/// runner lane stays OpenCode; other lanes fall back to their available provider in core.
pub(crate) fn open_for(
    l: &mut Live,
    id: &str,
    intent: SessionIntent,
    provider: Option<Provider>,
) -> bool {
    let (checkout, opened) = if let Some(machine) = id.strip_suffix("/opencode") {
        (machine, l.app.open_runner_lead(machine, intent))
    } else {
        (
            id,
            l.app
                .open_vm_session_for(id, provider.unwrap_or(Provider::Codex), intent),
        )
    };
    if opened.is_none() {
        return false;
    }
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

pub(crate) fn poll(l: &mut Live) -> bool {
    // Home's destination and the remote screen's selected checkout can own a
    // terminal without `active_project` pointing at them. `navigation_path`
    // already resolves Home; Remote falls back to its selection.
    let context = crate::checkouts::navigation_path(l)
        .map(str::to_owned)
        .or_else(|| {
            (l.panels.screen == Screen::Remote)
                .then(|| {
                    l.app
                        .remote
                        .saved
                        .selected
                        .as_deref()
                        .map(caelum_core::remote::native::project_key)
                })
                .flatten()
        });
    if let Some(project) = context.as_deref()
        && let (Some(id), Some(key)) = (checkout_id(project), lane(project))
        && l.native.status(key).is_none()
        && l.app.can_open_vm_session(id)
        && unavailable(&l.app, id).is_none()
        && let Some(target) = l
            .app
            .remote
            .saved
            .checkouts
            .get(id)
            .filter(|c| key == id || c.opencode_runner)
            .and_then(|c| c.native_target())
        && let Some(wake) = l.waker()
    {
        l.native.ensure(key, target, wake);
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
                        if unavailable(&l.app, id).is_none()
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
    let stopped = checkout
        .machine()
        .is_some_and(|m| matches!(m.state.as_str(), "stopped" | "archived"));
    let key = lane(l.app.active_project.as_deref()?)?.to_owned();
    let (message, action, warning) = match (unavailable(&l.app, id), job, l.native.status(&key)) {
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
                "OpenCode is unavailable for native VM sessions. Your draft is saved.",
                l.app.can_open_vm_session(id).then_some(Action::NewCodex),
                true,
            )
        }
        (_, _, Some(Status::Connected)) => return None,
        (_, _, Some(Status::Disconnected(e))) => (e.as_str(), Some(Action::Reconnect), true),
        (_, Some(Job::Failed(e)), _) => (e.as_str(), Some(Action::Refresh), true),
        _ if !l.app.can_open_vm_session(id) => (
            "Preparing VM checkout…",
            job.is_none().then_some(Action::Refresh),
            false,
        ),
        _ => ("Connecting to VM…", None, false),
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

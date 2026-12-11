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

fn unavailable(app: &caelum_core::application::Workspace, id: &str) -> Option<Blocked> {
    let Some(c) = app.remote.saved.checkouts.get(id) else {
        return Some(Blocked::Removed);
    };
    if let Some(machine) = c.ssh_machine_id() {
        return (!app.remote.saved.ssh_machines.contains_key(machine))
            .then_some(Blocked::SshRemoved);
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

pub(super) fn is_personal(app: &caelum_core::application::Workspace, id: &str) -> bool {
    app.remote
        .saved
        .checkouts
        .get(id)
        .is_some_and(|c| c.ssh_machine_id().is_some())
}

/// The last explicitly selected provider for a personal checkout. This must not
/// use `opencode_runner`: that only records whether the OpenCode lane is eligible.
pub(super) fn personal_provider(app: &caelum_core::application::Workspace, id: &str) -> Provider {
    match app.personal_provider(id) {
        Some(caelum_core::remote::VmProvider::OpenCode) => Provider::OpenCode,
        _ => Provider::Codex,
    }
}

pub(super) fn personal_lane(app: &caelum_core::application::Workspace, id: &str) -> Option<String> {
    if !is_personal(app, id) {
        return None;
    }
    Some(match personal_provider(app, id) {
        Provider::OpenCode => format!("{id}/opencode"),
        _ => id.to_owned(),
    })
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
/// Open an explicit Codex or OpenCode session on a saved personal checkout.
pub(crate) fn open_ssh_checkout(
    s: &mut Workspace,
    checkout_id: &str,
    provider: Provider,
    intent: SessionIntent,
) -> bool {
    let l = live_mut(s);
    if !is_personal(&l.app, checkout_id) {
        return false;
    }
    let (provider, lane) = match provider {
        Provider::Codex => (Provider::Codex, checkout_id.to_owned()),
        Provider::OpenCode => {
            if let Some(checkout) = l.app.remote.saved.checkouts.get_mut(checkout_id) {
                checkout.opencode_runner = true;
            }
            (Provider::OpenCode, format!("{checkout_id}/opencode"))
        }
        Provider::Antigravity => return false,
    };
    open_for(l, &lane, intent, Some(provider))
}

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
    open_for_thread(l, id, intent, provider, None).is_some()
}

/// Opens the native editor and returns its session slot. `displayed` is the focused composer,
/// which may be the secondary split pane rather than the hidden primary selection.
pub(crate) fn open_for_thread(
    l: &mut Live,
    id: &str,
    intent: SessionIntent,
    provider: Option<Provider>,
    displayed: Option<usize>,
) -> Option<usize> {
    let checkout = id.split('/').next().unwrap_or(id);
    let personal = is_personal(&l.app, checkout);
    let provider = if id.ends_with("/opencode") {
        Some(Provider::OpenCode)
    } else if personal {
        Some(provider.unwrap_or_else(|| personal_provider(&l.app, checkout)))
    } else {
        provider
    };
    let lane = if personal {
        match provider.unwrap_or(Provider::Codex) {
            Provider::OpenCode => format!("{checkout}/opencode"),
            _ => checkout.to_owned(),
        }
    } else {
        id.to_owned()
    };
    let remembered = if personal && intent == SessionIntent::Reopen {
        let vm = match provider.unwrap_or(Provider::Codex) {
            Provider::OpenCode => caelum_core::remote::VmProvider::OpenCode,
            _ => caelum_core::remote::VmProvider::Codex,
        };
        if let Some(index) = l.app.personal_session(checkout, vm) {
            l.app.select(index);
            Some(index)
        } else {
            None
        }
    } else {
        None
    };
    let index = if let Some(index) = remembered {
        index
    } else if lane.ends_with("/opencode") {
        l.app.open_runner_lead_for(checkout, intent, displayed)?
    } else {
        l.app.open_vm_session_for_thread(
            checkout,
            provider.unwrap_or(Provider::Codex),
            intent,
            displayed,
        )?
    };
    l.panels.clear_routes();
    if l.fixture && l.native.status(&lane).is_none() {
        l.native.fixture(
            &lane,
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
    crate::context::close_live(l);
    l.sync_editors();
    l.focus();
    l.schedule();
    Some(index)
}

/// Home's destination, the remote screen's selection and a focused Boat split
/// can own the session lane without `active_project` pointing at them.
fn session_project(l: &Live) -> Option<String> {
    crate::checkouts::navigation_path(l)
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
        })
}

/// The Terminal dock keeps its selected screen after Hide, so its owner may be
/// added only while the actual inspector is open and the route/modal guards pass.
fn terminal_project(l: &Live, inspector_open: bool) -> Option<String> {
    if !inspector_open || !crate::panels::terminal_panel_visible(l) {
        return None;
    }
    crate::panels::terminal_owner(l)
}

/// Both the session lane and the Terminal's owner come through the same
/// authenticated-checkout gate; local or missing projects never start SSH.
fn ensure_target<'a>(
    l: &Live,
    project: &'a str,
) -> Option<(&'a str, caelum_core::remote::native::NativeTarget)> {
    let id = checkout_id(project)?;
    let key = lane(project)?;
    if l.native.status(key).is_some()
        || !l.app.can_open_vm_session(id)
        || unavailable(&l.app, id).is_some()
    {
        return None;
    }
    let target = l
        .app
        .remote
        .saved
        .checkouts
        .get(id)
        .filter(|c| key == id || c.opencode_runner)
        .and_then(|c| c.native_target())?;
    Some((key, target))
}

fn ensure_lane(l: &mut Live, project: &str) {
    if ensure_target(l, project).is_none() {
        return;
    }
    let Some(id) = lane(project) else {
        return;
    };
    let Some(wake) = l.waker() else {
        return;
    };
    l.native.ensure(&l.app, id, wake);
}

/// Workspace-level hook: the Terminal adds a lane only while its inspector is
/// open. The session lane stays owned by `poll`.
pub(crate) fn ensure_terminal(l: &mut Live, inspector_open: bool) {
    if let Some(project) = terminal_project(l, inspector_open) {
        ensure_lane(l, &project);
    }
}

pub(crate) fn poll(l: &mut Live) -> bool {
    if let Some(project) = session_project(l) {
        ensure_lane(l, &project);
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
                        if !is_personal(&l.app, id)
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
    let personal = checkout.ssh_machine_id().is_some();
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
                    "OpenCode is unavailable for this SSH machine. Your draft is saved."
                } else {
                    "OpenCode is unavailable for native VM sessions. Your draft is saved."
                },
                l.app.can_open_vm_session(id).then_some(Action::NewCodex),
                true,
            )
        }
        (_, _, Some(Status::Connected)) => return None,
        (_, _, Some(Status::Disconnected(e))) => (e.as_str(), Some(Action::Reconnect), true),
        (_, Some(Job::Failed(e)), _) if personal => (e.as_str(), Some(Action::Reconnect), true),
        (_, Some(Job::Failed(e)), _) => (e.as_str(), Some(Action::Refresh), true),
        _ if !l.app.can_open_vm_session(id) => (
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        live::live_mut,
        split::{ActivePane, SecondaryPane},
    };
    use caelum_core::application::{Provider, Scope};

    fn workspace(scene: &str) -> Workspace {
        let mut state = crate::evaluation::design();
        crate::remote::scene(&mut state, scene);
        state
    }

    fn owner(l: &Live) -> Option<String> {
        crate::panels::terminal_owner(l)
    }

    #[test]
    fn runner_only_connection_keeps_its_session_lane_and_adds_the_base_terminal_lane() {
        let mut state = workspace("remote-runner");
        state.inspector.set_open(true);
        let open = state.inspector.is_open();
        let l = live_mut(&mut state);
        l.app.active_project = Some("boat://checkout/checkout-example/opencode".into());
        l.panels.screen = Screen::Files;
        l.panels.inspector = Screen::Files;

        assert_eq!(
            owner(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(
            session_project(l).as_deref(),
            Some("boat://checkout/checkout-example/opencode")
        );
        assert_eq!(terminal_project(l, open), None);
        assert_eq!(
            ensure_target(l, "boat://checkout/checkout-example/opencode").map(|(key, _)| key),
            Some("checkout-example/opencode")
        );

        l.panels.inspector = Screen::Terminal;
        assert_eq!(
            terminal_project(l, open).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(
            ensure_target(l, "boat://checkout/checkout-example").map(|(key, _)| key),
            Some("checkout-example")
        );
    }

    #[test]
    fn selected_boat_checkout_ensures_its_terminal_lane_over_a_stale_local_project() {
        let mut state = workspace("remote-runner");
        state.inspector.set_open(true);
        let open = state.inspector.is_open();
        let l = live_mut(&mut state);
        l.app.active_project = Some("/projects/caelum".into());
        l.panels.screen = Screen::Remote;
        l.panels.inspector = Screen::Files;

        assert_eq!(
            owner(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(session_project(l).as_deref(), Some("/projects/caelum"));
        assert_eq!(terminal_project(l, open), None);
        assert!(ensure_target(l, "/projects/caelum").is_none());

        l.panels.inspector = Screen::Terminal;
        assert_eq!(
            terminal_project(l, open).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(
            ensure_target(l, "boat://checkout/checkout-example").map(|(key, _)| key),
            Some("checkout-example")
        );
    }

    #[test]
    fn focused_boat_split_ensures_its_terminal_lane_over_a_stale_local_project() {
        let mut state = workspace("remote-runner");
        state.inspector.set_open(true);
        let open = state.inspector.is_open();
        let l = live_mut(&mut state);
        l.app.select(0);
        let primary = l.app.selected.unwrap();
        l.app.active_project = Some("/projects/caelum".into());
        let secondary = l.app.new_session(Scope {
            project: "boat://checkout/checkout-example".into(),
            provider: Provider::Codex,
        });
        l.app.select(primary);
        l.split.deck = vec![SecondaryPane::Session(secondary)];
        l.split.active = ActivePane::Secondary;
        l.panels.screen = Screen::Conversation;
        l.panels.inspector = Screen::Files;

        assert_eq!(
            owner(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(session_project(l).as_deref(), Some("/projects/caelum"));
        assert_eq!(terminal_project(l, open), None);
        assert!(ensure_target(l, "/projects/caelum").is_none());

        l.panels.inspector = Screen::Terminal;
        assert_eq!(
            terminal_project(l, open).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(
            ensure_target(l, "boat://checkout/checkout-example").map(|(key, _)| key),
            Some("checkout-example")
        );
    }

    #[test]
    fn hiding_the_terminal_dock_keeps_its_selection_but_stops_ensuring_its_lane() {
        let mut state = workspace("remote-runner");
        state.inspector.set_open(true);
        {
            let open = state.inspector.is_open();
            let l = live_mut(&mut state);
            l.app.active_project = Some("boat://checkout/checkout-example".into());
            l.panels.screen = Screen::Files;
            l.panels.inspector = Screen::Terminal;
            assert_eq!(
                terminal_project(l, open).as_deref(),
                Some("boat://checkout/checkout-example")
            );
        }

        state.inspector.set_open(false);
        let open = state.inspector.is_open();
        let l = live_mut(&mut state);
        assert_eq!(l.panels.inspector, Screen::Terminal);
        assert_eq!(terminal_project(l, open), None);
    }
}

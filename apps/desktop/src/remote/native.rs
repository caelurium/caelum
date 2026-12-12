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
    if c.is_personal(id) {
        let saved = c
            .ssh_machine_id()
            .is_some_and(|machine| app.remote.saved.ssh_machines.contains_key(machine));
        return (!saved).then_some(Blocked::SshRemoved);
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

/// The last explicitly selected provider for a personal checkout. This must not
/// use `opencode_runner`: that only records whether the OpenCode lane is eligible.
pub(crate) fn personal_provider(app: &caelum_core::application::Workspace, id: &str) -> Provider {
    match app.personal_provider(id) {
        Some(caelum_core::remote::VmProvider::OpenCode) => Provider::OpenCode,
        _ => Provider::Codex,
    }
}

pub(super) fn personal_lane(
    app: &caelum_core::application::Workspace,
    id: &str,
    provider: Option<Provider>,
) -> String {
    match provider.unwrap_or_else(|| personal_provider(app, id)) {
        Provider::OpenCode => format!("{id}/opencode"),
        _ => id.to_owned(),
    }
}

pub(crate) fn selected(l: &Live) -> Option<&str> {
    checkout_id(l.app.active_project.as_deref()?)
}

pub(crate) fn ready(l: &Live) -> bool {
    if l.remote.ssh_switch.is_some() {
        return false;
    }
    if let Some(i) = crate::split::composer_target(l) {
        let scope = &l.app.sessions[i].scope;
        return scope.provider_available() && project_ready(l, &scope.project);
    }
    crate::checkouts::navigation_path(l).is_none_or(|p| project_ready(l, p))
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

/// Unlike draft submissions, Git changes aren't queued while SSH connects.
pub(crate) fn git_ready(l: &Live, project: &str) -> bool {
    lane(project).is_none_or(|key| {
        project_ready(l, project) && matches!(l.native.status(key), Some(Status::Connected))
    })
}

pub(crate) fn open(l: &mut Live, id: &str, intent: SessionIntent) -> bool {
    open_for(l, id, intent, None)
}

/// Open an explicit Codex or OpenCode session on a saved personal checkout.
pub(crate) fn open_ssh_checkout(
    l: &mut Live,
    checkout_id: &str,
    provider: Provider,
    intent: SessionIntent,
) -> bool {
    if !l.app.personal_checkout(checkout_id)
        || !matches!(provider, Provider::Codex | Provider::OpenCode)
    {
        return false;
    }
    open_for(l, checkout_id, intent, Some(provider))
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
    let personal = l.app.personal_checkout(checkout);
    let provider = if id.ends_with("/opencode") {
        Some(Provider::OpenCode)
    } else if personal {
        Some(provider.unwrap_or_else(|| personal_provider(&l.app, checkout)))
    } else {
        provider
    };
    let lane = if personal {
        personal_lane(&l.app, checkout, provider)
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
    l.focus_session(index);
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

/// The Terminal pane keeps its selected checkout after Hide, so its owner may
/// be added only while the pane is actually visible and the route/modal guards pass.
fn terminal_project(l: &Live) -> Option<String> {
    if !crate::panels::terminal_panel_visible(l) {
        return None;
    }
    crate::panels::terminal_owner(l)
}

/// Both the session lane and the Terminal's owner come through the same
/// authenticated-checkout gate; local or missing projects never start SSH.
fn lane_to_connect<'a>(l: &Live, project: &'a str) -> Option<&'a str> {
    let id = checkout_id(project)?;
    let key = lane(project)?;
    if l.native.status(key).is_some()
        || !l.app.can_open_vm_session(id)
        || unavailable(&l.app, id).is_some()
    {
        return None;
    }
    (key == id || l.app.remote.saved.checkouts.get(id)?.opencode_runner).then_some(key)
}

fn ensure_lane(l: &mut Live, project: &str) {
    let Some(id) = lane_to_connect(l, project) else {
        return;
    };
    let Some(wake) = l.waker() else {
        return;
    };
    l.native.ensure(&l.app, id, wake);
}

/// Workspace-level hook: the Terminal adds a lane only while its pane is
/// visible. The session lane stays owned by `poll`.
pub(crate) fn ensure_terminal(l: &mut Live) {
    if let Some(project) = terminal_project(l) {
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
                        if !l.app.personal_checkout(id)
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
    let project = match l.panels.screen {
        Screen::Conversation => {
            &l.app.sessions[crate::split::composer_target(l)?]
                .scope
                .project
        }
        Screen::Home if !l.base_obscured() => l.app.home.draft.project.as_deref()?,
        _ => return None,
    };
    let id = checkout_id(project)?;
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
    let key = lane(project)?.to_owned();
    let (message, action, warning) = match (unavailable(&l.app, id), job, l.native.status(&key)) {
        (_, Some(Job::Deleting(_)), _) if personal => ("Removing machine…", None, true),
        (_, Some(Job::Deleting(_)), _) => ("Deleting VM on Boat…", None, true),
        (Some(block), _, _) => (
            block.reason(),
            (stopped && matches!(block, Blocked::Stopped)).then_some(Action::Resume),
            true,
        ),
        _ if l.panels.screen == Screen::Conversation
            && crate::split::composer_target(l)
                .or(l.app.selected)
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
    use caelum_core::{
        application::{Provider, Scope},
        remote::Connection,
    };

    fn workspace(scene: &str) -> Workspace {
        let mut state = crate::evaluation::design();
        crate::remote::scene(&mut state, scene);
        state
    }

    fn owner(l: &Live) -> Option<String> {
        crate::panels::terminal_owner(l)
    }

    fn show_terminal(l: &mut Live) {
        l.panels.terminal.show_for_test();
    }

    #[test]
    fn runner_only_connection_keeps_its_session_lane_and_adds_the_base_terminal_lane() {
        let mut state = workspace("remote-runner");
        let l = live_mut(&mut state);
        l.app.active_project = Some("boat://checkout/checkout-example/opencode".into());
        l.panels.screen = Screen::Files;

        assert_eq!(
            owner(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(
            session_project(l).as_deref(),
            Some("boat://checkout/checkout-example/opencode")
        );
        assert_eq!(terminal_project(l), None);
        assert_eq!(
            lane_to_connect(l, "boat://checkout/checkout-example/opencode"),
            Some("checkout-example/opencode")
        );

        show_terminal(l);
        assert_eq!(
            terminal_project(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(
            lane_to_connect(l, "boat://checkout/checkout-example"),
            Some("checkout-example")
        );
    }

    #[test]
    fn selected_boat_checkout_ensures_its_terminal_lane_over_a_stale_local_project() {
        let mut state = workspace("remote-runner");
        let l = live_mut(&mut state);
        l.app.active_project = Some("/projects/caelum".into());
        l.panels.screen = Screen::Remote;

        assert_eq!(
            owner(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(session_project(l).as_deref(), Some("/projects/caelum"));
        assert_eq!(terminal_project(l), None);
        assert!(lane_to_connect(l, "/projects/caelum").is_none());

        show_terminal(l);
        assert_eq!(
            terminal_project(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(
            lane_to_connect(l, "boat://checkout/checkout-example"),
            Some("checkout-example")
        );
    }

    #[test]
    fn focused_boat_split_ensures_its_terminal_lane_over_a_stale_local_project() {
        let mut state = workspace("remote-runner");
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

        assert_eq!(
            owner(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(session_project(l).as_deref(), Some("/projects/caelum"));
        assert_eq!(terminal_project(l), None);
        assert!(lane_to_connect(l, "/projects/caelum").is_none());

        show_terminal(l);
        assert_eq!(
            terminal_project(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(
            lane_to_connect(l, "boat://checkout/checkout-example"),
            Some("checkout-example")
        );
    }

    #[test]
    fn hiding_the_terminal_pane_keeps_its_selection_but_stops_ensuring_its_lane() {
        let mut state = workspace("remote-runner");
        {
            let l = live_mut(&mut state);
            l.app.active_project = Some("boat://checkout/checkout-example".into());
            l.panels.screen = Screen::Remote;
            show_terminal(l);
            assert_eq!(
                terminal_project(l).as_deref(),
                Some("boat://checkout/checkout-example")
            );
        }

        // Routes and overlays cover the pane; they must not keep a stale lane
        // ensure alive. Clearing them restores the same selected checkout.
        {
            let l = live_mut(&mut state);
            crate::panels::open_page(l, Screen::Settings);
            assert!(l.panels.route_id().is_some());
            assert_eq!(terminal_project(l), None);
            l.panels.clear_routes();
            l.panels.set_overlay(None);
            assert_eq!(
                terminal_project(l).as_deref(),
                Some("boat://checkout/checkout-example")
            );

            l.panels.set_overlay(Some(Screen::Fork));
            assert!(l.panels.modal().is_some());
            assert_eq!(terminal_project(l), None);
            l.panels.set_overlay(None);
            assert_eq!(
                terminal_project(l).as_deref(),
                Some("boat://checkout/checkout-example")
            );
        }

        // The pane's own hide action is the shortcut's toggle. The selected
        // checkout stays remembered, but no lane is ensured while hidden.
        crate::panels::toggle_terminal(&mut state, &mut rune::Tx::default());
        let l = live_mut(&mut state);
        assert!(!l.panels.terminal.is_open());
        assert_eq!(
            owner(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
        assert_eq!(terminal_project(l), None);

        show_terminal(l);
        assert_eq!(
            terminal_project(l).as_deref(),
            Some("boat://checkout/checkout-example")
        );
    }

    #[test]
    fn terminal_target_gate_rejects_signed_out_mismatched_and_disconnected_checkouts() {
        let mut state = workspace("remote-runner");
        let l = live_mut(&mut state);
        let project = "boat://checkout/checkout-example";
        l.app.active_project = Some(project.into());
        l.panels.screen = Screen::Remote;
        show_terminal(l);
        assert_eq!(terminal_project(l).as_deref(), Some(project));
        assert!(lane_to_connect(l, project).is_some());

        l.app.remote.inventory.as_mut().unwrap().account = "another-account".into();
        assert!(lane_to_connect(l, project).is_none());
        l.app.remote.inventory.as_mut().unwrap().account = "example-account".into();

        l.app.remote.connection = Connection::SignedOut;
        assert!(lane_to_connect(l, project).is_none());
        l.app.remote.connection = Connection::Idle;
        assert!(lane_to_connect(l, project).is_some());

        let target = l.app.remote.saved.checkouts["checkout-example"]
            .native_target()
            .unwrap();
        l.native.fixture("checkout-example", target, true);
        assert!(matches!(
            l.native.status("checkout-example"),
            Some(Status::Disconnected(_))
        ));
        assert!(lane_to_connect(l, project).is_none());
    }
}

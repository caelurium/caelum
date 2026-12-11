//! One explicit, cancellable default-checkout request for a personal host.
//! Nothing here runs until the user presses the blank-path primary action.
use super::browse::Surface;
use crate::{
    Workspace,
    live::{Live, live_mut},
};
use caelum_core::{application::Provider, remote::SshMachine};

#[cfg(not(test))]
use caelum_core::remote::native::{SshCheckoutRequest as Request, create_ssh_checkout as request};
#[cfg(test)]
use test_support::Request;

pub(super) struct Source {
    pub path: String,
    pub label: String,
}

#[derive(Default)]
pub(super) struct State {
    pending: Option<Pending>,
    pub(super) error: Option<String>,
}

struct Pending {
    request: Request,
    snapshot: Snapshot,
}

struct Snapshot {
    machine_id: String,
    machine: SshMachine,
    project: Option<String>,
    provider: Option<Provider>,
    surface: Surface,
}

impl State {
    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    fn start(&mut self, request: Request, snapshot: Snapshot) {
        self.pending = Some(Pending { request, snapshot });
        self.error = None;
    }

    pub(super) fn cancel(&mut self) {
        self.pending = None;
        self.error = None;
    }
}

pub(super) fn start(s: &mut Workspace, machine_id: &str) {
    let l = crate::live::live(s);
    let p = super::active(l);
    if p.create.pending()
        || p.browse.pending(machine_id)
        || !p.path.text.trim().is_empty()
        || p.view.machine_id() != Some(machine_id)
    {
        return;
    }
    let Some(machine) = l.app.remote.saved.ssh_machines.get(machine_id).cloned() else {
        return;
    };
    let Some(surface) = Surface::current(l) else {
        return;
    };
    let wake = l.waker();
    let project = p.source.as_ref().map(|source| source.path.clone());
    let snapshot = Snapshot {
        machine_id: machine_id.to_owned(),
        machine: machine.clone(),
        project: project.clone(),
        provider: p.provider,
        surface,
    };
    let create = &mut super::active_mut(live_mut(s)).create;
    match request(machine, project, move || {
        if let Some(wake) = wake {
            wake();
        }
    }) {
        Ok(request) => create.start(request, snapshot),
        Err(error) => create.error = Some(error),
    }
}

pub(super) fn cancel(s: &mut Workspace) {
    super::active_mut(live_mut(s)).create.cancel();
}

pub(super) fn poll(l: &mut Live) -> bool {
    let p = super::active(l);
    let Some(pending) = p.create.pending.as_ref() else {
        return false;
    };
    let snapshot = &pending.snapshot;
    let valid = Surface::current(l) == Some(snapshot.surface)
        && p.view.machine_id() == Some(snapshot.machine_id.as_str())
        && l.app.remote.saved.ssh_machines.get(&snapshot.machine_id) == Some(&snapshot.machine)
        && p.source.as_ref().map(|source| source.path.as_str()) == snapshot.project.as_deref()
        && p.path.text.trim().is_empty();
    if !valid {
        super::active_mut(l).create.cancel();
        return true;
    }
    let Some(result) = pending.request.try_recv() else {
        return false;
    };
    let snapshot = super::active_mut(l)
        .create
        .pending
        .take()
        .expect("completed request")
        .snapshot;
    if let Err(error) = result.and_then(|root| {
        super::activate_checkout_live(l, &snapshot.machine_id, &root, snapshot.provider)
    }) {
        super::active_mut(l).create.error = Some(error);
    }
    true
}

#[cfg(test)]
fn request(
    _: SshMachine,
    _: Option<String>,
    _: impl FnOnce() + Send + 'static,
) -> Result<Request, String> {
    Ok(Request(None))
}

#[cfg(test)]
mod test_support {
    #[derive(Default)]
    pub(super) struct Request(pub(super) Option<Result<String, String>>);

    impl Request {
        pub(super) fn try_recv(&self) -> Option<Result<String, String>> {
            self.0.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::active_mut;
    use super::*;
    use crate::{
        panels::Screen,
        settings::Page,
        tests::{advance, click, design_runtime, element, fill, reveal},
    };
    use caelum_core::application::{Attachment, Command, Provider, Scope};
    use rune::Runtime;

    fn runtime(scene: &str) -> Runtime<Workspace> {
        let mut rt = design_runtime("", (800., 620.));
        rt.update(|s, _| crate::remote::scene(s, scene));
        advance(&mut rt, 0.2);
        rt
    }

    fn host(rt: &Runtime<Workspace>, name: &str) -> String {
        crate::live::live(&rt.state)
            .app
            .remote
            .saved
            .ssh_machines
            .iter()
            .find(|(_, machine)| machine.name == name)
            .map(|(id, _)| id.clone())
            .unwrap_or_else(|| panic!("missing SSH machine {name}"))
    }

    fn checkout_count(rt: &Runtime<Workspace>) -> usize {
        crate::live::live(&rt.state)
            .app
            .remote
            .saved
            .checkouts
            .len()
    }

    fn deliver(rt: &mut Runtime<Workspace>, result: Result<String, String>) -> bool {
        let mut accepted = false;
        rt.update(|s, _| {
            let Some(pending) = active_mut(live_mut(s)).create.pending.as_mut() else {
                return;
            };
            let request = &mut pending.request;
            request.0 = Some(result);
            accepted = true;
        });
        advance(rt, 0.15);
        accepted
    }

    fn assert_visible(rt: &mut Runtime<Workspace>, key: &str) {
        reveal(rt, key);
        let e = element(rt, key);
        assert!(e.visible[3] >= e.rect[3] - 1.0, "{key}: {e:?}");
        assert!(e.visible[3] >= 24.0, "{key}: {e:?}");
    }

    fn assert_no_work(rt: &mut Runtime<Workspace>) {
        assert!(
            crate::live::live_mut(&mut rt.state)
                .app
                .commands()
                .iter()
                .all(|(_, command)| !matches!(command, Command::Start(..) | Command::Send(..))),
            "create must not send a prompt or start a session"
        );
    }

    #[test]
    fn blank_path_offers_one_primary_and_the_default_location() {
        let mut rt = runtime("ssh-machine-detail");
        assert!(
            crate::live::live(&rt.state)
                .remote
                .personal
                .path
                .text
                .is_empty()
        );
        for key in ["ssh-checkout-path", "ssh-browse", "ssh-create-checkout"] {
            assert_visible(&mut rt, key);
        }
        assert!(rt.find("ssh-open-checkout").is_none());
        let hint = element(&rt, "ssh-create-hint");
        assert!(
            hint.text
                .as_deref()
                .is_some_and(|text| text == "Default workspace"),
            "{hint:?}"
        );
    }

    #[test]
    fn only_the_project_composer_supplies_its_unavailable_worktree() {
        let mut rt = design_runtime("home", (800., 620.));
        let path = crate::live::live(&rt.state).app.projects[0].path.clone();
        let machine = {
            let l = crate::live::live_mut(&mut rt.state);
            l.app.home_select_project(path.clone());
            l.app
                .save_ssh_machine(None, "Workbench", "workbench", None)
                .unwrap()
        };
        let before = checkout_count(&rt);
        rt.update(|s, _| crate::panels::open_launcher(s));
        advance(&mut rt, 0.2);
        click(&mut rt, &format!("launch-ssh-{machine}"));
        let picker = &crate::live::live(&rt.state).remote.ssh_picker;
        assert!(picker.source.is_none());

        rt.update(|s, _| {
            crate::live::live_mut(s).panels.clear_routes();
            crate::home::open(s);
        });
        advance(&mut rt, 0.2);
        click(&mut rt, "composer-target");
        click(&mut rt, &format!("target-ssh-{machine}"));
        rt.update(|s, _| crate::live::live_mut(s).app.projects.clear());
        assert!(!crate::live::live(&rt.state).app.home_project_available());
        click(&mut rt, "ssh-create-checkout");
        let state = &crate::live::live(&rt.state).remote.ssh_picker.create;
        assert_eq!(
            state.pending.as_ref().unwrap().snapshot.project.as_deref(),
            Some(path.as_str())
        );
        assert!(deliver(
            &mut rt,
            Err("The selected project is unavailable.".into())
        ));
        assert_eq!(checkout_count(&rt), before);
    }

    #[test]
    fn home_create_keeps_the_draft_and_never_sends() {
        let mut rt = design_runtime("home-empty", (800., 620.));
        let machine = crate::live::live_mut(&mut rt.state)
            .app
            .save_ssh_machine(None, "Workbench", "dev@workbench.test", None)
            .unwrap();
        fill(&mut rt, "home-draft", "Keep this Home message");
        crate::live::live_mut(&mut rt.state)
            .app
            .home
            .draft
            .attachments
            .push(Attachment::new(
                "notes.md".into(),
                "context".into(),
                None,
                false,
            ));
        let sessions = crate::live::live(&rt.state).app.sessions.len();
        let checkouts = crate::live::live(&rt.state)
            .app
            .remote
            .saved
            .checkouts
            .len();
        click(&mut rt, "composer-target");
        click(&mut rt, &format!("target-ssh-{machine}"));
        assert_eq!(
            crate::live::live(&rt.state).panels.overlay(),
            Some(Screen::VmSetup)
        );
        assert!(rt.find("ssh-create-checkout").is_some());
        click(&mut rt, "ssh-create-checkout");
        assert!(deliver(
            &mut rt,
            Ok("/home/dev/.caelum/checkouts/workspace".into())
        ));
        let l = crate::live::live(&rt.state);
        assert_eq!(l.app.remote.saved.checkouts.len(), checkouts + 1);
        assert_eq!(l.app.sessions.len(), sessions);
        assert_eq!(l.home.editor.text, "Keep this Home message");
        assert_eq!(l.app.home.draft.attachments.len(), 1);
        assert!(
            l.app
                .home
                .draft
                .project
                .as_deref()
                .is_some_and(|p| p.starts_with("ssh://checkout/"))
        );
        assert_eq!(l.panels.screen, Screen::Home);
        assert!(l.panels.overlay().is_none());
        assert_no_work(&mut rt);
    }

    #[test]
    fn clicked_project_is_the_only_source_that_is_seeded() {
        let mut rt = design_runtime("sidebar-projects", (800., 620.));
        let machine = crate::live::live_mut(&mut rt.state)
            .app
            .save_ssh_machine(None, "Workbench", "dev@workbench.test", None)
            .unwrap();
        rt.update(|s, _| crate::remote::open(s, Some("/projects/caelum".into())));
        advance(&mut rt, 0.2);
        click(&mut rt, &format!("launch-ssh-{machine}"));
        let hint = element(&rt, "ssh-create-hint");
        assert!(
            hint.text
                .as_deref()
                .is_some_and(|text| text.contains("caelum")),
            "{hint:?}"
        );
        assert_eq!(
            crate::live::live(&rt.state)
                .remote
                .ssh_picker
                .source
                .as_ref()
                .map(|source| source.path.as_str()),
            Some("/projects/caelum")
        );
        click(&mut rt, "ssh-create-checkout");
        assert!(deliver(
            &mut rt,
            Ok("/home/dev/.caelum/checkouts/caelum".into())
        ));
        let l = crate::live::live(&rt.state);
        assert!(l.app.remote.saved.checkouts.len() == 1);
        let session = l
            .app
            .sessions
            .last()
            .expect("project create opens a session");
        assert!(session.scope.project.starts_with("ssh://checkout/"));
    }

    #[test]
    fn settings_and_overview_never_reuse_a_hidden_home_project() {
        let mut rt = runtime("ssh-machine-detail");
        let machine = host(&rt, "build-box");
        rt.update(|s, _| {
            let l = crate::live::live_mut(s);
            l.app.home_select_project("/srv/hidden".into());
            l.panels.settings_page = Page::Remote;
            l.panels.screen = Screen::Settings;
            l.panels.set_overlay(Some(Screen::Settings));
            crate::remote::open_ssh_machine(s, &machine);
        });
        advance(&mut rt, 0.2);
        assert!(
            crate::live::live(&rt.state)
                .remote
                .personal
                .source
                .is_none()
        );
        let hint = element(&rt, "ssh-create-hint");
        assert!(
            hint.text
                .as_deref()
                .is_some_and(|text| text == "Default workspace"),
            "{hint:?}"
        );
    }

    #[test]
    fn visiting_another_host_in_settings_keeps_the_project_picker_target() {
        let mut rt = design_runtime("sidebar-projects", (800., 620.));
        let app = &mut crate::live::live_mut(&mut rt.state).app;
        let first = app.save_ssh_machine(None, "One", "first", None).unwrap();
        let second = app.save_ssh_machine(None, "Two", "second", None).unwrap();
        rt.update(|s, _| crate::remote::open(s, Some("/projects/caelum".into())));
        advance(&mut rt, 0.2);
        click(&mut rt, &format!("launch-ssh-{first}"));
        click(&mut rt, "ssh-harness-opencode");

        rt.update(|s, _| crate::panels::show(s, Screen::Settings));
        advance(&mut rt, 0.2);
        click(&mut rt, "settings-remote machines");
        click(&mut rt, &format!("ssh-machine-{second}"));
        assert_eq!(
            element(&rt, "ssh-create-hint").text.as_deref(),
            Some("Default workspace")
        );
        click(&mut rt, "workspace-back");
        assert_eq!(
            element(&rt, "ssh-create-hint").text.as_deref(),
            Some("Checkout for caelum")
        );
        click(&mut rt, "ssh-create-checkout");
        let state = &crate::live::live(&rt.state).remote.ssh_picker.create;
        let snapshot = &state.pending.as_ref().unwrap().snapshot;
        assert_eq!(snapshot.project.as_deref(), Some("/projects/caelum"));
        assert_eq!(snapshot.machine_id, first);
        assert_eq!(snapshot.provider, Some(Provider::OpenCode));
    }

    #[test]
    fn a_stale_project_source_does_not_cancel_settings_default_completion() {
        let mut rt = design_runtime("sidebar-projects", (800., 620.));
        let machine = crate::live::live_mut(&mut rt.state)
            .app
            .save_ssh_machine(None, "Workbench", "dev@workbench.test", None)
            .unwrap();
        rt.update(|s, _| crate::remote::open(s, Some("/projects/caelum".into())));
        advance(&mut rt, 0.2);
        click(&mut rt, &format!("launch-ssh-{machine}"));
        click(&mut rt, "ssh-create-checkout");
        let picker = &crate::live::live(&rt.state).remote.ssh_picker;
        assert!(picker.create.pending());
        rt.update(|s, _| crate::panels::show(s, Screen::Settings));
        advance(&mut rt, 0.2);
        click(&mut rt, "settings-remote machines");
        click(&mut rt, &format!("ssh-machine-{machine}"));
        assert!(
            !crate::live::live(&rt.state)
                .remote
                .ssh_picker
                .create
                .pending()
        );
        let hint = element(&rt, "ssh-create-hint");
        assert!(
            hint.text
                .as_deref()
                .is_some_and(|text| text == "Default workspace"),
            "{hint:?}"
        );
        let before = checkout_count(&rt);
        click(&mut rt, "ssh-create-checkout");
        assert!(deliver(
            &mut rt,
            Ok("/home/dev/.caelum/checkouts/workspace".into())
        ));
        let l = crate::live::live(&rt.state);
        assert_eq!(l.app.remote.saved.checkouts.len(), before + 1);
        assert!(l.remote.personal.create.error.is_none());
    }

    #[test]
    fn a_deliberate_harness_change_applies_when_reusing_a_managed_root() {
        let mut rt = runtime("ssh-machine-detail");
        let machine = host(&rt, "build-box");
        let root = "/srv/caelum".to_owned();
        let other = crate::live::live_mut(&mut rt.state)
            .app
            .register_ssh_checkout(&machine, "/srv/other", Provider::OpenCode)
            .unwrap();
        let id = crate::live::live_mut(&mut rt.state)
            .app
            .register_ssh_checkout(&machine, &root, Provider::OpenCode)
            .unwrap();
        click(&mut rt, "ssh-harness-codex");
        assert_eq!(
            crate::live::live(&rt.state).remote.personal.provider,
            Some(Provider::Codex)
        );
        let checkouts = checkout_count(&rt);
        click(&mut rt, "ssh-create-checkout");
        assert!(deliver(&mut rt, Ok(root)));
        let l = crate::live::live(&rt.state);
        assert_eq!(checkout_count(&rt), checkouts);
        assert_eq!(
            l.app.remote.saved.ssh_providers.get(&id),
            Some(&caelum_core::remote::VmProvider::Codex)
        );
        assert_eq!(
            l.app.sessions[l.app.selected.expect("opened session")]
                .scope
                .provider,
            Provider::Codex
        );

        // Returning to Settings does not apply that choice to another folder.
        rt.update(|s, _| crate::panels::show(s, Screen::Settings));
        advance(&mut rt, 0.2);
        fill(&mut rt, "ssh-checkout-path", "/srv/other");
        assert!(element(&rt, "ssh-harness-opencode").item_selected);
        click(&mut rt, "ssh-open-checkout");
        assert_eq!(
            crate::live::live(&rt.state).app.personal_provider(&other),
            Some(caelum_core::remote::VmProvider::OpenCode)
        );
    }

    #[test]
    fn changing_the_harness_while_creating_does_not_change_the_request() {
        let mut rt = runtime("ssh-machine-detail");
        click(&mut rt, "ssh-create-checkout");
        click(&mut rt, "ssh-harness-opencode");
        let l = crate::live::live(&rt.state);
        assert_eq!(l.remote.personal.provider, None);
        assert_eq!(
            l.remote
                .personal
                .create
                .pending
                .as_ref()
                .expect("pending checkout")
                .snapshot
                .provider,
            None
        );
        assert!(deliver(
            &mut rt,
            Ok("/home/dev/.caelum/checkouts/frozen".into())
        ));
        let l = crate::live::live(&rt.state);
        let id = l
            .app
            .ssh_checkout_at(
                l.remote.personal.view.machine_id().expect("host detail"),
                "/home/dev/.caelum/checkouts/frozen",
            )
            .expect("created checkout");
        assert_eq!(
            l.app.remote.saved.ssh_providers.get(id),
            Some(&caelum_core::remote::VmProvider::Codex)
        );
    }

    #[test]
    fn manual_existing_path_still_uses_the_selected_harness_and_new_session() {
        let mut rt = runtime("ssh-machine-detail");
        let before = crate::live::live(&rt.state).app.sessions.len();
        click(&mut rt, "ssh-harness-opencode");
        fill(&mut rt, "ssh-checkout-path", "/srv/manual-opencode");
        assert!(rt.find("ssh-open-checkout").is_some());
        click(&mut rt, "ssh-open-checkout");
        advance(&mut rt, 0.2);
        let l = crate::live::live(&rt.state);
        let id = l
            .app
            .ssh_checkout_at(
                l.remote.personal.view.machine_id().expect("host detail"),
                "/srv/manual-opencode",
            )
            .expect("manual checkout");
        assert_eq!(
            l.app.remote.saved.ssh_providers.get(id),
            Some(&caelum_core::remote::VmProvider::OpenCode)
        );
        assert!(l.app.sessions.len() > before);
    }

    #[test]
    fn an_incomplete_saved_root_is_repaired_by_create() {
        let mut rt = runtime("ssh-machine-detail");
        let machine = host(&rt, "build-box");
        let id = crate::live::live_mut(&mut rt.state)
            .app
            .register_ssh_checkout(&machine, "/srv/incomplete", Provider::Codex)
            .unwrap();
        crate::live::live_mut(&mut rt.state)
            .app
            .remote
            .saved
            .checkouts
            .get_mut(&id)
            .unwrap()
            .root = None;
        let count = checkout_count(&rt);
        click(&mut rt, "ssh-create-checkout");
        assert!(deliver(&mut rt, Ok("/srv/incomplete".into())));
        let l = crate::live::live(&rt.state);
        assert_eq!(checkout_count(&rt), count);
        assert_eq!(
            l.app.remote.saved.checkouts[&id].root.as_deref(),
            Some("/srv/incomplete")
        );
    }

    #[test]
    fn an_overview_overlay_never_donates_the_home_project() {
        let mut rt = design_runtime("home", (800., 620.));
        let machine = crate::live::live_mut(&mut rt.state)
            .app
            .save_ssh_machine(None, "Workbench", "dev@workbench.test", None)
            .unwrap();
        rt.update(|s, _| {
            let l = crate::live::live_mut(s);
            l.panels.screen = Screen::Overview;
            l.panels.set_overlay(Some(Screen::Overview));
            crate::remote::open_ssh_machine(s, &machine);
        });
        advance(&mut rt, 0.2);
        let l = crate::live::live(&rt.state);
        assert!(l.remote.ssh_picker.source.is_none());
        let hint = element(&rt, "ssh-create-hint");
        assert!(
            hint.text
                .as_deref()
                .is_some_and(|text| text == "Default workspace"),
            "{hint:?}"
        );
    }

    #[test]
    fn reopening_the_same_host_for_another_source_resets_path_and_provider() {
        let mut rt = design_runtime("sidebar-projects", (800., 620.));
        let machine = crate::live::live_mut(&mut rt.state)
            .app
            .save_ssh_machine(None, "Workbench", "dev@workbench.test", None)
            .unwrap();
        rt.update(|s, _| crate::remote::open(s, Some("/projects/caelum".into())));
        advance(&mut rt, 0.2);
        click(&mut rt, &format!("launch-ssh-{machine}"));
        click(&mut rt, "ssh-harness-opencode");
        assert_eq!(
            crate::live::live(&rt.state).remote.ssh_picker.provider,
            Some(Provider::OpenCode)
        );
        click(&mut rt, "ssh-create-checkout");
        assert!(deliver(
            &mut rt,
            Ok("/home/dev/.caelum/checkouts/caelum".into())
        ));

        rt.update(|s, _| crate::remote::open(s, Some("/projects/rune".into())));
        advance(&mut rt, 0.2);
        click(&mut rt, &format!("launch-ssh-{machine}"));
        let l = crate::live::live(&rt.state);
        assert!(l.remote.ssh_picker.path.text.is_empty());
        assert_eq!(l.remote.ssh_picker.provider, None);
        assert!(
            l.remote
                .ssh_picker
                .source
                .as_ref()
                .is_some_and(|source| source.path == "/projects/rune")
        );
        assert!(rt.find("ssh-create-checkout").is_some());
        let hint = element(&rt, "ssh-create-hint");
        assert!(
            hint.text
                .as_deref()
                .is_some_and(|text| text.contains("rune")),
            "{hint:?}"
        );
    }

    #[test]
    fn cancel_drops_the_request_and_a_late_result_is_ignored() {
        let mut rt = runtime("ssh-machine-detail");
        let before = checkout_count(&rt);
        click(&mut rt, "ssh-create-checkout");
        assert!(
            crate::live::live(&rt.state)
                .remote
                .personal
                .create
                .pending()
        );
        click(&mut rt, "ssh-create-checkout");
        assert!(
            !crate::live::live(&rt.state)
                .remote
                .personal
                .create
                .pending()
        );
        assert!(!deliver(
            &mut rt,
            Ok("/home/dev/.caelum/checkouts/late".into())
        ));
        assert_eq!(checkout_count(&rt), before);
    }

    #[test]
    fn leaving_the_surface_cancels_and_ignores_the_result() {
        let mut rt = runtime("ssh-machine-detail");
        click(&mut rt, "ssh-create-checkout");
        rt.update(|s, _| {
            let l = crate::live::live_mut(s);
            l.panels.settings_page = Page::Appearance;
            crate::settings::open(l);
        });
        advance(&mut rt, 0.2);
        assert!(
            !crate::live::live(&rt.state)
                .remote
                .personal
                .create
                .pending()
        );
        assert!(!deliver(
            &mut rt,
            Ok("/home/dev/.caelum/checkouts/stale".into())
        ));
        assert!(
            crate::live::live(&rt.state)
                .app
                .remote
                .saved
                .checkouts
                .values()
                .all(|checkout| checkout.root.as_deref()
                    != Some("/home/dev/.caelum/checkouts/stale"))
        );
    }

    #[test]
    fn create_error_is_retryable_without_a_duplicate() {
        let mut rt = runtime("ssh-machine-detail");
        let before = checkout_count(&rt);
        click(&mut rt, "ssh-create-checkout");
        assert!(deliver(&mut rt, Err("Git is not available.".into())));
        assert!(rt.find("ssh-create-error").is_some());
        assert_eq!(checkout_count(&rt), before);
        assert!(
            !crate::live::live(&rt.state)
                .remote
                .personal
                .create
                .pending()
        );
        click(&mut rt, "ssh-create-checkout");
        assert!(deliver(
            &mut rt,
            Ok("/home/dev/.caelum/checkouts/workspace".into())
        ));
        assert_eq!(checkout_count(&rt), before + 1);
        assert!(rt.find("ssh-create-error").is_none());
    }

    #[test]
    fn a_saved_root_keeps_its_provider_and_draft_when_reopened() {
        let mut rt = runtime("ssh-machine-detail");
        let machine = host(&rt, "build-box");
        let root = "/srv/caelum".to_owned();
        let id = crate::live::live_mut(&mut rt.state)
            .app
            .register_ssh_checkout(&machine, &root, Provider::OpenCode)
            .unwrap();
        let project = caelum_core::remote::native::project_key(&format!("{id}/opencode"));
        let index = crate::live::live_mut(&mut rt.state).app.new_session(Scope {
            project: project.clone(),
            provider: Provider::OpenCode,
        });
        {
            let l = crate::live::live_mut(&mut rt.state);
            l.app.sessions[index].draft = "Keep the OpenCode draft".into();
            l.app.select(index);
            l.panels.screen = Screen::Settings;
            l.panels.settings_page = Page::Remote;
            l.panels.set_overlay(Some(Screen::Settings));
        }
        rt.update(|s, _| crate::remote::open_ssh_machine(s, &machine));
        advance(&mut rt, 0.2);
        let sessions = crate::live::live(&rt.state).app.sessions.len();
        let count = checkout_count(&rt);
        click(&mut rt, "ssh-create-checkout");
        assert!(deliver(&mut rt, Ok(root.clone())));
        let l = crate::live::live(&rt.state);
        assert_eq!(checkout_count(&rt), count);
        assert_eq!(
            l.app.remote.saved.ssh_providers.get(&id),
            Some(&caelum_core::remote::VmProvider::OpenCode)
        );
        assert_eq!(l.app.sessions.len(), sessions);
        assert_eq!(l.app.sessions[index].draft, "Keep the OpenCode draft");
    }

    #[test]
    fn selecting_saving_and_opening_do_not_mount_a_create_worker() {
        let mut rt = runtime("ssh-machine-detail");
        assert!(
            !crate::live::live(&rt.state)
                .remote
                .personal
                .create
                .pending()
        );
        click(&mut rt, "ssh-edit-machine");
        click(&mut rt, "ssh-cancel-machine");
        click(&mut rt, "ssh-browse");
        assert!(
            !crate::live::live(&rt.state)
                .remote
                .personal
                .create
                .pending()
        );
    }
}

use super::*;
use crate::{
    live::{live, live_mut},
    panels::Screen,
};
use caelum_core::{
    application::{Command, Provider, Scope},
    remote::Host,
};

fn ssh_scene(rt: &mut Runtime<Workspace>) {
    rt.update(|s, _| crate::remote::scene(s, "ssh-machines"));
    advance(rt, 0.2);
}

fn machine_for(rt: &Runtime<Workspace>, machine: &str) -> String {
    live(&rt.state)
        .app
        .remote
        .saved
        .ssh_machines
        .iter()
        .find(|(_, saved)| saved.name == machine)
        .map(|(id, _)| id.clone())
        .unwrap_or_else(|| panic!("missing SSH machine {machine}"))
}

fn checkout_for(rt: &Runtime<Workspace>, machine: &str) -> String {
    let id = machine_for(rt, machine);
    let l = live(&rt.state);
    l.app
        .remote
        .saved
        .checkouts
        .iter()
        .find(|(_, checkout)| checkout.ssh_machine_id() == Some(id.as_str()))
        .map(|(id, _)| id.clone())
        .unwrap_or_else(|| panic!("missing checkout for {machine}"))
}

fn fixture(rt: &mut Runtime<Workspace>, id: &str, offline: bool) {
    rt.update(|s, _| {
        let l = live_mut(s);
        l.fixture = true;
        let target = l.app.remote.saved.checkouts[id].native_target().unwrap();
        l.native.fixture(id, target, offline);
    });
}

fn assert_no_boat_work(rt: &mut Runtime<Workspace>) {
    let commands = live_mut(&mut rt.state).app.commands();
    assert!(
        commands
            .iter()
            .all(|(_, command)| !matches!(command, Command::Remote(_))),
        "{commands:?}"
    );
}

#[test]
fn new_session_lists_a_saved_host_without_a_checkout_and_opens_its_folder_picker() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    rt.update(|s, _| {
        live_mut(s)
            .app
            .save_ssh_machine(None, "Devbox", "dev@devbox.test", Some(2222))
            .unwrap();
    });
    let devbox = machine_for(&rt, "Devbox");
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.leave_conversation();
        l.app.active_project = None;
        l.app.selected = None;
        l.new_session();
    });
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert!(l.app.projects.is_empty());
    assert!(l.app.remote.inventory.is_none());
    assert!(matches!(
        l.app.remote.connection,
        caelum_core::remote::Connection::SignedOut
    ));
    assert!(rt.find(&format!("launch-ssh-{devbox}")).is_some());

    fill(&mut rt, "launch-search", "devbox");
    advance(&mut rt, 0.2);
    let row = format!("launch-ssh-{devbox}");
    assert!(rt.find(&row).is_some());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.panels.overlay(), Some(Screen::Settings));
    assert!(rt.find("ssh-checkout-path").is_some());
    assert!(rt.find("ssh-open-checkout").is_some());

    fill(&mut rt, "ssh-checkout-path", "/srv/devbox");
    click(&mut rt, "ssh-open-checkout");
    advance(&mut rt, 0.2);
    let id = checkout_for(&rt, "Devbox");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    let index = l.app.selected.expect("personal native session");
    assert_eq!(
        l.app.sessions[index].scope.project,
        caelum_core::remote::native::project_key(&id)
    );
    assert_eq!(l.app.sessions[index].scope.provider, Provider::Codex);
    assert!(
        l.app.sessions[index]
            .scope
            .project
            .starts_with("ssh://checkout/")
    );
    assert!(rt.find(&format!("live-session-{index}")).is_some());
    assert_no_boat_work(&mut rt);
}

#[test]
fn saved_host_with_folders_still_opens_the_folder_picker_without_duplicate_rows() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let build = machine_for(&rt, "build-box");
    let checkout = checkout_for(&rt, "build-box");
    rt.update(|s, _| crate::panels::open_launcher(s));
    advance(&mut rt, 0.2);
    let row = format!("launch-ssh-{build}");
    assert!(rt.find(&row).is_some());
    assert!(rt.find(&format!("launch-ssh-{checkout}")).is_none());

    reveal(&mut rt, &row);
    click(&mut rt, &row);
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::Settings));
    assert!(rt.find("ssh-checkout-path").is_some());
    assert!(rt.find(&format!("ssh-checkout-{checkout}")).is_some());

    fill(&mut rt, "ssh-checkout-path", "/srv/caelum-two");
    click(&mut rt, "ssh-open-checkout");
    advance(&mut rt, 0.2);
    let new_checkout = live(&rt.state)
        .app
        .remote
        .saved
        .checkouts
        .iter()
        .find(|(_, checkout)| {
            checkout.ssh_machine_id() == Some(build.as_str())
                && checkout.root.as_deref() == Some("/srv/caelum-two")
        })
        .map(|(id, _)| id.clone())
        .expect("second folder on the saved host");
    assert_eq!(
        live(&rt.state)
            .app
            .remote
            .saved
            .checkouts
            .values()
            .filter(|checkout| checkout.ssh_machine_id() == Some(build.as_str()))
            .count(),
        2
    );
    assert_no_boat_work(&mut rt);

    rt.update(|s, _| crate::panels::open_launcher(s));
    advance(&mut rt, 0.2);
    assert!(rt.find(&row).is_some());
    assert!(rt.find(&format!("launch-ssh-{new_checkout}")).is_none());
}

#[test]
fn offline_personal_drafts_reopen_in_the_native_editor_and_never_fall_back() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let id = checkout_for(&rt, "build-box");
    fixture(&mut rt, &id, true);
    rt.update(|s, _| crate::remote::select(s, &id));
    advance(&mut rt, 0.2);
    let index = live(&rt.state).app.selected.expect("personal session");
    let editor = format!("live-draft-{index}");
    fill(&mut rt, &editor, "Keep this offline draft");

    crate::remote::select(&mut rt.state, &id);
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.selected, Some(index));
    assert_eq!(l.app.sessions[index].draft, "Keep this offline draft");
    assert_eq!(l.drafts[index].text, "Keep this offline draft");
    assert!(rt.elements().iter().any(|element| {
        element.key.as_deref() == Some("native-workspace-status")
            && element
                .label
                .as_deref()
                .is_some_and(|label| label.contains("disconnected"))
    }));

    click(&mut rt, "send");
    let app = &mut live_mut(&mut rt.state).app;
    assert_eq!(app.sessions[index].draft, "Keep this offline draft");
    assert!(app.commands().iter().all(|(_, command)| !matches!(
        command,
        Command::Start(..) | Command::Send(..) | Command::Remote(_) | Command::Open(_)
    )));
}

#[test]
fn personal_reopen_uses_the_last_selected_provider_and_draft() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let id = checkout_for(&rt, "build-box");
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app
            .remote
            .saved
            .checkouts
            .get_mut(&id)
            .unwrap()
            .opencode_runner = true;
        let codex = l.app.new_session(Scope {
            project: caelum_core::remote::native::project_key(&id),
            provider: Provider::Codex,
        });
        l.app.sessions[codex].draft = "codex draft".into();
        let opencode = l.app.new_session(Scope {
            project: caelum_core::remote::native::project_key(&format!("{id}/opencode")),
            provider: Provider::OpenCode,
        });
        l.app.sessions[opencode].draft = "opencode draft".into();
        l.app.select(codex);
    });
    fixture(&mut rt, &id, true);

    rt.update(|s, _| crate::remote::select(s, &id));
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    let index = l.app.selected.expect("reopened personal session");
    assert_eq!(l.app.sessions[index].scope.provider, Provider::Codex);
    assert_eq!(l.app.sessions[index].draft, "codex draft");

    rt.update(|s, _| {
        let l = live_mut(s);
        let opencode = l
            .app
            .sessions
            .iter()
            .position(|session| session.scope.provider == Provider::OpenCode)
            .unwrap();
        l.app.select(opencode);
    });
    rt.update(|s, _| crate::remote::select(s, &id));
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    let index = l.app.selected.expect("reopened personal session");
    assert_eq!(l.app.sessions[index].scope.provider, Provider::OpenCode);
    assert_eq!(l.app.sessions[index].draft, "opencode draft");
}

#[test]
fn personal_labels_use_the_host_and_checkout_folder_in_the_heading_and_overview() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let id = checkout_for(&rt, "build-box");
    fixture(&mut rt, &id, true);
    rt.update(|s, _| crate::remote::select(s, &id));
    advance(&mut rt, 0.2);

    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.text)
        .collect();
    assert!(
        texts.iter().any(|text| text == "build-box / caelum"),
        "{texts:?}"
    );
    assert!(
        texts.iter().all(|text| text != "build-box / build-box"),
        "{texts:?}"
    );

    rt.update(|s, _| crate::panels::show(s, Screen::Overview));
    advance(&mut rt, 0.2);
    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|element| !element.exiting)
        .filter_map(|element| element.text)
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| text.contains("build-box") && text.contains("caelum")),
        "{texts:?}"
    );
    assert!(
        texts.iter().all(|text| !text.contains(&id)),
        "internal checkout ID leaked: {texts:?}"
    );
}

#[test]
fn personal_sidebar_rows_stay_native_next_to_boat_machines_and_skip_boat_controls() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| {
        crate::remote::scene(s, "remote-machine");
        let l = live_mut(s);
        l.fixture = true;
        let machine = l
            .app
            .save_ssh_machine(None, "personal", "dev@example.test", Some(2222))
            .unwrap();
        l.app
            .register_ssh_checkout(&machine, "/srv/project", Provider::Codex)
            .unwrap();
        l.app
            .save_ssh_machine(None, "unopened", "unopened.example.test", None)
            .unwrap();
    });
    let id = checkout_for(&rt, "personal");
    let unopened = live(&rt.state)
        .app
        .remote
        .saved
        .ssh_machines
        .iter()
        .find(|(_, machine)| machine.name == "unopened")
        .map(|(id, _)| id.clone())
        .unwrap();
    fixture(&mut rt, &id, true);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    let row = format!("machines-checkout-{id}");
    assert!(rt.find(&row).is_some());
    assert!(rt.find(&format!("machines-machine-{unopened}")).is_some());
    assert!(rt.find(&format!("remove-remote-{id}")).is_none());
    assert!(rt.find("remove-remote-checkout-example").is_some());

    reveal(&mut rt, &row);
    click(&mut rt, &row);
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    let index = l.app.selected.expect("personal native session");
    assert_eq!(
        l.app.sessions[index].scope.project,
        caelum_core::remote::native::project_key(&id)
    );
    assert_no_boat_work(&mut rt);

    let checkout = &live(&rt.state).app.remote.saved.checkouts[&id];
    let machine = checkout.machine().unwrap();
    assert_eq!(machine.key.host, Host::Ssh);
    assert_ne!(machine.key.id, "vm-example");
    assert!(
        !live(&rt.state)
            .app
            .remote
            .saved
            .checkouts
            .values()
            .any(|checkout| checkout.ssh_machine_id().is_some()
                && checkout.opencode_runner
                && checkout.thread.provider == caelum_core::remote::VmProvider::Pi)
    );
    assert!(!live(&rt.state).app.remote.jobs.contains_key(&id));
    assert!(
        live(&rt.state)
            .app
            .remote
            .saved
            .checkouts
            .contains_key("checkout-example")
    );
}

#[test]
fn personal_machine_details_show_connection_controls_without_boat_stats() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let id = checkout_for(&rt, "build-box");
    fixture(&mut rt, &id, true);
    rt.update(|s, _| {
        crate::remote::select(s, &id);
    });
    advance(&mut rt, 0.2);
    rt.update(|s, _| {
        crate::remote::inspect_machine(live_mut(s), &id);
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("ssh-reconnect").is_some());
    assert!(rt.elements().iter().all(|element| {
        element.exiting
            || !matches!(
                element.text.as_deref(),
                Some("Auto-stop" | "Pin stats" | "Stop machine" | "Resume")
            )
    }));
}

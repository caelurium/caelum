use super::ssh::machine_for;
use super::*;
use crate::live::{live, live_mut};
use caelum_core::{application::Command, remote::Operation};

fn machine_count(rt: &Runtime<Workspace>) -> usize {
    live(&rt.state).app.remote.saved.ssh_machines.len()
}

fn checkout_count(rt: &Runtime<Workspace>) -> usize {
    live(&rt.state).app.remote.saved.checkouts.len()
}

fn personal_runtime(scene: &str, size: (f32, f32)) -> Runtime<Workspace> {
    let mut rt = design_runtime("", size);
    rt.update(|s, _| crate::remote::scene(s, scene));
    advance(&mut rt, 0.2);
    rt
}

fn assert_no_boat_inventory(rt: &mut Runtime<Workspace>) {
    {
        let l = live_mut(&mut rt.state);
        assert!(
            l.app
                .commands()
                .iter()
                .all(|(_, command)| !matches!(command, Command::Remote(Operation::Inventory))),
            "SSH-only Settings navigation must not list Boat machines"
        );
        assert!(
            matches!(
                l.app.remote.connection,
                caelum_core::remote::Connection::SignedOut
            ),
            "{:?}",
            l.app.remote.connection
        );
    }
    assert!(
        rt.elements().iter().all(|element| {
            element.exiting || element.text.as_deref() != Some("Couldn’t connect to Boat")
        }),
        "an SSH-only Settings visit showed a Boat error"
    );
}

fn ssh_only_settings_runtime() -> Runtime<Workspace> {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.fixture = false;
        l.app.projects.clear();
        l.app.active_project = None;
        l.app.remote.inventory = None;
        l.app.remote.connection = caelum_core::remote::Connection::SignedOut;
        l.panels.settings_page = crate::settings::Page::Appearance;
    });
    rt
}

#[test]
fn ssh_only_settings_does_not_read_boat_and_explicit_refresh_still_works() {
    let mut rt = ssh_only_settings_runtime();
    rt.update(|s, _| crate::panels::show(s, crate::panels::Screen::Settings));
    advance(&mut rt, 0.2);
    assert_no_boat_inventory(&mut rt);

    search_settings(&mut rt, "ssh");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "add-ssh-machine").focused);
    assert_no_boat_inventory(&mut rt);

    click(&mut rt, "settings-appearance");
    click(&mut rt, "settings-remote machines");
    advance(&mut rt, 0.2);
    assert_no_boat_inventory(&mut rt);

    click(&mut rt, "refresh-boat-machines");
    advance(&mut rt, 0.2);
    assert!(
        !matches!(
            live(&rt.state).app.remote.connection,
            caelum_core::remote::Connection::SignedOut | caelum_core::remote::Connection::Idle
        ),
        "explicit Boat refresh did not run"
    );

    let mut reopened = ssh_only_settings_runtime();
    reopened.update(|s, _| {
        live_mut(s).panels.settings_page = crate::settings::Page::Remote;
    });
    reopened.update(|s, _| crate::panels::show(s, crate::panels::Screen::Settings));
    advance(&mut reopened, 0.2);
    assert_no_boat_inventory(&mut reopened);
}

#[test]
fn settings_search_opens_the_matching_ssh_host_without_connecting_or_resetting_its_path() {
    let mut rt = personal_runtime("ssh-machines", (800., 620.));
    let id = machine_for(&rt, "build-box");
    rt.update(|s, _| {
        let l = live_mut(s);
        l.fixture = false;
        l.app
            .save_ssh_machine(None, "build-box", "ci@alpha", None)
            .unwrap();
    });
    search_settings(&mut rt, "build-box");
    assert_eq!(
        element(&rt, "settings-result-0").description.as_deref(),
        Some("SSH · ci@alpha")
    );
    assert_eq!(
        element(&rt, "settings-result-1").description.as_deref(),
        Some("SSH · dev@build-box.local:2222")
    );
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "ssh-checkout-path").focused);
    assert!(rt.find("boat-api-key").is_none());
    fill(&mut rt, "ssh-checkout-path", "/srv/keep");
    click(&mut rt, "ssh-harness-opencode");
    search_settings(&mut rt, "2222 /srv/CAELUM");
    let checkout = live(&rt.state)
        .app
        .ssh_checkout_at(&id, "/srv/caelum")
        .unwrap()
        .to_owned();
    assert_eq!(
        element(&rt, "settings-result-0").description.as_deref(),
        Some("SSH · dev@build-box.local:2222 · /srv/caelum")
    );
    click(&mut rt, "settings-result-0");
    advance(&mut rt, 0.2);
    assert!(element(&rt, &format!("ssh-checkout-{checkout}")).focused);
    assert_eq!(
        element(&rt, "ssh-checkout-path").text.as_deref(),
        Some("/srv/keep")
    );
    assert!(element(&rt, "ssh-harness-opencode").item_selected);
    click(&mut rt, "ssh-back");
    assert!(element(&rt, &format!("ssh-machine-{id}")).focused);
    assert_no_boat_inventory(&mut rt);
}

#[test]
fn settings_search_reveals_a_distant_checkout_and_does_not_switch_to_a_replacement_host() {
    let mut rt = personal_runtime("ssh-machines", (800., 620.));
    let id = machine_for(&rt, "build-box");
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        for i in 0..30 {
            app.register_ssh_checkout(
                &id,
                &format!("/srv/site-{i:02}"),
                caelum_core::application::Provider::Codex,
            )
            .unwrap();
        }
    });
    search_settings(&mut rt, "site-29");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.4);
    let app = &live(&rt.state).app;
    let checkout = app.ssh_checkout_at(&id, "/srv/site-29").unwrap();
    let row = element(&rt, &format!("ssh-checkout-{checkout}"));
    assert!(row.focused && row.visible[3] >= row.rect[3] - 1., "{row:?}");
    search_settings(&mut rt, "ssh");
    key(&mut rt, Key::Up, Mods::default());
    let host = machine_for(&rt, "laptop");
    rt.update(|s, _| {
        live_mut(s).app.remote.saved.ssh_machines.remove(&host);
    });
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Enter, Mods::default());
    assert!(element(&rt, "settings-search").focused);
    assert!(rt.find("settings-results").is_some());
}

#[test]
fn searching_for_multiple_folders_on_one_host_never_guesses_which_to_open() {
    let mut rt = personal_runtime("ssh-machines", (800., 620.));
    let id = machine_for(&rt, "build-box");
    rt.update(|s, _| {
        live_mut(s)
            .app
            .register_ssh_checkout(
                &id,
                "/srv/web",
                caelum_core::application::Provider::OpenCode,
            )
            .unwrap();
    });
    search_settings(&mut rt, "/srv/");
    assert!(rt.find("settings-result-1").is_none());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "ssh-checkout-path").focused);
    search_settings(&mut rt, "opencode /srv/caelum");
    assert!(
        rt.find("settings-result-0").is_none(),
        "provider and path must belong to the same checkout"
    );
}

#[test]
fn ssh_machines_stay_available_offline_without_a_project() {
    let mut rt = personal_runtime("ssh-machines", (800., 620.));
    let l = live(&rt.state);
    assert!(l.app.projects.is_empty());
    assert!(l.app.remote.inventory.is_none());
    assert!(matches!(
        l.app.remote.connection,
        caelum_core::remote::Connection::SignedOut
    ));
    assert_eq!(machine_count(&rt), 2);
    assert_eq!(checkout_count(&rt), 2);
    assert!(rt.find("add-ssh-machine").is_some());
    assert!(rt.find("connect-boat").is_some());

    click(&mut rt, "add-ssh-machine");
    fill(&mut rt, "ssh-machine-name", "workstation");
    fill(&mut rt, "ssh-machine-host", "dev@10.0.0.8");
    fill(&mut rt, "ssh-machine-port", "2022");
    click(&mut rt, "ssh-save-machine");
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    let machine = l
        .app
        .remote
        .saved
        .ssh_machines
        .values()
        .find(|machine| machine.name == "workstation")
        .expect("saved SSH machine");
    assert_eq!(machine.destination, "dev@10.0.0.8");
    assert_eq!(machine.port, Some(2022));
    assert_eq!(machine_count(&rt), 3);
    assert_eq!(checkout_count(&rt), 2);
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, command)| !matches!(command, Command::Remote(Operation::Inventory)))
    );
}

#[test]
fn ssh_machine_form_requires_a_port_and_defaults_the_name_to_the_host() {
    let mut rt = personal_runtime("ssh-machine-form", (800., 620.));
    fill(&mut rt, "ssh-machine-host", "me@example.test");
    fill(&mut rt, "ssh-machine-port", "not-a-port");
    click(&mut rt, "ssh-save-machine");
    advance(&mut rt, 0.1);
    assert!(rt.elements().iter().any(|element| {
        !element.exiting
            && element
                .text
                .as_deref()
                .is_some_and(|text| text.contains("port from 1 to 65535"))
    }));
    assert_eq!(machine_count(&rt), 2);

    fill(&mut rt, "ssh-machine-port", "2200");
    click(&mut rt, "ssh-save-machine");
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert!(
        l.app
            .remote
            .saved
            .ssh_machines
            .values()
            .any(|machine| machine.name == "me@example.test"
                && machine.destination == "me@example.test"
                && machine.port == Some(2200))
    );
}

#[test]
fn editing_an_ssh_machine_keeps_its_checkout_links() {
    let mut rt = personal_runtime("ssh-machine-detail", (800., 620.));
    let id = machine_for(&rt, "build-box");
    let checkouts = live(&rt.state)
        .app
        .remote
        .saved
        .checkouts
        .values()
        .filter(|checkout| checkout.ssh_machine_id() == Some(id.as_str()))
        .count();
    click(&mut rt, "ssh-edit-machine");
    fill(&mut rt, "ssh-machine-name", "build-box-renamed");
    fill(&mut rt, "ssh-machine-host", "dev@new-host.test");
    fill(&mut rt, "ssh-machine-port", "2200");
    click(&mut rt, "ssh-save-machine");
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    let machine = &l.app.remote.saved.ssh_machines[&id];
    assert_eq!(machine.name, "build-box-renamed");
    assert_eq!(machine.destination, "dev@new-host.test");
    assert_eq!(machine.port, Some(2200));
    assert_eq!(
        l.app
            .remote
            .saved
            .checkouts
            .values()
            .filter(|checkout| checkout.ssh_machine_id() == Some(id.as_str()))
            .count(),
        checkouts
    );
}

#[test]
fn forgetting_an_ssh_machine_removes_only_its_local_links() {
    let mut rt = personal_runtime("ssh-machine-forget", (800., 620.));
    let forgotten = machine_for(&rt, "build-box");
    let kept = machine_for(&rt, "laptop");
    assert!(rt.elements().iter().any(|element| {
        !element.exiting
            && element
                .text
                .as_deref()
                .is_some_and(|text| text.contains("provider sessions on the host are not touched"))
    }));
    click(&mut rt, "ssh-cancel-forget");
    advance(&mut rt, 0.1);
    assert!(rt.find("ssh-back").is_some());
    assert!(
        live(&rt.state)
            .app
            .remote
            .saved
            .ssh_machines
            .contains_key(&forgotten)
    );
    click(&mut rt, "ssh-forget-machine");
    advance(&mut rt, 0.1);
    click(&mut rt, "ssh-confirm-forget");
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    assert!(!l.app.remote.saved.ssh_machines.contains_key(&forgotten));
    assert!(l.app.remote.saved.ssh_machines.contains_key(&kept));
    assert!(
        l.app
            .remote
            .saved
            .checkouts
            .values()
            .all(|checkout| checkout.ssh_machine_id() != Some(forgotten.as_str()))
    );
    assert!(
        l.app
            .remote
            .saved
            .checkouts
            .values()
            .any(|checkout| checkout.ssh_machine_id() == Some(kept.as_str()))
    );
    let remote: Vec<_> = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .filter(|(_, command)| matches!(command, Command::Remote(_)))
        .collect();
    assert!(remote.is_empty(), "{remote:?}");
}

#[test]
fn opening_a_saved_host_switches_an_open_settings_page_to_its_detail() {
    let mut rt = personal_runtime("ssh-machines", (800., 620.));
    let id = machine_for(&rt, "build-box");
    rt.update(|s, _| {
        crate::live::live_mut(s).panels.settings_page = crate::settings::Page::Appearance;
        crate::remote::open_ssh_machine(s, &id);
    });
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert!(matches!(
        l.panels.settings_page,
        crate::settings::Page::Remote
    ));
    assert!(rt.find("ssh-back").is_some());
    assert!(rt.find(&format!("ssh-machine-{id}")).is_none());
    assert!(
        rt.elements().iter().any(|element| {
            !element.exiting && element.text.as_deref() == Some("Saved checkouts")
        })
    );
}

#[test]
fn relative_checkout_paths_are_rejected_before_ssh_connects() {
    let mut rt = personal_runtime("ssh-machine-detail", (800., 620.));
    let before = checkout_count(&rt);
    fill(&mut rt, "ssh-checkout-path", "srv/project");
    click(&mut rt, "ssh-open-checkout");
    advance(&mut rt, 0.2);
    assert_eq!(checkout_count(&rt), before);
    assert!(rt.elements().iter().any(|element| {
        !element.exiting
            && element
                .text
                .as_deref()
                .is_some_and(|text| text.contains("absolute Git checkout directory"))
    }));
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, command)| !matches!(command, Command::Remote(_)))
    );
}

#[test]
fn saving_a_new_ssh_machine_keeps_the_selected_harness() {
    let mut rt = personal_runtime("ssh-machine-detail", (800., 620.));
    click(&mut rt, "ssh-harness-opencode");
    assert!(element(&rt, "ssh-harness-opencode").item_selected);

    click(&mut rt, "ssh-back");
    click(&mut rt, "add-ssh-machine");
    fill(&mut rt, "ssh-machine-name", "workstation");
    fill(&mut rt, "ssh-machine-host", "dev@10.0.0.8");
    fill(&mut rt, "ssh-machine-port", "2022");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);

    assert!(element(&rt, "ssh-harness-opencode").item_selected);
    assert!(!element(&rt, "ssh-harness-codex").item_selected);
    assert_eq!(element(&rt, "ssh-checkout-path").text.as_deref(), Some(""));
}

#[test]
fn canceling_edit_or_forget_keeps_the_path_and_harness_until_back() {
    let mut rt = personal_runtime("ssh-machine-detail", (800., 620.));
    let id = machine_for(&rt, "build-box");
    assert!(rt.find("boat-api-key").is_none());

    fill(&mut rt, "ssh-checkout-path", "/srv/keep");
    click(&mut rt, "ssh-harness-opencode");
    click(&mut rt, "ssh-edit-machine");
    assert!(rt.find("boat-api-key").is_none());
    click(&mut rt, "ssh-cancel-machine");
    assert!(element(&rt, "ssh-edit-machine").focused);
    assert_eq!(
        element(&rt, "ssh-checkout-path").text.as_deref(),
        Some("/srv/keep")
    );
    assert!(element(&rt, "ssh-harness-opencode").item_selected);

    click(&mut rt, "ssh-forget-machine");
    assert!(rt.find("boat-api-key").is_none());
    click(&mut rt, "ssh-cancel-forget");
    assert!(element(&rt, "ssh-forget-machine").focused);
    assert_eq!(
        element(&rt, "ssh-checkout-path").text.as_deref(),
        Some("/srv/keep")
    );
    assert!(element(&rt, "ssh-harness-opencode").item_selected);

    click(&mut rt, "ssh-back");
    assert!(rt.find("add-ssh-machine").is_some());
    assert!(rt.find("boat-api-key").is_some());
    assert!(element(&rt, &format!("ssh-machine-{id}")).focused);
    click(&mut rt, &format!("ssh-machine-{id}"));
    assert!(element(&rt, "ssh-checkout-path").focused);
    assert_eq!(element(&rt, "ssh-checkout-path").text.as_deref(), Some(""));
    assert!(element(&rt, "ssh-harness-codex").item_selected);

    search_settings(&mut rt, "Boat API key");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "boat-api-key").focused);
    assert!(rt.find("ssh-checkout-path").is_none());
}

#[test]
fn a_machine_removed_elsewhere_falls_back_to_the_list() {
    for scene in ["ssh-machine-detail", "ssh-machine-forget"] {
        let mut rt = personal_runtime(scene, (800., 620.));
        let id = machine_for(&rt, "build-box");
        rt.update(|s, _| {
            live_mut(s)
                .app
                .forget_ssh_machine(&id)
                .expect("remove fixture machine");
        });
        advance(&mut rt, 0.2);
        assert!(rt.find("add-ssh-machine").is_some(), "{scene}");
        assert!(rt.find("ssh-back").is_none(), "{scene}");
    }
}

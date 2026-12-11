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
    let (id, checkouts) = {
        let l = live(&rt.state);
        let id = l
            .app
            .remote
            .saved
            .ssh_machines
            .iter()
            .find(|(_, machine)| machine.name == "build-box")
            .map(|(id, _)| id.clone())
            .expect("fixture machine");
        let count = l
            .app
            .remote
            .saved
            .checkouts
            .values()
            .filter(|checkout| checkout.ssh_machine_id() == Some(id.as_str()))
            .count();
        (id, count)
    };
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
    let (forgotten, kept) = {
        let l = live(&rt.state);
        let forgotten = l
            .app
            .remote
            .saved
            .ssh_machines
            .iter()
            .find(|(_, machine)| machine.name == "build-box")
            .map(|(id, _)| id.clone())
            .expect("fixture machine");
        let kept = l
            .app
            .remote
            .saved
            .ssh_machines
            .iter()
            .find(|(_, machine)| machine.name == "laptop")
            .map(|(id, _)| id.clone())
            .expect("fixture machine");
        (forgotten, kept)
    };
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
    let id = live(&rt.state)
        .app
        .remote
        .saved
        .ssh_machines
        .iter()
        .find(|(_, machine)| machine.name == "build-box")
        .map(|(id, _)| id.clone())
        .expect("fixture machine");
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

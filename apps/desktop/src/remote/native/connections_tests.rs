use super::{Connection, Connections, Phase};
use caelum_core::{
    application::{Command, Provider, Runtime, Scope, SessionKey, Workspace},
    remote::{
        Host, MachineId,
        native::{Binding, NativeTarget, Notice, Status},
    },
};
use std::collections::BTreeMap;

fn assert_retired(notices: &[(String, Notice)], id: &str, queued: u64, reason: &str) {
    let [
        (owner, Notice::Event(event)),
        (disconnected, Notice::Status(Status::Disconnected(message))),
    ] = notices
    else {
        panic!("expected just the queued completion followed by disconnection");
    };
    assert_eq!(owner, id);
    assert_eq!(disconnected, id);
    assert!(message.contains(reason), "{message}");
    assert!(
        matches!(event.as_ref(), caelum_core::application::Event::Completed(request, Err(error)) if *request == queued && error == message)
    );
}

#[test]
fn terminal_launches_never_fall_back_to_a_local_checkout() {
    let connections = Connections::default();
    assert_eq!(
        connections.terminal("/projects/local").unwrap_err(),
        "This checkout does not run on a VM."
    );
    assert_eq!(
        connections
            .terminal("boat://checkout/checkout")
            .unwrap_err(),
        "Reconnect to the VM before opening a terminal."
    );
}

#[test]
fn codex_reads_wait_for_the_vm_connection_and_keep_the_verified_checkout_owner() {
    let target = NativeTarget {
        machine: MachineId {
            host: Host::Boat,
            account: "account".into(),
            id: "machine".into(),
        },
        repository: "example/project".into(),
        checkout_root: "/vm/project".into(),
    };
    let binding = Binding::new("checkout", &target).unwrap();
    let connection = Connection {
        binding,
        ssh: None,
        phase: Phase::TestConnecting { reads: Vec::new() },
    };
    let mut connections = Connections {
        lanes: BTreeMap::from([("checkout".into(), connection)]),
        retired: Vec::new(),
    };
    let app = Workspace::default();
    let mut local = Runtime::new(|| {});
    let key = SessionKey {
        scope: Scope {
            project: "boat://checkout/checkout".into(),
            provider: Provider::Codex,
        },
        id: "thread".into(),
    };

    connections
        .submit(&mut local, &app, None, 17, Command::History(key, None))
        .unwrap();

    let Phase::TestConnecting { reads } = &connections.lanes["checkout"].phase else {
        panic!("expected the connection to remain in connecting state")
    };
    let [(request, Command::History(key, None))] = reads.as_slice() else {
        panic!("expected the request to stay queued until SSH connects")
    };
    assert_eq!(*request, 17);
    assert_eq!(key.scope.project, target.checkout_root);
}

#[test]
fn malformed_ssh_scopes_never_fall_back_to_the_local_runtime() {
    let mut connections = Connections::default();
    let app = Workspace::default();
    let mut local = Runtime::new(|| {});
    let error = connections
        .submit(
            &mut local,
            &app,
            None,
            1,
            Command::Open("ssh://checkout".into()),
        )
        .unwrap_err();
    assert!(error.contains("invalid SSH scope"), "{error}");

    let error = connections
        .submit(
            &mut local,
            &app,
            None,
            2,
            Command::Open("ssh://checkout/missing".into()),
        )
        .unwrap_err();
    assert!(error.contains("Could not connect"), "{error}");
}

#[test]
fn forgetting_a_live_machine_retires_its_connection_and_queued_reads() {
    for (provider, submit_before_drain) in [
        (Provider::Codex, false),
        (Provider::Codex, true),
        (Provider::OpenCode, true),
    ] {
        let mut app = Workspace::default();
        let machine = app
            .save_ssh_machine(None, "Workstation", "devbox", None)
            .unwrap();
        let id = app
            .register_ssh_checkout(&machine, "/srv/project", provider)
            .unwrap();
        let target = app.remote.saved.checkouts[&id].native_target().unwrap();
        let lane = super::super::personal_lane(&app, &id, Some(provider));
        let binding = Binding::new(&lane, &target).unwrap();
        let key = SessionKey {
            scope: Scope {
                project: binding.project.clone(),
                provider,
            },
            id: "thread".into(),
        };
        let connection = Connection {
            binding,
            ssh: Some((
                machine.clone(),
                app.remote.saved.ssh_machines[&machine].clone(),
            )),
            phase: Phase::TestConnecting {
                reads: vec![(17, Command::History(key.clone(), None))],
            },
        };
        let mut connections = Connections {
            lanes: BTreeMap::from([(lane.clone(), connection)]),
            retired: Vec::new(),
        };

        app.forget_ssh_machine(&machine).unwrap();
        if submit_before_drain {
            let error = connections
                .submit(
                    &mut Runtime::new(|| {}),
                    &app,
                    None,
                    18,
                    Command::History(key, None),
                )
                .unwrap_err();
            assert!(error.contains("removed"), "{error}");
        }
        let notices = connections.drain(&app);
        assert!(!connections.lanes.contains_key(&lane));
        assert_retired(&notices, &lane, 17, "removed");
        assert!(connections.drain(&app).is_empty());
    }
}

#[test]
fn removing_an_endpoint_before_its_start_error_is_shown_announces_one_disconnect() {
    let mut app = Workspace::default();
    let machine = app
        .save_ssh_machine(None, "Workstation", "devbox", None)
        .unwrap();
    let id = app
        .register_ssh_checkout(&machine, "/srv/project", Provider::Codex)
        .unwrap();
    app.remote
        .saved
        .ssh_machines
        .get_mut(&machine)
        .unwrap()
        .destination
        .clear();
    let mut connections = Connections::default();
    connections.ensure(&app, &id, std::sync::Arc::new(|| {}));
    assert!(matches!(
        connections.status(&id),
        Some(Status::Disconnected(_))
    ));

    app.forget_ssh_machine(&machine).unwrap();
    let notices = connections.drain(&app);
    assert!(
        matches!(notices.as_slice(), [(owner, Notice::Status(Status::Disconnected(message)))] if owner == &id && message.contains("removed"))
    );
    assert!(connections.drain(&app).is_empty());
}

#[test]
fn incomplete_personal_checkouts_never_start_a_boat_connection() {
    fn assert_removed(app: &Workspace, id: &str) {
        assert!(matches!(
            super::super::unavailable(app, id),
            Some(super::super::Blocked::SshRemoved)
        ));
        let mut connections = Connections::default();
        connections.ensure(app, id, std::sync::Arc::new(|| {}));
        assert!(
            matches!(connections.status(id), Some(Status::Disconnected(error)) if error.contains("SSH machine was removed"))
        );
        let notices = connections.drain(app);
        assert!(
            matches!(notices.as_slice(), [(owner, Notice::Status(Status::Disconnected(error)))] if owner == id && error.contains("SSH machine removed"))
        );
        assert!(connections.drain(app).is_empty());
    }

    let mut app = Workspace::default();
    let machine = app
        .save_ssh_machine(None, "Workstation", "devbox", None)
        .unwrap();
    let id = app
        .register_ssh_checkout(&machine, "/srv/project", Provider::Codex)
        .unwrap();
    app.remote.saved.ssh_machines.remove(&machine);
    assert_removed(&app, &id);

    // Each personal identity marker must block an otherwise valid Boat target.
    let mut checkout = app.remote.saved.checkouts.remove(&id).unwrap();
    let personal_project = checkout.source.project.clone();
    let caelum_core::remote::Phase::Ready { machine, .. } = &mut checkout.phase else {
        panic!("expected a registered checkout");
    };
    machine.key.host = Host::Boat;
    checkout.source.repository = "example/project".into();
    assert!(checkout.native_target().is_some());
    for (key, project) in [
        (id.as_str(), "/local/project"),
        ("legacy-slot", personal_project.as_str()),
    ] {
        checkout.source.project = project.into();
        app.remote
            .saved
            .checkouts
            .insert(key.into(), checkout.clone());
        assert_removed(&app, key);
    }
}

#[test]
fn editing_a_saved_ssh_endpoint_retires_queued_work_and_requires_reconnect() {
    assert_retired_on_edit(Provider::Codex, |key| Command::History(key, None));
    assert_retired_on_edit(Provider::OpenCode, |key| Command::Archive(key, true));
    assert_retired_on_edit(Provider::OpenCode, |key| Command::Archive(key, false));
    assert_retired_on_edit(Provider::OpenCode, Command::DeleteSession);
}

fn assert_retired_on_edit(provider: Provider, command: fn(SessionKey) -> Command) {
    let mut app = Workspace::default();
    let machine = app
        .save_ssh_machine(None, "Workstation", "old.example.com", Some(2222))
        .unwrap();
    let checkout = app
        .register_ssh_checkout(&machine, "/srv/project", provider)
        .unwrap();
    let target = app.remote.saved.checkouts[&checkout]
        .native_target()
        .unwrap();
    let id = super::super::personal_lane(&app, &checkout, Some(provider));
    let binding = Binding::new(&id, &target).unwrap();
    let connection = Connection {
        binding,
        ssh: Some((
            machine.clone(),
            app.remote.saved.ssh_machines[&machine].clone(),
        )),
        phase: Phase::TestConnecting { reads: Vec::new() },
    };
    let mut connections = Connections {
        lanes: BTreeMap::from([(id.clone(), connection)]),
        retired: Vec::new(),
    };
    let mut local = Runtime::new(|| {});
    let key = SessionKey {
        scope: Scope {
            project: caelum_core::remote::native::project_key(&id),
            provider,
        },
        id: "ses_remote".into(),
    };
    connections
        .submit(&mut local, &app, None, 17, command(key.clone()))
        .unwrap();

    app.save_ssh_machine(Some(&machine), "Workstation", "new.example.com", Some(2222))
        .unwrap();
    let error = connections
        .submit(&mut local, &app, None, 18, command(key))
        .unwrap_err();
    assert!(error.contains("address changed"), "{error}");
    assert!(!connections.lanes.contains_key(&id));
    assert!(!connections.retired.is_empty());

    let notices = connections.drain(&app);
    assert_retired(&notices, &id, 17, "address changed");
    assert!(connections.drain(&app).is_empty());
}

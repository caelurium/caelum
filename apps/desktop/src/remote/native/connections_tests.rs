use super::{Connection, Connections, Phase};
use caelum_core::{
    application::{Command, Provider, Runtime, Scope, SessionKey, Workspace},
    remote::{
        Host, MachineId,
        native::{Binding, NativeTarget, Notice, Status},
    },
};
use std::collections::BTreeMap;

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
    let mut app = Workspace::default();
    let machine = app
        .save_ssh_machine(None, "Workstation", "devbox", None)
        .unwrap();
    let id = app
        .register_ssh_checkout(&machine, "/srv/project", Provider::Codex)
        .unwrap();
    let target = app.remote.saved.checkouts[&id].native_target().unwrap();
    let binding = Binding::new(&id, &target).unwrap();
    let key = SessionKey {
        scope: Scope {
            project: caelum_core::remote::native::project_key(&id),
            provider: Provider::Codex,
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
            reads: vec![(17, Command::History(key, None))],
        },
    };
    let mut connections = Connections {
        lanes: BTreeMap::from([(id.clone(), connection)]),
        retired: Vec::new(),
    };

    app.forget_ssh_machine(&machine).unwrap();
    let notices = connections.drain(&app);
    assert!(!connections.lanes.contains_key(&id));
    assert!(notices.iter().any(|(owner, notice)| {
        owner == &id
            && matches!(
                notice,
                Notice::Event(event)
                    if matches!(event.as_ref(), caelum_core::application::Event::Completed(17, Err(message)) if message.contains("removed"))
            )
    }));
    assert!(notices.iter().any(|(owner, notice)| {
        owner == &id && matches!(notice, Notice::Status(Status::Disconnected(_)))
    }));
}

#[test]
fn editing_a_saved_ssh_endpoint_retires_queued_work_and_requires_reconnect() {
    let mut app = Workspace::default();
    let machine = app
        .save_ssh_machine(None, "Workstation", "old.example.com", Some(2222))
        .unwrap();
    let id = app
        .register_ssh_checkout(&machine, "/srv/project", Provider::Codex)
        .unwrap();
    let target = app.remote.saved.checkouts[&id].native_target().unwrap();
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
            provider: Provider::Codex,
        },
        id: "thread".into(),
    };
    connections
        .submit(
            &mut local,
            &app,
            None,
            17,
            Command::History(key.clone(), None),
        )
        .unwrap();

    app.save_ssh_machine(Some(&machine), "Workstation", "new.example.com", Some(2222))
        .unwrap();
    let error = connections
        .submit(&mut local, &app, None, 18, Command::History(key, None))
        .unwrap_err();
    assert!(error.contains("address changed"), "{error}");
    assert!(!connections.lanes.contains_key(&id));
    assert!(!connections.retired.is_empty());

    let notices = connections.drain(&app);
    assert!(notices.iter().any(|(owner, notice)| {
        owner == &id
            && matches!(
                notice,
                Notice::Event(event)
                    if matches!(event.as_ref(), caelum_core::application::Event::Completed(17, Err(message)) if message.contains("address changed"))
            )
    }));
    assert!(notices.iter().any(|(owner, notice)| {
        owner == &id
            && matches!(
                notice,
                Notice::Status(Status::Disconnected(message)) if message.contains("address changed")
            )
    }));
    assert!(notices.iter().all(|(_, notice)| !matches!(
        notice,
        Notice::Event(event) if matches!(event.as_ref(), caelum_core::application::Event::Completed(18, _))
    )));
}

use super::*;
use crate::application::{FeedSession, HandoffSource, Provider, Scope, SessionScope, Task};
use std::time::Instant;

fn disk_round_trip(app: &Workspace, path: &std::path::Path) -> Workspace {
    let store = crate::application::Store(path.to_path_buf());
    store.save(&app.snapshot()).unwrap();
    let loaded = store.load().unwrap().expect("saved workspace");
    let mut restored = Workspace::default();
    restored.enable_store(path.to_path_buf());
    let (load, _) = restored.commands().pop().unwrap();
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(loaded)))),
    ));
    restored.projects.clear();
    restored.remote.connection = Connection::SignedOut;
    restored
}

fn personal(app: &mut Workspace, root: &str) -> (String, String, String) {
    let machine = app
        .save_ssh_machine(None, "Workstation", "devbox", None)
        .unwrap();
    let id = app
        .register_ssh_checkout(&machine, root, Provider::Codex)
        .unwrap();
    let project = crate::remote::native::project_key(&id);
    (machine, id, project)
}

#[test]
fn standalone_ssh_sessions_share_a_feed_but_reopen_the_exact_checkout_and_provider() {
    let mut app = Workspace::default();
    let (machine, id, project) = personal(&mut app, "/srv/caelum");
    let other = app
        .save_ssh_machine(None, "Workstation", "other", None)
        .unwrap();
    let mut sessions = Vec::new();
    for root in ["/srv/caelum", "/work/caelum", "/work/feature"] {
        let checkout = app
            .register_ssh_checkout(&machine, root, Provider::OpenCode)
            .unwrap();
        for provider in [Provider::Codex, Provider::OpenCode] {
            let scope = Workspace::personal_scope(&checkout, provider);
            let index = app.new_session(scope.clone());
            app.sessions[index].remote_id = Some("same-provider-id".into());
            app.sessions[index].last_activity = Some(100 - index as u64);
            sessions.push(FeedSession::Local(index));
            assert_eq!(app.session_group(&scope.project), machine);
            assert_eq!(
                app.group_path(&scope.project),
                crate::remote::native::project_key(&checkout)
            );
            assert_eq!(app.worktree_project(&scope.project), scope.project);
            assert_eq!(app.terminal_checkout(&scope.project), scope.project);
            assert_eq!(app.checkout_directory(&scope.project), root);
        }
    }
    let foreign = app
        .register_ssh_checkout(&other, "/srv/caelum", Provider::Codex)
        .unwrap();
    let elsewhere = app.new_session(Workspace::personal_scope(&foreign, Provider::Codex));
    app.preferences.session_scope = SessionScope::CurrentProject;
    assert_eq!(
        app.sidebar_sessions(None, "", false),
        [FeedSession::Local(elsewhere)]
    );
    assert_eq!(app.sidebar_sessions(Some(&project), "", false), sessions);
    assert_eq!(app.personal_session(&id, VmProvider::Codex), Some(0));
    assert_eq!(app.personal_session(&id, VmProvider::OpenCode), Some(1));
    assert!(app.select_checkout(&project));
    assert_eq!(app.selected, Some(0));
    assert_eq!(app.sidebar_sessions(None, "", false), sessions);
    assert_eq!(app.session_feed(None, "/work/caelum", false), [2, 3]);
    assert_eq!(
        app.ssh_checkout_at(&machine, "/srv/caelum"),
        Some(id.as_str())
    );
}

#[test]
fn open_ssh_pairings_take_precedence_over_the_standalone_machine_group() {
    let mut app = Workspace::default();
    let (machine, _, standalone) = personal(&mut app, "/srv/standalone");
    app.projects.push(caelum_protocol::ProjectInfo {
        name: "Linked".into(),
        path: "/linked".into(),
    });
    app.project_roots.insert("/linked".into(), "/main".into());
    let paired = app
        .register_ssh_target(&machine, "/srv/main", Provider::OpenCode, "/linked")
        .unwrap();
    let owner = Workspace::personal_scope(&paired, Provider::OpenCode);
    let sibling = app
        .register_ssh_worktree(&owner.project, "/srv/fix")
        .unwrap();
    for path in [&owner.project, &sibling.project] {
        assert_eq!(app.session_group(path), "/main");
        assert!(!app.feed_includes_project(path, Some(&standalone)));
        assert_eq!(app.worktree_project(path), path);
    }
    app.close_project("/main");
    for path in [&owner.project, &sibling.project] {
        assert!(app.feed_includes_project(path, Some(&standalone)));
        assert_eq!(app.ssh_source(path), Some("/linked"));
    }
}

#[test]
fn restored_checkout_order_and_pins_follow_the_machine_until_its_last_checkout_is_removed() {
    let mut app = Workspace::default();
    let (machine, id, first) = personal(&mut app, "/srv/project");
    let second = app.register_ssh_worktree(&first, "/work/fix").unwrap();
    app.preferences.project_order = vec![first.clone(), "/local".into(), second.project.clone()];
    app.preferences.pinned_projects = vec![second.project.clone(), first];
    let dir = tempfile::tempdir().unwrap();
    let mut app = disk_round_trip(&app, &dir.path().join("workspace.json"));
    app.save_ssh_machine(Some(&machine), "Renamed", "dev@new", None)
        .unwrap();
    let key = app.remote.saved.checkouts[&id]
        .machine()
        .unwrap()
        .key
        .clone();
    assert!(app.remove_remote(&id, Some(&key)));
    let group = app.session_group(&second.project);
    assert_eq!(app.preferences.project_order, [group, "/local"]);
    assert_eq!(app.preferences.pinned_projects, [group]);
    app.forget_ssh_machine(&machine).unwrap();
    assert_eq!(app.preferences.project_order, ["/local"]);
    assert!(app.preferences.pinned_projects.is_empty());
}

#[test]
fn personal_sessions_remain_visible_and_restore_without_local_projects() {
    let mut app = Workspace::default();
    let (machine, id, project) = personal(&mut app, "/srv/project");
    let index = app.new_session(Scope {
        project: project.clone(),
        provider: Provider::Codex,
    });
    app.sessions[index].draft = "unsent personal draft".into();
    app.remote.saved.selected = Some(id.clone());

    if let crate::remote::Phase::Ready { machine, .. } =
        &mut app.remote.saved.checkouts.get_mut(&id).unwrap().phase
    {
        machine.state = "stopped".into();
    }
    assert!(
        app.can_open_vm_session(&id),
        "a saved personal checkout reopens without waiting for a power lifecycle"
    );

    assert!(app.projects.is_empty());
    assert!(app.project_is_open(&project));
    assert_eq!(
        app.session_worktree(&app.sessions[index]),
        Some("project"),
        "personal identities use the checkout folder, not the machine name twice"
    );
    assert_eq!(
        app.available_providers(Some(&project)),
        [Provider::Codex],
        "personal checkouts use the native Codex lane"
    );
    let runner = format!("{project}/opencode");
    assert_eq!(
        app.available_providers(Some(&runner)),
        [Provider::OpenCode],
        "personal checkouts use the native /opencode lane"
    );
    assert_eq!(app.session_feed(None, "", false), [index]);
    assert_eq!(
        app.dashboard_sessions("", false),
        [FeedSession::Local(index)]
    );
    app.remote
        .saved
        .checkouts
        .get_mut(&id)
        .unwrap()
        .thread
        .draft = "not a managed chat".into();
    assert_eq!(
        app.dashboard_sessions("", false),
        [FeedSession::Local(index)],
        "personal checkouts never surface a managed Boat/Pi chat row"
    );

    app.projects.push(caelum_protocol::ProjectInfo {
        name: "Local".into(),
        path: "/local".into(),
    });
    app.active_project = Some("/local".into());
    app.close_project("/local");
    assert!(app.projects.is_empty());
    assert_eq!(app.session_feed(None, "", false), [index]);

    app.preferences.session_scope = SessionScope::CurrentProject;
    app.remote.saved.selected = None;
    assert_eq!(
        app.session_feed(None, "", false),
        [index],
        "a personal checkout needs no local current project"
    );

    app.remote.saved.selected = Some(id);
    let snapshot = Box::new(app.snapshot());
    let mut restored = Workspace::default();
    restored.enable_store("/unused-in-reducer-test".into());
    let (load, _) = restored.commands().pop().unwrap();
    restored.apply(Event::Completed(load, Ok(Reply::Snapshot(Some(snapshot)))));
    assert_eq!(restored.sessions.len(), 1);
    assert_eq!(restored.sessions[0].draft, "unsent personal draft");
    assert_eq!(
        restored.remote.saved.ssh_machines[&machine].destination,
        "devbox"
    );
    assert!(restored.project_is_open(&project));
    assert_eq!(restored.session_feed(None, "", false), [0]);
    assert!(restored
        .commands()
        .iter()
        .all(|(_, command)| !matches!(command, Command::Remote(_))));
}

#[test]
fn selecting_and_using_a_personal_checkout_never_issues_boat_operations() {
    let mut app = Workspace::default();
    let (_, id, project) = personal(&mut app, "/srv/project");

    app.select_remote(&id);
    app.check_vm_destination(&id, project.clone());
    assert!(!app.remote.branch_checks.contains_key(&id));
    app.refresh_remote(&id);
    app.power_remote(&id, true);
    app.set_vm_lifetime(&id, crate::remote::Lifetime::Hour);
    assert!(!app.can_set_vm_lifetime(&id));
    assert!(app.monitor_remote(Some(&id), Instant::now()).is_none());
    assert!(!app.send_remote(&id, "hello"));
    app.follow_remote(&id);
    app.interrupt_remote(&id);
    app.review_remote(&id);
    assert!(!app.new_vm_session(&id, crate::remote::VmProvider::Pi));
    assert!(!app.can_switch_vm_thread(&id));
    assert!(!app.can_start_vm_session(&id));
    assert!(
        app.run_checkout_command(project.clone(), "touch /tmp/personal".into())
            .is_none(),
        "native checkout commands never run on the laptop"
    );
    assert!(!app.stop_checkout_command(&project));

    app.home.draft.project = Some(project.clone());
    assert_eq!(
        app.handoff_blocker(HandoffSource::HomeDraft),
        Some("Choose an open local session.")
    );
    assert!(!app.begin_vm_handoff(HandoffSource::HomeDraft));

    app.show_templates(Some(crate::templates::Target::Checkout(project)));
    let commands = app.commands();
    assert!(
        commands
            .iter()
            .all(|(_, command)| !matches!(command, Command::Remote(_))),
        "{commands:?}"
    );
    assert!(
        commands
            .iter()
            .any(|(_, command)| matches!(command, Command::Task(Task::Templates { .. }))),
        "{commands:?}"
    );
    app.show_templates(Some(crate::templates::Target::Boat(id.clone())));
    assert!(
        app.commands().is_empty(),
        "Boat template reads are unavailable for personal checkouts"
    );
}

#[test]
fn personal_turn_and_reconnect_do_not_fall_back_to_boat() {
    let mut app = Workspace::default();
    let (machine, id, project) = personal(&mut app, "/srv/project");
    let scope = Scope {
        project: project.clone(),
        provider: Provider::Codex,
    };
    let index = app.new_session(scope.clone());

    assert!(app.send(index, "hello".into()));
    let commands = app.commands();
    assert!(commands
        .iter()
        .any(|(_, c)| matches!(c, Command::Start(owner, _) if owner == &scope)));

    app.sessions[index].draft = "keep me".into();
    for event in app.native_connection_lost(&project) {
        app.apply(event);
    }
    assert_eq!(app.sessions[index].draft, "keep me");
    assert!(app.commands().is_empty());
    app.native_connected(&project);
    let reconnect = app.commands();
    assert!(reconnect
        .iter()
        .any(|(_, c)| matches!(c, Command::List(owner) if owner == &scope)));
    assert!(commands
        .iter()
        .chain(&reconnect)
        .all(|(_, c)| !matches!(c, Command::Remote(_))));
    assert_eq!(app.sessions[index].failed_prompt.as_deref(), Some("hello"));
    assert_eq!(app.sessions[index].draft, "keep me");
    assert_eq!(
        app.remote.saved.checkouts[&id].ssh_machine_id(),
        Some(machine.as_str())
    );
}

#[test]
fn boat_account_changes_preserve_personal_checkouts_and_drafts() {
    let mut app = Workspace::default();
    let (machine, id, project) = personal(&mut app, "/srv/project");
    let index = app.new_session(Scope {
        project,
        provider: Provider::Codex,
    });
    app.sessions[index].draft = "survives account change".into();

    app.connect_boat("boat-key".into());
    let (request, command) = app.commands().pop().unwrap();
    assert!(matches!(
        command,
        Command::Remote(crate::remote::Operation::Connect(_))
    ));
    app.apply(Event::Completed(
        request,
        Ok(Reply::Remote(crate::remote::Outcome::Inventory(
            crate::remote::Inventory {
                account_label: None,
                account: "another-account".into(),
                machines: Vec::new(),
            },
        ))),
    ));
    assert!(app.remote.saved.checkouts.contains_key(&id));
    assert!(app.remote.saved.ssh_machines.contains_key(&machine));
    assert_eq!(app.sessions[index].draft, "survives account change");
    assert_eq!(app.session_feed(None, "", false), [index]);
    assert!(app.commands().is_empty());
}

#[test]
fn same_root_on_two_hosts_restores_as_two_identities() {
    let mut app = Workspace::default();
    let first_machine = app.save_ssh_machine(None, "First", "first", None).unwrap();
    let second_machine = app
        .save_ssh_machine(None, "Second", "second", None)
        .unwrap();
    let first = app
        .register_ssh_checkout(&first_machine, "/srv/project", Provider::Codex)
        .unwrap();
    let second = app
        .register_ssh_checkout(&second_machine, "/srv/project", Provider::Codex)
        .unwrap();
    assert_ne!(first, second);
    let first_project = crate::remote::native::project_key(&first);
    let second_project = crate::remote::native::project_key(&second);
    assert_ne!(first_project, second_project);
    assert_eq!(
        app.native_checkout(&first_project)
            .map(|c| c.ssh_machine_id()),
        Some(Some(first_machine.as_str()))
    );
    assert_eq!(
        app.native_checkout(&second_project)
            .map(|c| c.ssh_machine_id()),
        Some(Some(second_machine.as_str()))
    );

    let snapshot = Box::new(app.snapshot());
    let mut restored = Workspace::default();
    restored.enable_store("/unused-in-reducer-test".into());
    let (load, _) = restored.commands().pop().unwrap();
    restored.apply(Event::Completed(load, Ok(Reply::Snapshot(Some(snapshot)))));
    assert!(restored.remote.saved.checkouts.contains_key(&first));
    assert!(restored.remote.saved.checkouts.contains_key(&second));
    assert_eq!(restored.remote.saved.checkouts.len(), 2);
}

#[test]
fn personal_provider_and_drafts_survive_disk_round_trip_with_two_providers() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.json");
    let mut app = Workspace::default();
    let machine = app
        .save_ssh_machine(None, "build-box", "dev@example.test", Some(2222))
        .unwrap();
    let id = app
        .register_ssh_checkout(&machine, "/srv/caelum", Provider::Codex)
        .unwrap();
    app.register_ssh_checkout(&machine, "/srv/caelum", Provider::OpenCode)
        .unwrap();
    let codex_project = crate::remote::native::project_key(&id);
    let opencode_project = crate::remote::native::project_key(&format!("{id}/opencode"));
    let codex = app.new_session(Scope {
        project: codex_project,
        provider: Provider::Codex,
    });
    app.sessions[codex].draft = "codex draft".into();
    let opencode = app.new_session(Scope {
        project: opencode_project,
        provider: Provider::OpenCode,
    });
    app.sessions[opencode].draft = "opencode draft".into();
    app.select(codex);
    assert_eq!(app.personal_provider(&id), Some(VmProvider::Codex));
    assert!(
        app.remote.saved.checkouts[&id].opencode_runner,
        "Codex selection must not disable the eligible OpenCode lane"
    );

    let mut restored = disk_round_trip(&app, &path);
    assert!(restored.projects.is_empty());
    assert!(matches!(restored.remote.connection, Connection::SignedOut));
    assert_eq!(
        restored.remote.saved.ssh_providers.get(&id),
        Some(&VmProvider::Codex)
    );
    assert_eq!(restored.personal_provider(&id), Some(VmProvider::Codex));
    let codex = restored.personal_session(&id, VmProvider::Codex).unwrap();
    assert_eq!(restored.sessions[codex].draft, "codex draft");
    assert!(restored.sessions.iter().any(|session| {
        session.scope.provider == Provider::OpenCode && session.draft == "opencode draft"
    }));
    assert!(restored
        .commands()
        .iter()
        .all(|(_, command)| !matches!(command, Command::Remote(_))));

    let opencode = restored
        .sessions
        .iter()
        .position(|session| session.scope.provider == Provider::OpenCode)
        .unwrap();
    restored.select(opencode);
    assert_eq!(restored.personal_provider(&id), Some(VmProvider::OpenCode));
    restored
        .save_ssh_machine(Some(&machine), "Builder", "dev@builder.local", Some(2223))
        .unwrap();

    let mut reloaded = disk_round_trip(&restored, &path);
    assert_eq!(
        reloaded.ssh_checkout_at(&machine, "/srv/caelum"),
        Some(id.as_str())
    );
    let endpoint = &reloaded.remote.saved.ssh_machines[&machine];
    assert_eq!(endpoint.destination, "dev@builder.local");
    assert_eq!(endpoint.port, Some(2223));
    assert_eq!(
        reloaded.remote.saved.ssh_providers.get(&id),
        Some(&VmProvider::OpenCode)
    );
    assert_eq!(reloaded.personal_provider(&id), Some(VmProvider::OpenCode));
    let opencode = reloaded
        .personal_session(&id, VmProvider::OpenCode)
        .unwrap();
    assert_eq!(reloaded.sessions[opencode].draft, "opencode draft");
    assert!(reloaded.sessions.iter().any(|session| {
        session.scope.provider == Provider::Codex && session.draft == "codex draft"
    }));
    assert!(reloaded
        .commands()
        .iter()
        .all(|(_, command)| !matches!(command, Command::Remote(_))));
}

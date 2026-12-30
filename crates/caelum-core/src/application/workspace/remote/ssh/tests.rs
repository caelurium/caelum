use super::*;
use crate::{
    application::{Provider, Scope},
    remote::{native::project_key, Checkout, Host, Saved, SshMachine},
};

fn save(app: &mut Workspace, name: &str, destination: &str) -> String {
    app.save_ssh_machine(None, name, destination, Some(2222))
        .unwrap()
}

fn checkout<'a>(app: &'a Workspace, id: &'a str) -> &'a Checkout {
    &app.remote.saved.checkouts[id]
}

#[test]
fn machines_can_be_added_and_edited_without_changing_checkout_identity() {
    let mut app = Workspace::default();
    let machine = save(&mut app, "Workstation", "devbox");
    let id = app
        .register_ssh_checkout(&machine, "/srv/project", Provider::Codex)
        .unwrap();
    let project = checkout(&app, &id).source.project.clone();
    assert_eq!(project, project_key(&id));
    assert!(app.projects.iter().all(|p| p.path != project));

    let edited = app
        .save_ssh_machine(
            Some(&machine),
            "Renamed",
            "ubuntu@devbox.example.com",
            Some(2200),
        )
        .unwrap();
    assert_eq!(edited, machine);
    assert_eq!(
        app.remote.saved.ssh_machines[&machine],
        SshMachine {
            name: "Renamed".into(),
            destination: "ubuntu@devbox.example.com".into(),
            port: Some(2200),
        }
    );
    assert_eq!(checkout(&app, &id).source.project, project);
    assert_eq!(checkout(&app, &id).machine().unwrap().name, "Renamed");
    assert_eq!(
        app.register_ssh_checkout(&machine, "/srv/project/", Provider::Codex)
            .unwrap(),
        id
    );
    let restored: Saved =
        serde_json::from_value(serde_json::to_value(&app.remote.saved).unwrap()).unwrap();
    assert_eq!(
        restored.ssh_machines[&machine].destination,
        "ubuntu@devbox.example.com"
    );
    assert_eq!(restored.checkouts[&id].source.project, project);
    assert!(app.commands().is_empty());
}

#[test]
fn saving_while_the_workspace_loads_does_not_lose_either_host() {
    use crate::application::{Event, Reply};

    let mut saved = Workspace::default();
    let first = save(&mut saved, "First", "first");
    let mut app = Workspace::default();
    app.enable_store("unused-in-reducer-test".into());
    let (load, _) = app.commands().pop().unwrap();
    assert!(app
        .save_ssh_machine(None, "Second", "second", None)
        .is_err());
    app.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(saved.snapshot())))),
    ));
    let second = save(&mut app, "Second", "second");
    let machines = app.snapshot().remote.ssh_machines;
    assert_eq!(machines[&first].destination, "first");
    assert_eq!(machines[&second].destination, "second");
}

#[test]
fn registration_rejects_unknown_machines_and_non_absolute_roots() {
    let mut app = Workspace::default();
    let machine = save(&mut app, "Workstation", "devbox");
    assert!(app
        .register_ssh_checkout("missing", "/srv/project", Provider::Codex)
        .is_err());
    assert!(app
        .register_ssh_checkout(&machine, "srv/project", Provider::Codex)
        .is_err());
    assert!(app
        .register_ssh_checkout(&machine, "/srv/../project", Provider::Codex)
        .is_err());
    assert!(app
        .save_ssh_machine(Some("missing"), "Name", "devbox", None)
        .is_err());
    assert!(app.commands().is_empty());
}

#[test]
fn a_group_only_resolves_through_exact_pairings_on_the_selected_machine() {
    use crate::application::{Access, Binding, ProjectGroup};
    let mut app = Workspace::default();
    let host = save(&mut app, "Aegis", "aegis");
    let other = save(&mut app, "Other", "other");
    let group = ProjectGroup {
        worktree: "/src/caelum".into(),
        projects: vec![Binding {
            worktree: "/src/nova".into(),
            access: Access::Write,
        }],
    };
    app.register_ssh_target(&host, "/srv/caelum", Provider::Codex, "/src/caelum")
        .unwrap();
    let foreign = app
        .register_ssh_target(&other, "/srv/nova", Provider::Codex, "/src/nova")
        .unwrap();
    assert!(app
        .resolve_group(&group, Some(&host), Provider::OpenCode)
        .is_err());
    app.register_ssh_target(&host, "/work/nova-main", Provider::Codex, "/src/nova")
        .unwrap();
    let resolved = app
        .resolve_group(&group, Some(&host), Provider::OpenCode)
        .unwrap();
    let scope = Scope {
        project: resolved.worktree.clone(),
        provider: Provider::OpenCode,
    };
    app.validate_projects(&scope, &resolved.projects).unwrap();
    assert_eq!(
        app.physical_group(&scope.project, &resolved.projects)
            .projects[0]
            .worktree,
        "/work/nova-main"
    );
    assert_eq!(
        app.resolve_group(&resolved, None, Provider::Codex).unwrap(),
        group
    );
    let mut members = resolved.projects;
    members[0].worktree = Workspace::member_scope(&foreign, Provider::OpenCode).project;
    assert!(app.validate_projects(&scope, &members).is_err());
}

#[test]
fn codex_and_opencode_share_one_ready_personal_checkout() {
    let mut app = Workspace::default();
    let machine = save(&mut app, "Workstation", "devbox");
    let id = app
        .register_ssh_checkout(&machine, "/srv/project", Provider::Codex)
        .unwrap();
    {
        let c = checkout(&app, &id);
        assert!(matches!(c.phase, Phase::Ready { .. }));
        assert_eq!(c.machine().unwrap().key.host, Host::Ssh);
        assert_eq!(c.machine().unwrap().key.id, machine);
        assert_eq!(c.ssh_machine_id(), Some(machine.as_str()));
        assert_eq!(c.root.as_deref(), Some("/srv/project"));
        assert_eq!(c.source.repository, "/srv/project");
        assert!(c.source.publish.is_none());
        assert!(c.source.published_tip.is_none());
        assert!(c.branch().is_none());
        assert!(!c.opencode_runner);
        assert_eq!(c.native_target().unwrap().root().unwrap(), "/srv/project");
    }

    let reopened = app
        .register_ssh_checkout(&machine, "/srv/project", Provider::OpenCode)
        .unwrap();
    assert_eq!(reopened, id);
    assert_eq!(app.personal_provider(&id), Some(VmProvider::OpenCode));
    let same = app
        .register_ssh_checkout(&machine, "/srv/project", Provider::Codex)
        .unwrap();
    assert_eq!(same, id);
    assert_eq!(app.remote.saved.checkouts.len(), 1);
    assert!(checkout(&app, &id).opencode_runner);
    assert_eq!(
        app.personal_provider(&id),
        Some(VmProvider::Codex),
        "an explicit Codex choice must win without disabling OpenCode"
    );
    assert_eq!(checkout(&app, &id).thread.provider, VmProvider::Codex);
    assert!(app.can_open_vm_session(&id));
    assert!(app
        .open_runner_lead(&id, crate::remote::native::SessionIntent::Reopen)
        .is_some());
    let _ = app.commands();
}

#[test]
fn saved_checkout_containers_reopen_at_the_project_or_workspace_child() {
    use crate::application::{Event, Reply};

    let mut app = Workspace::default();
    let machine = save(&mut app, "Workbench", "dev@workbench");
    let project = "/projects/caelum";
    let id = app
        .register_ssh_target(&machine, "/old/path", Provider::OpenCode, project)
        .unwrap();
    let scope = Workspace::personal_scope(&id, Provider::OpenCode);
    let draft = app.new_session(scope.clone());
    app.sessions[draft].draft = "keep my draft".into();
    let another = save(&mut app, "Other", "dev@other");
    let blank = app
        .register_ssh_checkout(&another, "/old/path", Provider::Codex)
        .unwrap();
    let parent = "/Users/dev/.caelum/checkouts";
    for key in [&id, &blank] {
        let record = app.remote.saved.checkouts.get_mut(key).unwrap();
        record.root = Some(parent.into());
        record.source.repository = parent.into();
    }
    let mut restored = Workspace::default();
    restored.enable_store("unused-in-reducer-test".into());
    let (load, _) = restored.commands().pop().unwrap();
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(app.snapshot())))),
    ));

    let root = checkout(&restored, &id)
        .native_target()
        .unwrap()
        .checkout_root;
    assert!(root.starts_with(&format!("{parent}/caelum-")));
    assert_eq!(restored.ssh_checkout_at(&machine, &root), Some(id.as_str()));
    assert_eq!(restored.ssh_source(&scope.project), Some(project));
    assert!(restored
        .sessions
        .iter()
        .any(|s| s.scope == scope && s.draft == "keep my draft"));
    assert_eq!(
        checkout(&restored, &blank)
            .native_target()
            .unwrap()
            .checkout_root,
        format!("{parent}/workspace")
    );
    assert!(restored
        .register_ssh_checkout(&machine, parent, Provider::Codex)
        .is_err());
}

#[test]
fn a_saved_parent_and_child_share_the_existing_checkout_after_restore() {
    use crate::remote::native::SshCheckoutSource;

    let mut app = Workspace::default();
    let machine = save(&mut app, "Workbench", "dev@workbench");
    let project = "/projects/caelum";
    let parent = "/Users/dev/.caelum/checkouts";
    let leaf = SshCheckoutSource::Project(project.into()).leaf();
    let root = format!("{parent}/{leaf}");
    let child = app
        .register_ssh_target(&machine, &root, Provider::Codex, project)
        .unwrap();
    let first = app.new_session(Workspace::personal_scope(&child, Provider::Codex));
    app.sessions[first].draft = "original draft".into();
    let old = app
        .register_ssh_target(&machine, "/old/path", Provider::OpenCode, project)
        .unwrap();
    let scope = Workspace::personal_scope(&old, Provider::OpenCode);
    let second = app.new_session(scope.clone());
    app.sessions[second].draft = "draft from the picker".into();
    app.preferences.pinned_projects.push(scope.project.clone());
    app.home_select_project(scope.project);
    let mut snapshot = app.snapshot();
    let invalid = snapshot.remote.checkouts.get_mut(&old).unwrap();
    invalid.root = None;
    invalid.source.repository = parent.into();
    snapshot.repair_ssh_checkouts();

    let target = Workspace::personal_scope(&child, Provider::OpenCode);
    assert_eq!(snapshot.preferences.pinned_projects, [machine.as_str()]);
    assert_eq!(snapshot.remote.checkouts.len(), 1);
    assert!(snapshot.remote.checkouts[&child].opencode_runner);
    assert_eq!(snapshot.remote.ssh_sources[&child].project, project);
    assert_eq!(
        snapshot.remote.ssh_checkout_at(&machine, &root),
        Some(child.as_str())
    );
    assert_eq!(snapshot.home.project.as_ref(), Some(&target.project));
    assert_eq!(snapshot.sessions[first].draft, "original draft");
    assert_eq!(snapshot.sessions[second].draft, "draft from the picker");
    assert_eq!(snapshot.sessions[second].scope, target);
}

#[test]
fn roots_are_independent_across_machines_and_same_named_directories() {
    let mut app = Workspace::default();
    let first = save(&mut app, "First", "first");
    let second = save(&mut app, "Second", "second");
    let first_root = app
        .register_ssh_checkout(&first, "/srv/project", Provider::Codex)
        .unwrap();
    let other_machine = app
        .register_ssh_checkout(&second, "/srv/project", Provider::Codex)
        .unwrap();
    let nested = app
        .register_ssh_checkout(&first, "/srv/other/project", Provider::Codex)
        .unwrap();
    let case = app
        .register_ssh_checkout(&first, "/srv/Project", Provider::Codex)
        .unwrap();
    let mut ids = vec![first_root, other_machine, nested, case];
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4);
    assert_eq!(app.remote.saved.checkouts.len(), 4);
    assert_eq!(checkout(&app, &ids[0]).source.project, project_key(&ids[0]));
    assert!(app.commands().is_empty());
}

#[test]
fn project_targets_are_exact_per_host_and_survive_restart_and_repair() {
    let mut app = Workspace::default();
    let first = save(&mut app, "First", "first");
    let second = save(&mut app, "Second", "second");
    let project = "/repos/a/work";
    let other = "/repos/b/work";
    let a = app
        .register_ssh_target(&first, "/srv/a", Provider::OpenCode, project)
        .unwrap();
    let child = app
        .register_ssh_worktree(&project_key(&format!("{a}/opencode")), "/srv/feature")
        .unwrap();
    assert_eq!(child.provider, Provider::OpenCode);
    app.register_ssh_target(&first, "/srv/a", Provider::Codex, project)
        .unwrap();
    let b = app
        .register_ssh_target(&first, "/srv/b", Provider::Codex, other)
        .unwrap();
    let c = app
        .register_ssh_target(&second, "/srv/a", Provider::Codex, project)
        .unwrap();
    let saved = serde_json::to_string(&app.snapshot().remote).unwrap();
    let mut restored = Workspace::default();
    restored.remote.saved = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        restored.ssh_source(&project_key(&format!("{a}/opencode"))),
        Some(project)
    );
    assert_eq!(restored.ssh_target(&first, project), Some(a.as_str()));
    assert_eq!(restored.ssh_source(&child.project), Some(project));
    assert_eq!(restored.ssh_target(&first, other), Some(b.as_str()));
    assert_eq!(restored.ssh_target(&second, project), Some(c.as_str()));
    assert_eq!(restored.ssh_target(&second, other), None);
    restored
        .register_ssh_target(&first, "/srv/b", Provider::Codex, project)
        .unwrap();
    assert_eq!(restored.ssh_target(&first, project), Some(b.as_str()));
    assert_eq!(restored.ssh_source(&project_key(&a)), None);
    assert_eq!(restored.ssh_checkout_at(&first, "/srv/a"), Some(a.as_str()));
    assert_eq!(restored.ssh_target(&first, other), None);
    restored.forget_ssh_machine(&first).unwrap();
    assert_eq!(restored.remote.saved.ssh_sources.len(), 1);
    assert_eq!(restored.ssh_target(&second, project), Some(c.as_str()));
}

#[test]
fn forgetting_a_personal_machine_is_local_and_scoped() {
    let mut app = Workspace::default();
    let first = save(&mut app, "First", "first");
    let second = save(&mut app, "Second", "second");
    let first_a = app
        .register_ssh_checkout(&first, "/srv/a", Provider::Codex)
        .unwrap();
    let first_b = app
        .register_ssh_checkout(&first, "/srv/b", Provider::OpenCode)
        .unwrap();
    let second_checkout = app
        .register_ssh_checkout(&second, "/srv/a", Provider::Codex)
        .unwrap();
    let project = project_key(&first_a);
    let session = app.new_session(Scope {
        project: project.clone(),
        provider: Provider::Codex,
    });
    app.sessions[session].draft = "local draft".into();
    app.home_select_project(project_key(&format!("{first_b}/opencode")));
    app.home.draft.text = "Unsent Home draft".into();
    let home = app.home.generation();
    let _ = app.commands();

    let key = checkout(&app, &first_a).machine().unwrap().key.clone();
    assert!(app.remove_remote(&first_a, Some(&key)));
    assert!(app.commands().is_empty());
    assert!(!app.remote.saved.ssh_providers.contains_key(&first_a));
    assert!(!app.remote.saved.checkouts.contains_key(&first_a));
    assert!(app.remote.saved.checkouts.contains_key(&first_b));
    assert!(app.remote.saved.checkouts.contains_key(&second_checkout));
    assert_eq!(app.home.draft.text, "Unsent Home draft");

    app.forget_ssh_machine(&first).unwrap();
    assert!(app.commands().is_empty());
    assert!(!app.remote.saved.ssh_machines.contains_key(&first));
    assert!(!app.remote.saved.checkouts.contains_key(&first_b));
    assert!(app.remote.saved.checkouts.contains_key(&second_checkout));
    assert!(app.remote.saved.ssh_machines.contains_key(&second));
    assert!(app.home.draft.project.is_none());
    assert!(app.home.draft.text.is_empty());
    assert!(app.home.generation() > home);
    assert!(app.sessions[session].forgotten());
    assert_eq!(app.sessions[session].scope.project, project);
    assert_eq!(app.sessions[session].draft, "local draft");
    assert!(app.forget_ssh_machine(&first).is_err());
}

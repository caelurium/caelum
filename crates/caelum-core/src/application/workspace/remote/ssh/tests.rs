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

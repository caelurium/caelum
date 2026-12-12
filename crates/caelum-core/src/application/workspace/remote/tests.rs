mod handoff;
mod native;
mod personal;
mod templates;

use crate::{
    application::{Command, Event, Reply, Workspace},
    remote::{native::SessionIntent, *},
};

fn source() -> Source {
    Source {
        publish: None,
        published_tip: Some("a".repeat(40)),
        project: "/local/project".into(),
        repository: "example/project".into(),
        account: "owner".into(),
        base: "main".into(),
        environment: None,
    }
}
fn created(app: &mut Workspace) -> (String, u64, Plan) {
    app.remote.picker = Some(Picker::Ready(source()));
    let id = app
        .create_remote(Size::Small, Lifetime::HalfHour, VmProvider::Codex)
        .unwrap();
    let (req, Command::Remote(Operation::Create(_, plan))) = app.commands().pop().unwrap() else {
        panic!()
    };
    (id, req, plan)
}
fn machine(id: &str) -> Machine {
    Machine {
        key: MachineId {
            host: Host::Boat,
            account: "owner".into(),
            id: id.into(),
        },
        name: "dev".into(),
        state: "idle".into(),
        auto_stop_unix: None,
    }
}

fn prepared_vm(machine: Machine, branch: impl Into<String>) -> Outcome {
    Outcome::Prepared {
        machine,
        branch: branch.into(),
        root: "/workspace/checkout".into(),
    }
}

#[test]
fn vm_feed_scopes_and_sorts_drafts_with_local_sessions_without_reordering_on_switch() {
    use crate::application::{FeedSession, Provider, Scope, SessionScope};

    let mut app = Workspace::default();
    for path in ["/root", "/other"] {
        app.projects.push(caelum_protocol::ProjectInfo {
            name: path.into(),
            path: path.into(),
        });
        let i = app.new_session(Scope {
            project: path.into(),
            provider: Provider::Codex,
        });
        app.sessions[i].last_activity = Some(100);
    }
    app.project_roots.insert(source().project, "/root".into());
    let (id, req, _) = created(&mut app);
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(prepared_vm(machine("vm"), "feat/boat"))),
    ));
    let prior = app.selected_feed_session().unwrap();
    let c = app.remote.saved.checkouts.get_mut(&id).unwrap();
    c.thread.draft = "Réviser le plan".into();
    c.thread.last_activity = None; // A checkout restored from an older snapshot.
    assert!(app.new_vm_session(&id, VmProvider::Codex));
    let fresh = app.selected_feed_session().unwrap();

    app.preferences.session_scope = SessionScope::CurrentProject;
    let expected = [fresh.clone(), FeedSession::Local(0), prior.clone()];
    assert_eq!(app.sidebar_sessions(None, "", false), expected);
    assert_eq!(
        app.sidebar_sessions(None, "feat/boat", false),
        [fresh.clone(), prior.clone()]
    );
    assert_eq!(
        app.sidebar_sessions(None, "RÉVISER", false),
        std::slice::from_ref(&prior)
    );
    assert_eq!(
        app.sidebar_sessions(Some("/other"), "", false),
        [FeedSession::Local(1)]
    );
    assert!(app.sidebar_sessions(None, "", true).is_empty());

    let switcher = |app: &Workspace, query: &str| {
        app.switcher_sessions(query)
            .map(|(id, ..)| id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        switcher(&app, "réviser /root dev workspace/checkout codex"),
        std::slice::from_ref(&prior)
    );
    assert_eq!(switcher(&app, "/other"), [FeedSession::Local(1)]);
    assert!(app.overview_sessions("").is_empty());
    app.remote
        .saved
        .checkouts
        .get_mut(&id)
        .unwrap()
        .thread
        .begin_submission();
    assert_eq!(app.overview_sessions(""), std::slice::from_ref(&fresh));
    // A busy VM can be revisited, but not switched to a parked editor.
    assert_eq!(switcher(&app, "feat/boat"), std::slice::from_ref(&fresh));
    assert!(switcher(&app, "réviser").is_empty());
    app.remote
        .saved
        .checkouts
        .get_mut(&id)
        .unwrap()
        .thread
        .finish_turn();

    let FeedSession::Vm(link) = &prior else {
        panic!()
    };
    assert!(app.open_vm_thread(link));
    assert_eq!(app.selected_feed_session().as_ref(), Some(&prior));
    assert_eq!(app.sidebar_sessions(None, "", false), expected);
    app.remote
        .saved
        .checkouts
        .get_mut(&id)
        .unwrap()
        .thread
        .begin_submission();
    assert_eq!(
        app.sidebar_sessions(None, "", false),
        [prior.clone(), fresh.clone(), FeedSession::Local(0)]
    );
    app.sessions[0].conversation.set_working(true);
    assert_eq!(
        app.sidebar_sessions(None, "", false),
        [FeedSession::Local(0), prior.clone(), fresh]
    );
    app.remote
        .saved
        .checkouts
        .get_mut(&id)
        .unwrap()
        .thread
        .finish_turn();
    app.sessions[0].conversation.set_working(false);
    assert_eq!(app.sidebar_sessions(None, "", false), expected);
    app.preferences.session_scope = SessionScope::AllProjects;
    assert_eq!(app.sidebar_sessions(None, "", false).len(), 4);
    app.close_project("/root");
    assert_eq!(
        app.sidebar_sessions(None, "", false),
        [FeedSession::Local(1)]
    );
    assert!(link.resolve(&app.remote.saved).is_some());
}

#[test]
fn attaching_reopens_a_chat_but_the_launcher_starts_one_on_the_verified_checkout() {
    use crate::application::Provider;
    let mut app = Workspace::default();
    let vm = machine("vm");
    app.remote.inventory = Some(Inventory {
        account: vm.key.account.clone(),
        machines: vec![vm.clone()],
    });
    let attach = |app: &mut Workspace, intent| {
        app.remote.picker = Some(Picker::Ready(source()));
        app.attach_remote(vm.clone(), intent)
    };
    let prepared = |app: &mut Workspace| {
        let cmds = app.commands();
        let [(req, Command::Remote(Operation::Prepare(t, _, None)))] = cmds.as_slice() else {
            panic!("{cmds:?}")
        };
        assert_eq!(t.machine, vm.key);
        app.apply(Event::Completed(
            *req,
            Ok(Reply::Remote(prepared_vm(vm.clone(), "existing"))),
        ));
    };
    let id = attach(&mut app, SessionIntent::New).unwrap();
    assert!(attach(&mut app, SessionIntent::New).is_none());
    prepared(&mut app);
    app.remote
        .saved
        .checkouts
        .get_mut(&id)
        .unwrap()
        .thread
        .draft = "Unsent".into();
    assert_eq!(attach(&mut app, SessionIntent::Reopen), Some(id.clone()));
    prepared(&mut app);
    let original = app.remote.saved.checkouts[&id].thread.clone();
    assert_eq!(original.draft, "Unsent");
    assert_eq!(original.provider, VmProvider::Codex);
    app.remote.picker = Some(Picker::Ready(Source {
        repository: "example/different".into(),
        ..source()
    }));
    assert!(app.attach_remote(vm.clone(), SessionIntent::New).is_none());
    assert_eq!(attach(&mut app, SessionIntent::New), Some(id.clone()));
    assert!(app.open_vm_session(&id, SessionIntent::New).is_none());
    let cmds = app.commands();
    let [(req, Command::Remote(Operation::MatchCheckout(project, target, None)))] = cmds.as_slice()
    else {
        panic!("{cmds:?}")
    };
    assert_eq!(project, &source().project);
    assert_eq!(target.machine, vm.key);
    app.apply(Event::Completed(
        *req,
        Ok(Reply::Remote(prepared_vm(vm.clone(), "main"))),
    ));
    let index = app.open_vm_session(&id, SessionIntent::New).unwrap();
    let c = &app.remote.saved.checkouts[&id];
    assert_eq!(c.thread, original);
    assert!(c.other_threads.is_empty());
    assert_eq!(app.sessions[index].scope.provider, Provider::Codex);
    assert!(app.sessions[index].remote_id.is_none() && app.sessions[index].draft.is_empty());
    assert!(app.commands().is_empty());
}

#[test]
fn pending_vm_plans_preserve_old_timers_and_require_explicit_manual_stop() {
    use serde_json::{json, Value};
    let mut plan = json!({"token":"attempt","branch":"feature","size":"Small","minutes":120});
    let read = |v: &Value| serde_json::from_value::<Plan>(v.clone()).map(|p| p.lifetime);
    assert_eq!(read(&plan).unwrap(), Lifetime::TwoHours);
    plan.as_object_mut().unwrap().remove("minutes");
    assert_eq!(read(&plan).unwrap(), Lifetime::Hour);
    plan["minutes"] = Value::Null;
    assert_eq!(read(&plan).unwrap(), Lifetime::UntilStopped);
    plan["minutes"] = json!(0);
    assert!(read(&plan).is_err());
}

#[test]
fn a_late_branch_match_cannot_admit_a_new_launch_or_block_reopening_saved_work() {
    let mut app = Workspace::default();
    let (id, r, _) = created(&mut app);
    app.apply(Event::Completed(
        r,
        Ok(Reply::Remote(prepared_vm(machine("vm"), "main"))),
    ));
    app.check_vm_destination(&id, "/tree/a".into());
    let (old, _) = app.commands().pop().unwrap();
    app.check_vm_destination(&id, "/tree/b".into());
    let (new, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(
        old,
        Ok(Reply::Remote(prepared_vm(machine("vm"), "main"))),
    ));
    assert!(app.open_vm_session(&id, SessionIntent::New).is_none());
    app.apply(Event::Completed(new, Err("VM is on main".into())));
    app.dismiss_vm_destination(&id);
    assert!(app.open_vm_session(&id, SessionIntent::Reopen).is_some());
    assert!(app.sessions.iter().all(|s| s.remote_id.is_none()));
}

#[test]
fn the_vm_folder_chooser_discovers_only_the_current_validated_project_without_starting_a_local_session(
) {
    use caelum_protocol::ProjectInfo;
    let mut app = Workspace::default();
    let choose = |app: &mut Workspace, path: &str| {
        app.remote_picker(path.into());
        app.commands()
            .into_iter()
            .find_map(|(id, c)| matches!(c,Command::Open(p) if p==path).then_some(id))
            .unwrap()
    };
    let old = choose(&mut app, "/alias/old");
    app.project_roots
        .insert("/projects/new".into(), "/projects/main".into());
    let new = choose(&mut app, "/alias/new");
    let resolved = |req, path: &str| {
        Event::Completed(
            req,
            Ok(Reply::Project(ProjectInfo {
                name: "project".into(),
                path: path.into(),
            })),
        )
    };
    app.apply(resolved(old, "/projects/old"));
    assert!(app.projects.is_empty() && app.commands().is_empty());
    app.apply(resolved(new, "/projects/new"));
    assert_eq!(app.projects.len(), 1);
    assert_eq!(app.projects[0].path, "/projects/new");
    assert!(
        matches!(app.commands().as_slice(),[(_,Command::Remote(Operation::Discover(p)))] if p=="/projects/new")
    );
    assert!(
        app.active_project.is_none()
            && app.sessions.is_empty()
            && app.remote.saved.checkouts.is_empty()
    );
}

#[test]
fn lost_create_reply_reuses_the_persisted_attempt_and_late_prepare_keeps_its_owner() {
    let mut app = Workspace::default();
    let (id, req, plan) = created(&mut app);
    app.apply(Event::Completed(req, Err("connection lost".into())));
    let mut restored = Workspace::default();
    restored.remote.saved = app.snapshot().remote;
    restored.select_remote(&id);
    let (req, Command::Remote(Operation::Create(_, retry))) = restored.commands().pop().unwrap()
    else {
        panic!()
    };
    assert_eq!(retry, plan);
    restored.apply(Event::Completed(
        req,
        Ok(Reply::Remote(Outcome::Machine(machine("vm-a")))),
    ));
    let (prepare, Command::Remote(Operation::Prepare(target, base, Some(branch)))) =
        restored.commands().pop().unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (target.machine.id.as_str(), base.as_str(), branch.as_str()),
        ("vm-a", "main", "main")
    );
    let (other, _, _) = created(&mut restored);
    restored.apply(Event::Completed(
        prepare,
        Ok(Reply::Remote(prepared_vm(machine("vm-a"), branch))),
    ));
    assert_eq!(restored.remote.saved.selected.as_ref(), Some(&other));
    assert!(matches!(
        restored.remote.saved.checkouts[&id].phase,
        Phase::Ready { .. }
    ));
    assert!(matches!(
        restored.remote.saved.checkouts[&other].phase,
        Phase::Create(_)
    ));
    assert!(restored.active_project.is_none());
    assert!(restored.sessions.is_empty());
    let mut reopened = Workspace::default();
    reopened.remote.saved = restored.snapshot().remote;
    reopened.select_remote(&id);
    assert!(matches!(
        reopened.commands().as_slice(),
        [(_, Command::Remote(Operation::Prepare(target, _, None)))]
            if target.machine.id == "vm-a" && target.root.as_deref() == Some("/workspace/checkout")
    ));
}

#[test]
fn runner_retry_after_restart_verifies_the_same_machine_before_reopening() {
    let mut app = Workspace::default();
    app.remote.picker = Some(Picker::Ready(source()));
    let id = app
        .create_remote(Size::Small, Lifetime::HalfHour, VmProvider::OpenCode)
        .unwrap();
    let (create, Command::Remote(Operation::Create(..))) = app.commands().pop().unwrap() else {
        panic!()
    };
    let vm = machine("runner");
    app.apply(Event::Completed(
        create,
        Ok(Reply::Remote(Outcome::Machine(vm.clone()))),
    ));
    let (prepare, Command::Remote(Operation::Prepare(target, _, _))) =
        app.commands().pop().unwrap()
    else {
        panic!()
    };
    assert!(target.opencode_runner);
    app.apply(Event::Completed(
        prepare,
        Err("Release checksum mismatch".into()),
    ));
    assert!(!app.can_open_vm_session(&id));
    let mut restored = Workspace::default();
    restored.remote.saved = app.snapshot().remote;
    restored.select_remote(&id);
    let (retry, Command::Remote(Operation::Prepare(target, _, _))) =
        restored.commands().pop().unwrap()
    else {
        panic!()
    };
    assert!(target.opencode_runner && target.machine == vm.key);
    restored.apply(Event::Completed(
        retry,
        Ok(Reply::Remote(prepared_vm(vm, "main"))),
    ));
    assert!(restored.can_open_vm_session(&id));
    restored.refresh_remote(&id);
    assert!(!restored.can_open_vm_session(&id));
    let (check, Command::Remote(Operation::Prepare(_, _, None))) =
        restored.commands().pop().unwrap()
    else {
        panic!()
    };
    restored.apply(Event::Completed(
        check,
        Err("Incompatible live service".into()),
    ));
    assert!(matches!(
        restored.remote.jobs.get(&id),
        Some(Job::Failed(_))
    ));
    assert!(!restored.can_open_vm_session(&id));
}

#[test]
fn reopening_reattaches_to_the_saved_run_without_reposting_the_prompt() {
    let mut app = Workspace::default();
    let (id, req, _) = created(&mut app);
    let finish =
        |app: &mut Workspace, req, out| app.apply(Event::Completed(req, Ok(Reply::Remote(out))));
    finish(&mut app, req, Outcome::Machine(machine("vm-a")));
    let (req, _) = app.commands().pop().unwrap();
    finish(&mut app, req, prepared_vm(machine("vm-a"), "feat/new"));
    assert_eq!(
        app.remote.saved.checkouts[&id].thread.provider,
        VmProvider::Codex
    );
    assert!(app.send_remote(&id, "Edit a file"));
    let saved_before_ack = app.snapshot();
    let (
        req,
        Command::Remote(Operation::Prompt(
            _,
            Prompt {
                provider: VmProvider::Codex,
                conversation: None,
                model: None,
                ..
            },
        )),
    ) = app.commands().pop().unwrap()
    else {
        panic!()
    };
    let run = Run {
        provider: VmProvider::Codex,
        conversation: "c".into(),
        id: "r".into(),
        prompt: "p".into(),
    };
    finish(&mut app, req, Outcome::Accepted(run.clone()));
    let (req, _) = app.commands().pop().unwrap();
    finish(
        &mut app,
        req,
        Outcome::Page(Page {
            model: None,
            cursor: Some("after".into()),
            lines: vec![Line {
                key: None,
                tool_detail: None,
                tool_source: None,
                speaker: Speaker::Codex,
                text: "Part".into(),
                partial: true,
            }],
            more: false,
            status: RunStatus::Running,
        }),
    );
    for (snapshot, known) in [(saved_before_ack, false), (app.snapshot(), true)] {
        let mut reopened = Workspace::default();
        reopened.remote.saved =
            serde_json::from_value(serde_json::to_value(snapshot.remote).unwrap()).unwrap();
        reopened.select_remote(&id);
        let (req, _) = reopened.commands().pop().unwrap();
        finish(&mut reopened, req, prepared_vm(machine("vm-a"), "feat/new"));
        let mut work = reopened.commands();
        assert!(!reopened.set_vm_provider(&id, &id, VmProvider::Pi));
        if known {
            let (req, Command::Remote(Operation::Follow(_, restored, cursor))) =
                work.pop().unwrap()
            else {
                panic!()
            };
            assert_eq!(restored, run);
            assert_eq!(cursor.as_deref(), Some("after"));
            finish(
                &mut reopened,
                req,
                Outcome::Page(Page {
                    model: Some("gpt-5-codex".into()),
                    cursor: Some("end".into()),
                    lines: vec![Line {
                        key: None,
                        tool_detail: None,
                        tool_source: None,
                        speaker: Speaker::Codex,
                        text: "Full reply".into(),
                        partial: false,
                    }],
                    more: false,
                    status: RunStatus::Ended(TurnEnd::Finished),
                }),
            );
            assert!(matches!(
                reopened.commands().as_slice(),
                [(_, Command::RecordUsage(_))]
            ));
            assert!(!reopened.set_vm_provider(&id, "stale-editor", VmProvider::Pi));
            assert!(reopened.set_vm_provider(&id, &id, VmProvider::Pi));
            let lines = &reopened.remote.saved.checkouts[&id].thread.lines;
            assert_eq!(lines.len(), 3);
            assert_eq!(lines[1].text, "Full reply");
            assert_eq!(lines[1].speaker, Speaker::Codex);
            assert_eq!(lines[2].speaker, Speaker::Outcome(TurnEnd::Finished));
            assert!(reopened.send_remote(&id, "Continue"));
            assert!(
                matches!(reopened.commands().as_slice(),[(_,Command::Remote(Operation::Prompt(_,p)))] if p.provider == VmProvider::Pi && p.conversation.as_deref()==Some("c") && p.model.is_none() && p.text=="Continue")
            );
        } else {
            assert!(work.is_empty());
            assert!(!reopened.send_remote(&id, "Edit a file"));
            reopened.recover_remote(&id, "p");
            assert!(
                matches!(reopened.commands().as_slice(), [(_, Command::Remote(Operation::Recover(_, VmProvider::Codex, None, p)))] if p=="p")
            );
        }
    }
}

#[test]
fn only_the_visible_monitor_polls_and_stale_samples_cannot_stop_a_new_attempt() {
    use std::time::{Duration, Instant};
    let mut app = Workspace::default();
    let (id, req, _) = created(&mut app);
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(Outcome::Machine(machine("vm-a")))),
    ));
    let (req, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(prepared_vm(machine("vm-a"), "feat/new"))),
    ));
    let now = Instant::now();
    assert!(app.monitor_remote(None, now).is_none() && app.commands().is_empty());
    let sample = || {
        Outcome::Stats(Sample {
            machine: machine("vm-a"),
            vcpu: Some(2),
            memory_gb: Some(4),
            activity: Activity::Unavailable,
        })
    };
    app.monitor_remote(Some(&id), now);
    let (old, _) = app.commands().pop().unwrap();
    app.monitor_remote(None, now);
    app.monitor_remote(Some(&id), now);
    let (new, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(old, Ok(Reply::Remote(sample()))));
    assert!(app.remote.monitor.sample(&id).is_none());
    app.apply(Event::Completed(new, Ok(Reply::Remote(sample()))));
    let next = app.monitor_remote(Some(&id), now).unwrap();
    assert!(app.commands().is_empty());
    assert!(
        app.monitor_remote(None, next + Duration::from_secs(60))
            .is_none()
            && app.commands().is_empty()
    );
}

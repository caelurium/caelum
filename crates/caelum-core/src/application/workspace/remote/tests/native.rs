use super::*;
use crate::application::{Options, Provider, Scope, SessionKey, Summary, Task};
use crate::remote::native::{project_key, Binding};
use caelum_protocol::{ApprovalDecision, ApprovalPrompt, QuestionPrompt};

#[test]
fn a_boat_worktree_move_survives_restore_without_retargeting_the_vm_or_its_other_sessions() {
    use crate::application::OpenCodeMove;
    use crate::remote::native::{checkout_id, lane};
    use caelum_protocol::ProjectInfo;

    let mut app = Workspace::default();
    let (id, req, _) = created(&mut app);
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(prepared_vm(machine("vm"), "main"))),
    ));
    let checkout = app.remote.saved.checkouts.get_mut(&id).unwrap();
    checkout.opencode_runner = true;
    let target = checkout.native_target().unwrap();
    let other = app.open_runner_lead(&id, SessionIntent::New).unwrap();
    app.sessions[other].remote_id = Some("ses_other".into());
    let original = app.sessions[other].scope.project.clone();
    let i = app.open_runner_lead(&id, SessionIntent::New).unwrap();
    app.sessions[i].remote_id = Some("ses_changed".into());
    app.sessions[i].draft = "in progress".into();
    app.commands();
    app.refresh(i);
    let (request, Command::Resume(from)) = app.commands().pop().unwrap() else {
        panic!()
    };
    let worktree = "/home/user/It's a worktree/opencode/feature";
    let relocated = |from, path: &str| {
        Ok(Reply::SessionMoved(OpenCodeMove {
            from,
            project: ProjectInfo {
                name: "worktree".into(),
                path: path.into(),
            },
            archived: false,
            linked_worktree: true,
        }))
    };
    app.apply(Event::Completed(request, relocated(from, worktree)));
    let project = app.sessions[i].scope.project.clone();
    assert_eq!(app.checkout_directory(&project), worktree);
    assert_eq!(checkout_id(&project), Some(id.as_str()));
    assert_ne!(lane(&project), lane(&original));
    assert_eq!(app.sessions[other].scope.project, original);
    assert_eq!(app.open_runner_lead(&id, SessionIntent::Reopen), Some(i));
    assert_eq!(app.remote.saved.checkouts.len(), 1);
    assert_eq!(
        app.remote.saved.checkouts[&id].native_target().unwrap(),
        target
    );
    let binding = Binding::new(lane(&project).unwrap(), &target).unwrap();
    let snapshot = serde_json::to_vec(&app.snapshot()).unwrap();
    let mut restored = Workspace::default();
    restored.enable_store("workspace.json".into());
    let load = restored.commands().pop().unwrap().0;
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(
            serde_json::from_slice(&snapshot).unwrap(),
        ))),
    ));
    let i = restored.selected.unwrap();
    assert_eq!(restored.sessions[i].draft, "in progress");
    assert_eq!(
        restored.remembered_native_session(&original, Provider::OpenCode),
        Some(i)
    );
    let (request, command) = restored
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Resume(_)))
        .unwrap();
    let Command::Resume(key) = binding.outgoing(command).unwrap() else {
        unreachable!()
    };
    assert_eq!(key.scope.project, worktree);
    assert_eq!(key.id, "ses_changed");
    let back = Event::Completed(request, relocated(key, &target.checkout_root));
    restored.apply(binding.incoming(back).unwrap());
    assert_eq!(restored.sessions[i].scope.project, original);
    assert_eq!(restored.remote.saved.checkouts.len(), 1);
}

#[test]
fn stopped_vm_archive_survives_restart_and_active_discovery_without_reconnecting() {
    let mut app = Workspace::default();
    let (id, req, _) = created(&mut app);
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(prepared_vm(machine("vm"), "main"))),
    ));
    let i = app
        .open_vm_session_for(&id, Provider::Codex, SessionIntent::New)
        .unwrap();
    let scope = app.sessions[i].scope.clone();
    app.sessions[i].remote_id = Some("thread".into());
    app.sessions[i].draft = "keep me".into();
    app.sessions[i].disconnected = true;
    let Phase::Ready { machine, .. } = &mut app.remote.saved.checkouts.get_mut(&id).unwrap().phase
    else {
        panic!()
    };
    machine.state = "stopped".into();
    app.commands();
    app.archive(i, true);
    assert!(app.sessions[i].archived());
    assert_ne!(app.selected, Some(i));
    assert!(app.commands().is_empty());
    let bytes = serde_json::to_vec(&app.snapshot()).unwrap();
    app.undo_archive();
    assert_eq!(app.selected, Some(i));
    assert!(!app.sessions[i].archived());
    assert!(app.commands().is_empty());

    let mut app = Workspace::default();
    app.enable_store("workspace.json".into());
    let load = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(
            serde_json::from_slice(&bytes).unwrap(),
        ))),
    ));
    let key = SessionKey {
        scope: scope.clone(),
        id: "thread".into(),
    };
    let i = app
        .sessions
        .iter()
        .position(|s| s.key() == Some(key.clone()))
        .unwrap();
    app.apply_summaries(
        100,
        &scope,
        vec![Summary {
            key,
            title: "Rediscovered".into(),
            working: false,
            parent_id: None,
            options: Options::default(),
            updated_at: None,
        }],
        false,
    );
    assert!(app.sessions[i].archived());
    assert_eq!(app.sessions[i].draft, "keep me");
    let Phase::Ready { machine, .. } = &mut app.remote.saved.checkouts.get_mut(&id).unwrap().phase
    else {
        panic!()
    };
    machine.state = "idle".into();
    app.commands();
    app.archive(i, false);
    assert!(!app.sessions[i].archived());
    assert!(!app
        .commands()
        .iter()
        .any(|(_, cmd)| matches!(cmd, Command::Archive(..))));
    app.archive(i, true);
    assert!(app
        .commands()
        .iter()
        .any(|(_, cmd)| matches!(cmd, Command::Archive(_, true))));
}

#[test]
fn image_previews_keep_the_owning_ssh_or_vm_checkout_even_with_identical_roots() {
    use crate::application::TaskReply;
    use crate::remote::native::NativeTarget;

    let mut app = Workspace::default();
    let path = "assets/logo.png";
    for (host, id) in [(Host::Ssh, "ssh-personal"), (Host::Boat, "vm")] {
        let target = NativeTarget {
            machine: MachineId {
                host,
                ..machine(id).key
            },
            repository: "example/project".into(),
            checkout_root: "/workspace/checkout".into(),
        };
        let binding = Binding::new(id, &target).unwrap();
        app.open_file(binding.project.clone(), path.into());
        let (request, command) = app.commands().pop().unwrap();
        assert!(matches!(
            binding.outgoing(command).unwrap(),
            Command::Task(Task::Image { project, source })
                if project == target.checkout_root && source == path
        ));
        let reply = Event::Completed(request, Ok(Reply::Task(TaskReply::Image(id.into()))));
        app.apply(binding.incoming(reply).unwrap());
        assert_eq!(app.services.images[&(binding.project, path.into())], id);
    }
    let ssh = project_key("ssh-personal");
    app.task(Task::file_preview(&ssh, path));
    let late = app.commands().pop().unwrap().0;
    for event in app.native_connection_lost(&ssh) {
        app.apply(event);
    }
    app.apply(Event::Completed(
        late,
        Ok(Reply::Task(TaskReply::Image("stale".into()))),
    ));
    assert!(!app.services.images.contains_key(&(ssh, path.into())));
    assert_eq!(app.services.images[&(project_key("vm"), path.into())], "vm");
}

#[test]
fn runner_question_snapshot_replaces_only_its_own_lead_and_workers() {
    let mut app = Workspace::default();
    let run = "1234567890abcdef1234567890abcdef";
    let prompt = |project: String, provider: &str| QuestionPrompt {
        project_path: project,
        provider: provider.into(),
        session_id: "ses_same".into(),
        request_id: "frm_same".into(),
        title: "Choose".into(),
        fields: vec![],
    };
    let first = project_key("a/opencode");
    let second = project_key("b/opencode");
    app.questions = vec![
        prompt("/vm/project".into(), "opencode"),
        prompt(project_key("a"), "codex"),
        prompt(format!("{first}/{run}/explore"), "opencode"),
        prompt(format!("{second}/{run}/explore"), "opencode"),
    ];
    let worker = format!("{first}/{run}/worker-02");
    let mut event = Event::Questions(vec![prompt(worker.clone(), "opencode")]);
    app.merge_broker_event(Some(&first), &mut event);
    app.apply(event);
    let owners: std::collections::BTreeSet<_> = app
        .questions
        .iter()
        .map(|q| q.project_path.clone())
        .collect();
    assert_eq!(
        owners,
        [
            "/vm/project".into(),
            project_key("a"),
            format!("{second}/{run}/explore"),
            worker
        ]
        .into()
    );
}

#[test]
fn colliding_machine_paths_and_session_ids_keep_independent_editors_brokers_and_commands() {
    let mut app = Workspace::default();
    let path = "/workspace/checkout";
    let scope = |project: &str| Scope {
        project: project.into(),
        provider: Provider::Codex,
    };
    app.projects.push(caelum_protocol::ProjectInfo {
        name: "Laptop".into(),
        path: path.into(),
    });
    let local = app.new_session(scope(path));
    app.sessions[local].remote_id = Some("ses_same".into());
    app.sessions[local].draft = "local draft".into();
    let mut bindings = vec![];
    for vm in ["vm-a", "vm-b"] {
        let (id, req, _) = created(&mut app);
        app.apply(Event::Completed(
            req,
            Ok(Reply::Remote(prepared_vm(machine(vm), "main"))),
        ));
        let c = app.remote.saved.checkouts.get_mut(&id).unwrap();
        c.source.project = path.into();
        let binding = Binding::new(&id, &c.native_target().unwrap()).unwrap();
        let i = app.open_vm_session(&id, SessionIntent::New).unwrap();
        app.sessions[i].draft = vm.into();
        app.discover_sessions(scope(&binding.project));
        let req = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c,Command::List(s) if s.project==binding.project))
            .unwrap()
            .0;
        let event = Event::Completed(
            req,
            Ok(Reply::Sessions(vec![Summary {
                updated_at: None,
                key: SessionKey {
                    scope: scope(path),
                    id: "ses_same".into(),
                },
                title: vm.into(),
                working: false,
                parent_id: None,
                options: Options::default(),
            }])),
        );
        app.apply(binding.incoming(event).unwrap());
        bindings.push((i, binding));
    }
    assert_eq!(app.sidebar_sessions(Some(path), "", false).len(), 3);
    assert_eq!(app.dashboard_sessions("", false).len(), 5);
    assert!(app.commands().iter().all(|(_, c)| !matches!(
        c,
        Command::VerifyOpenCodeMove { .. } | Command::Start(..) | Command::Send(..)
    )));
    let approval = |p: &str| ApprovalPrompt {
        attempt: "fixture".into(),
        repeatable: None,
        supports_allow_always: false,
        project_path: p.into(),
        provider: "codex".into(),
        session_id: Some("ses_same".into()),
        request_id: "per_same".into(),
        summary: "test".into(),
        description: "".into(),
    };
    app.apply(Event::Approvals(vec![approval(path)]));
    for (_, binding) in &bindings {
        let mut event = binding
            .incoming(Event::Approvals(vec![approval(path)]))
            .unwrap();
        app.merge_broker_event(Some(&binding.project), &mut event);
        app.apply(event);
        let question = QuestionPrompt {
            provider: "codex".into(),
            project_path: path.into(),
            session_id: "ses_same".into(),
            request_id: "que_same".into(),
            title: "Destination?".into(),
            fields: vec![],
        };
        let mut event = binding.incoming(Event::Questions(vec![question])).unwrap();
        app.merge_broker_event(Some(&binding.project), &mut event);
        app.apply(event);
    }
    let mut clear = Event::Approvals(vec![]);
    app.merge_broker_event(None, &mut clear);
    app.apply(clear);
    assert_eq!(app.approvals.len(), 2);
    assert_eq!(app.questions.len(), 2);
    for (i, binding) in &bindings {
        app.select(*i);
        assert_eq!(
            app.approvals
                .iter()
                .filter(|p| p.project_path == binding.project)
                .count(),
            1
        );
        let file = || Task::File {
            project: binding.project.clone(),
            path: "readme".into(),
        };
        assert!(
            matches!(binding.outgoing(Command::Task(file())).unwrap(),Command::Task(Task::File{project,..}) if project==path)
        );
        assert!(binding.outgoing(Command::Open(path.into())).is_err());
        let question = app
            .questions
            .iter()
            .find(|q| q.project_path == binding.project)
            .unwrap()
            .clone();
        let approval = app
            .approvals
            .iter()
            .find(|p| p.project_path == binding.project)
            .unwrap()
            .clone();
        app.approve(approval, ApprovalDecision::Deny);
        app.answer(question, None).unwrap();
        let replies: Vec<_> = app
            .commands()
            .into_iter()
            .filter_map(|(_, c)| match c {
                Command::Answer(..) | Command::Approve(..) => Some(binding.outgoing(c).unwrap()),
                _ => None,
            })
            .collect();
        assert!(
            matches!(&replies[..], [Command::Approve(a,ApprovalDecision::Deny), Command::Answer(q,None)]
            if a.project_path == path && q.project_path == path && q.session_id=="ses_same")
        );
    }
    assert_eq!(app.sessions[local].draft, "local draft");
    assert_eq!(app.sessions[bindings[0].0].draft, "vm-a");
    assert_eq!(app.sessions[bindings[1].0].draft, "vm-b");
}

#[test]
fn disconnect_while_saving_does_not_release_an_old_turn_on_the_next_attachment() {
    let mut app = Workspace::default();
    let (id, create, _) = created(&mut app);
    app.apply(Event::Completed(
        create,
        Ok(Reply::Remote(prepared_vm(machine("vm"), "main"))),
    ));
    let i = app.open_vm_session(&id, SessionIntent::New).unwrap();
    let project = app.sessions[i].scope.project.clone();
    app.sessions[i].remote_id = Some("thread-vm".into());
    app.enable_store("workspace.json".into());
    let load = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(load, Ok(Reply::Snapshot(None))));
    assert!(app.send(i, "One explicit turn".into()));
    let commands = app.commands();
    let [(save, Command::Save(_, snapshot))] = commands.as_slice() else {
        panic!("{commands:?}")
    };
    assert!(snapshot.sessions[i].pending_submission.is_some());
    for event in app.native_connection_lost(&project) {
        app.apply(event);
    }
    app.sessions[i].draft = "Keep editing offline".into();
    app.native_connected(&project);
    app.apply(Event::Completed(*save, Ok(Reply::Done)));
    // Drain the subsequent persistence barrier too.
    for _ in 0..2 {
        for (req, cmd) in app.commands() {
            match cmd {
                Command::Save(..) => app.apply(Event::Completed(req, Ok(Reply::Done))),
                Command::Send(..) | Command::Start(..) | Command::Enqueue(..) => {
                    panic!("replayed {cmd:?}")
                }
                _ => {}
            }
        }
    }
    assert_eq!(
        app.sessions[i].failed_prompt.as_deref(),
        Some("One explicit turn")
    );
    assert_eq!(app.sessions[i].draft, "Keep editing offline");
    assert!(app.sessions[i].queue_paused());
}

#[test]
fn confirmed_deletion_retires_an_inflight_native_start_and_late_discovery() {
    let mut app = Workspace::default();
    let (id, create, _) = created(&mut app);
    let vm = machine("vm");
    app.apply(Event::Completed(
        create,
        Ok(Reply::Remote(prepared_vm(vm.clone(), "main"))),
    ));
    let i = app.open_vm_session(&id, SessionIntent::New).unwrap();
    let scope = app.sessions[i].scope.clone();
    assert!(app.send(i, "work".into()));
    app.discover_sessions(scope.clone());
    let commands = app.commands();
    let start = commands
        .iter()
        .find(|(_, c)| matches!(c, Command::Start(..)))
        .unwrap()
        .0;
    let list = commands
        .iter()
        .find(|(_, c)| matches!(c, Command::List(_)))
        .unwrap()
        .0;
    assert!(app.remove_remote(&id, Some(&vm.key)));
    let delete = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(delete, Err("Boat refused".into())));
    assert!(!app.sessions[i].forgotten() && app.sessions[i].working());
    assert!(app.remove_remote(&id, Some(&vm.key)));
    let delete = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(
        delete,
        Ok(Reply::Remote(Outcome::Deleted(vm.key))),
    ));
    let summary = Summary {
        key: SessionKey {
            scope,
            id: "retired".into(),
        },
        title: "late".into(),
        working: false,
        updated_at: None,
        parent_id: None,
        options: Options::default(),
    };
    app.apply(Event::Completed(
        list,
        Ok(Reply::Sessions(vec![summary.clone()])),
    ));
    app.apply(Event::Completed(start, Ok(Reply::Session(summary))));
    assert!(app.snapshot().sessions.is_empty());
    assert!(app.commands().is_empty());
}

#[test]
fn former_vm_profile_is_imported_once_without_replacing_the_laptop_selection() {
    use crate::application::Store;
    let tmp = tempfile::tempdir().unwrap();
    let main = Store(tmp.path().join("state.json"));
    let mut app = Workspace::default();
    let (id, req, _) = created(&mut app);
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(prepared_vm(machine("vm-a"), "main"))),
    ));
    let target = app.remote.saved.checkouts[&id].native_target().unwrap();
    let local = app.new_session(Scope {
        project: "/local".into(),
        provider: Provider::Codex,
    });
    app.sessions[local].draft = "on laptop".into();
    main.save(&app.snapshot()).unwrap();
    let old = Store(target.store_path(&main.0));
    let mut legacy = Workspace::default();
    let i = legacy.new_session(Scope {
        project: "/previous-checkout-path".into(),
        provider: Provider::OpenCode,
    });
    legacy.sessions[i].remote_id = Some("ses_prior".into());
    legacy.sessions[i].draft = "in VM editor".into();
    legacy.sessions[i].options.model = Some("custom/model".into());
    let unrelated = legacy.new_session(Scope {
        project: "/unrelated-project".into(),
        provider: Provider::Codex,
    });
    legacy.sessions[unrelated].draft = "leave this session out".into();
    legacy.preferences.default_provider = Provider::OpenCode;
    legacy
        .preferences
        .providers
        .insert("opencode".into(), legacy.sessions[i].options.clone());
    legacy
        .preferences
        .favorite_models
        .insert("opencode".into(), vec!["vm-only".into()]);
    old.save(&legacy.snapshot()).unwrap();
    for _ in 0..2 {
        let state = main.load_workspace().unwrap().unwrap();
        assert_eq!(state.sessions.len(), 2);
        assert_eq!(state.selected, Some(local));
        let defaults = state.remote.checkouts[&id].defaults.as_ref().unwrap();
        assert_eq!(defaults.options["opencode"], legacy.sessions[i].options);
        assert_eq!(defaults.favorites["opencode"], ["vm-only"]);
        assert_eq!(defaults.provider, Provider::OpenCode);
        assert_eq!(state.preferences.default_provider, Provider::Codex);
        assert!(
            state.preferences.providers.is_empty() && state.preferences.favorite_models.is_empty()
        );
        assert_eq!(state.sessions[1].scope.project, project_key(&id));
        assert_eq!(state.sessions[1].scope.provider, Provider::OpenCode);
        assert_eq!(state.sessions[1].remote_id.as_deref(), Some("ses_prior"));
        assert_eq!(state.sessions[1].draft, "in VM editor");
        assert_eq!(
            state.sessions[1].options.model.as_deref(),
            Some("custom/model")
        );
    }
}

#[test]
fn native_new_sessions_use_the_displayed_provider_when_the_lane_supports_it() {
    let mut app = Workspace::default();
    let (id, req, _) = created(&mut app);
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(prepared_vm(machine("vm"), "main"))),
    ));
    let codex = app
        .open_vm_session_for(&id, Provider::Codex, SessionIntent::New)
        .unwrap();
    assert_eq!(app.sessions[codex].scope.provider, Provider::Codex);
    let fallback = app
        .open_vm_session_for(&id, Provider::OpenCode, SessionIntent::New)
        .unwrap();
    assert_eq!(
        app.sessions[fallback].scope.provider,
        Provider::Codex,
        "a provider outside the checkout's native lane falls back to an available one"
    );
}

#[test]
fn saved_opencode_handoff_keeps_its_owner_settings_and_draft_during_codex_discovery() {
    let mut app = Workspace::default();
    let (id, req, _) = created(&mut app);
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(prepared_vm(machine("vm"), "main"))),
    ));
    let checkout = app.remote.saved.checkouts.get_mut(&id).unwrap();
    checkout.defaults = Some(ProviderDefaults {
        provider: Provider::OpenCode,
        ..Default::default()
    });
    checkout.thread = Thread::with_continuation(
        VmProvider::OpenCode,
        Continuation {
            id: "handoff-before-upgrade".into(),
            title: "Original handoff".into(),
            chat: Chat {
                messages: vec![Message::Assistant("Earlier answer".into())],
                clipped: false,
            },
            base: None,
        },
        "unsent".into(),
    );
    checkout.thread.model = Some("earlier/model".into());
    checkout.thread.await_native();
    let slot = app.open_vm_session(&id, SessionIntent::Reopen).unwrap();
    let scope = app.sessions[slot].scope.clone();
    assert_eq!(scope.provider, Provider::OpenCode);
    assert_eq!(
        app.sessions[slot].conversation.entries[0].text,
        "Earlier answer"
    );
    assert_eq!(
        app.sessions[slot].options.model.as_deref(),
        Some("earlier/model")
    );
    app.sessions[slot].remote_id = Some("ses_prior".into());
    let original = app.snapshot().sessions[slot].clone();
    assert!(!app.send(slot, "unsent".into()));
    app.native_connected(&scope.project);
    app.refresh_session(slot);
    app.refresh_choices_for(scope.clone());
    app.discover_sessions(scope.clone());
    app.refresh_inbox(slot);
    let cmds = app.commands();
    assert!(cmds.iter().any(|(_, c)| matches!(c, Command::List(s) if s.provider == Provider::Codex && s.project == scope.project)));
    assert!(
        cmds.iter().all(|(_, c)| match c {
            Command::List(s)
            | Command::ListArchived(s)
            | Command::Choices(s)
            | Command::Commands(s) => s.provider == Provider::Codex,
            Command::Task(Task::Git { project } | Task::Directory { project, .. }) =>
                project == &scope.project,
            _ => false,
        }),
        "{cmds:?}"
    );
    assert_eq!(app.open_vm_session(&id, SessionIntent::Reopen), Some(slot));
    let fresh = app.open_vm_session(&id, SessionIntent::New).unwrap();
    assert_ne!(fresh, slot);
    assert_eq!(app.sessions[fresh].scope.provider, Provider::Codex);
    assert!(app.sessions[fresh].remote_id.is_none() && app.sessions[fresh].draft.is_empty());
    assert_eq!(
        app.default_provider_for(Some(&scope.project)),
        Provider::Codex
    );
    assert_eq!(app.snapshot().sessions[slot], original);
    assert!(app.commands().is_empty());
}

#[test]
fn vm_routing_refuses_opencode_operations_even_with_a_codex_session_key() {
    let mut app = Workspace::default();
    let (id, req, _) = created(&mut app);
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(prepared_vm(machine("vm"), "main"))),
    ));
    let binding = Binding::new(
        &id,
        &app.remote.saved.checkouts[&id].native_target().unwrap(),
    )
    .unwrap();
    let project = binding.project.clone();
    let opencode = Scope {
        project: project.clone(),
        provider: Provider::OpenCode,
    };
    let key = SessionKey {
        scope: Scope {
            provider: Provider::Codex,
            ..opencode.clone()
        },
        id: "thread-existing".into(),
    };
    for cmd in [
        Command::Commands(key.scope.clone()),
        Command::Skills(key.scope.clone()),
        Command::RunCodexCommand(
            key.clone(),
            crate::application::commands::CodexCommand::Compact,
        ),
    ] {
        assert!(binding.outgoing(cmd).is_ok());
    }
    for mut cmd in [
        Command::Choices(opencode.clone()),
        Command::Start(opencode.clone(), Options::default()),
        Command::Send(
            SessionKey {
                scope: opencode,
                id: "ses_existing".into(),
            },
            "draft".into(),
            Options::default(),
            Vec::new(),
            None,
            None,
        ),
        Command::Shells(key.clone()),
        Command::Enqueue(key.clone(), "queued".into(), "text".into(), Vec::new()),
        Command::Generate(key, "side question".into()),
        Command::Task(Task::Usage {
            project: project.clone(),
            provider: Provider::OpenCode,
        }),
        Command::Task(Task::Image {
            project: project.clone(),
            source: "opencode-media:old".into(),
        }),
        Command::Approve(
            ApprovalPrompt {
                attempt: "fixture".into(),
                repeatable: None,
                supports_allow_always: false,
                provider: "opencode".into(),
                project_path: project.clone(),
                session_id: None,
                request_id: "same".into(),
                summary: "saved".into(),
                description: String::new(),
            },
            ApprovalDecision::Deny,
        ),
    ] {
        assert_eq!(Binding::owner(&mut cmd).as_deref(), Some(&project));
        assert!(binding.outgoing(cmd).is_err());
    }
}

use super::*;

#[test]
fn project_navigation_reuses_existing_sessions_before_blank_drafts() {
    for provider in Provider::ALL {
        let mut app = Workspace::default();
        for path in ["/main", "/linked", "/other", "/empty"] {
            app.projects.push(ProjectInfo {
                name: path.into(),
                path: path.into(),
            });
        }
        app.project_roots.insert("/linked".into(), "/main".into());
        let other = app.new_session(scope(provider, "/other"));
        app.sessions[other].draft = "Other project's draft".into();
        let linked = scope(provider, "/linked");
        let request = discover_session_list(&mut app, &linked, false);
        let mut recent = summary(linked.clone(), "recent");
        recent.updated_at = Some(200);
        let mut older = summary(linked, "older");
        older.updated_at = Some(100);
        app.apply(Event::Completed(
            request,
            Ok(Reply::Sessions(vec![recent, older])),
        ));
        let recent = 1;
        let older = 2;
        let count = app.sessions.len();
        app.commands();

        app.select_project("/main");
        assert_eq!(app.selected, Some(recent));
        assert_eq!(app.sessions.len(), count);
        assert_eq!(app.active_project.as_deref(), Some("/linked"));
        assert!(app.commands().iter().any(|(_, command)| {
            matches!(command, Command::Resume(key) if key.id == "recent" && key.scope.provider == provider)
        }));

        app.new_session(scope(provider, "/main"));
        app.select(other);
        let count = app.sessions.len();
        app.select_project("/main");
        assert_eq!(app.selected, Some(recent));
        assert_eq!(app.sessions.len(), count);

        app.select(older);
        app.select(other);
        app.select_project("/main");
        assert_eq!(app.selected, Some(older));
        for unavailable in ["archived", "forgotten", "archiving", "deleting"] {
            app.select(older);
            app.select(other);
            app.sessions[older].archive_fixture(match unavailable {
                "archived" => ArchiveFixture::Stable(true),
                "forgotten" => ArchiveFixture::Forgotten,
                "archiving" => ArchiveFixture::Archiving,
                "deleting" => ArchiveFixture::Deleting,
                _ => unreachable!(),
            });
            app.select_project("/main");
            assert_eq!(app.selected, Some(recent), "{unavailable}");
            assert_eq!(app.sessions.len(), count);
            app.sessions[older].archive_fixture(ArchiveFixture::Stable(false));
        }
        assert_eq!(app.sessions[other].draft, "Other project's draft");

        app.select_project("/empty");
        let empty = app.selected.unwrap();
        assert_eq!(app.sessions[empty].scope.project, "/empty");
        assert_eq!(app.sessions.len(), count + 1);
        app.select(other);
        app.select_project("/empty");
        assert_eq!(app.selected, Some(empty));
        assert_eq!(app.sessions.len(), count + 1);
    }
}

#[test]
fn project_navigation_keeps_unsent_worktree_context_across_restart() {
    let mut app = Workspace::default();
    for path in ["/main", "/linked", "/other"] {
        app.projects.push(ProjectInfo {
            name: path.into(),
            path: path.into(),
        });
    }
    app.project_roots.insert("/linked".into(), "/main".into());
    let linked = app.new_session(scope(Provider::OpenCode, "/linked"));
    app.sessions[linked].draft = "Unsent café draft".into();
    app.sessions[linked].reading = 220.0;
    app.sessions[linked].options.model = Some("saved-model".into());
    app.attach(
        linked,
        Attachment::new("src/main.rs".into(), "snapshot".into(), None, false),
    );
    app.new_session(scope(Provider::Codex, "/main"));
    let other = app.new_session(scope(Provider::Codex, "/other"));
    app.select_project("/main");
    assert_eq!(app.selected, Some(linked));
    app.select(other);

    app.move_project("/other", ProjectMove::Up);
    assert!(!app.can_move_project("/other", ProjectMove::Up));
    assert!(!app.can_move_project("/linked", ProjectMove::Down));
    assert_eq!(app.selected, Some(other));
    let snapshot: Snapshot =
        serde_json::from_value(serde_json::to_value(app.snapshot()).unwrap()).unwrap();
    let mut restored = restore(snapshot);
    assert_eq!(restored.projects[0].path, "/other");
    assert_eq!(restored.group_path("/linked"), "/main");
    restored.select_project("/main");
    assert_eq!(restored.selected, Some(linked));
    assert_eq!(restored.sessions.len(), 3);
    assert_eq!(restored.active_project.as_deref(), Some("/linked"));
    assert_eq!(restored.sessions[linked].draft, "Unsent café draft");
    assert_eq!(restored.sessions[linked].reading, 220.0);
    assert_eq!(restored.sessions[linked].attachments[0].content, "snapshot");
    assert_eq!(
        restored.sessions[linked].options.model.as_deref(),
        Some("saved-model")
    );
}

#[test]
fn manual_group_order_round_trips_and_keeps_hidden_roots_and_worktrees_in_place() {
    let mut app = Workspace::default();
    for path in ["/main", "/linked", "/empty", "/other"] {
        app.projects.push(ProjectInfo {
            name: path.into(),
            path: path.into(),
        });
    }
    app.project_roots.insert("/linked".into(), "/main".into());
    let linked = app.new_session(scope(Provider::Codex, "/linked"));
    app.order_project_groups(&["/other".into(), "".into(), "/main".into()]);
    let snapshot: Snapshot =
        serde_json::from_value(serde_json::to_value(app.snapshot()).unwrap()).unwrap();
    let mut restored = restore(snapshot);
    assert_eq!(restored.preferences.project_order, ["/other", "", "/main"]);
    assert_eq!(
        restored
            .projects
            .iter()
            .map(|p| p.path.as_str())
            .collect::<Vec<_>>(),
        ["/other", "/linked", "/empty", "/main"]
    );
    assert_eq!(restored.selected, Some(linked));
    assert_eq!(restored.session_group("/linked"), "/main");

    // A move in the switcher includes the empty root, but doesn't displace General.
    restored.move_project("/main", ProjectMove::Up);
    assert_eq!(
        restored.preferences.project_order,
        ["/other", "", "/main", "/empty"]
    );
    restored.order_project_groups(&["/main".into(), "/other".into()]);
    assert_eq!(
        restored.preferences.project_order,
        ["/main", "", "/other", "/empty"]
    );
}

#[test]
fn closing_project_groups_keeps_sessions_work_and_drafts_through_reopen_and_restore() {
    let mut app = Workspace::default();
    for path in ["/main", "/linked", "/other"] {
        app.projects.push(ProjectInfo {
            name: path.into(),
            path: path.into(),
        });
        let index = app.new_session(scope(Provider::Codex, path));
        app.sessions[index].draft = format!("Draft for {path}");
    }
    app.project_roots.insert("/linked".into(), "/main".into());
    app.sessions[0].remote_id = Some("thread-main".into());
    app.sessions[1].remote_id = Some("thread-linked".into());
    app.sessions[1].conversation.set_working(true);
    app.sessions[1].reading = 512.0;
    app.attach(
        1,
        Attachment::new("src/main.rs".into(), "snapshot".into(), None, false),
    );
    app.sessions[1].queue.push(QueuedPrompt {
        skills: Vec::new(),
        provider_command: false,
        text: "Next turn".into(),
        options: Default::default(),
    });
    app.select(1);
    app.order_project_groups(&["/main".into(), "/other".into()]);
    app.close_project("/main");
    assert_eq!(
        app.projects
            .iter()
            .map(|p| p.path.as_str())
            .collect::<Vec<_>>(),
        ["/other"]
    );
    assert_eq!(app.selected, Some(2));
    assert_eq!(app.sessions.len(), 3);
    assert!(app.sessions[1].working());
    assert!(!app.sessions[1].archived());
    assert_eq!(app.sessions[1].queue[0].text, "Next turn");
    assert!(
        app.commands().is_empty(),
        "close must not cancel, archive or remove anything"
    );
    app.apply(codex(
        "/linked",
        "thread-linked",
        "item/agentMessage/delta",
        json!({"itemId":"reply", "delta":"Continues while closed"}),
    ));
    assert!(app.sessions[1]
        .conversation
        .entries
        .iter()
        .any(|e| e.text.contains("Continues while closed")));
    app.open_project("/main".into());
    let open = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Open(_)))
        .unwrap()
        .0;
    app.apply(Event::Completed(
        open,
        Ok(Reply::Project(ProjectInfo {
            path: "/main".into(),
            name: "Main".into(),
        })),
    ));
    assert_eq!(app.projects[0].path, "/main");
    assert_eq!(app.selected, Some(1));
    assert_eq!(app.sessions[1].draft, "Draft for /linked");
    assert_eq!(app.sessions[1].attachments[0].content, "snapshot");
    assert_eq!(app.sessions[1].reading, 512.0);
    app.close_project("/main");
    app.close_project("/other");
    assert!(app.projects.is_empty());
    assert_eq!(app.selected, None);
    assert_eq!(app.active_project, None);
    let snapshot: Snapshot =
        serde_json::from_value(serde_json::to_value(app.snapshot()).unwrap()).unwrap();
    let mut restored = restore(snapshot);
    assert!(restored.projects.is_empty());
    assert!(restored.selected.is_none());
    assert!(!restored.commands().iter().any(|(_, c)| matches!(
        c,
        Command::Details(_) | Command::BranchDetails(_) | Command::Resume(_)
    )));
    restored.open_project("/main".into());
    let mut commands = restored.commands();
    if let Some((save, _)) = commands
        .iter()
        .find(|(_, c)| matches!(c, Command::Save(..)))
    {
        restored.apply(Event::Completed(*save, Ok(Reply::Done)));
        commands.extend(restored.commands());
    }
    let open = commands
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Open(_)))
        .unwrap()
        .0;
    restored.apply(Event::Completed(
        open,
        Ok(Reply::Project(ProjectInfo {
            path: "/main".into(),
            name: "Main".into(),
        })),
    ));
    assert_eq!(restored.selected, Some(1));
    assert_eq!(restored.sessions[1].draft, "Draft for /linked");
    assert_eq!(restored.sessions[1].attachments[0].content, "snapshot");
    assert_eq!(restored.sessions[1].queue[0].text, "Next turn");
    let mut commands = restored.commands();
    if let Some((save, _)) = commands
        .iter()
        .find(|(_, c)| matches!(c, Command::Save(..)))
    {
        restored.apply(Event::Completed(*save, Ok(Reply::Done)));
        commands.extend(restored.commands());
    }
    assert_eq!(
        commands
            .iter()
            .filter(|(_, c)| matches!(c, Command::BranchDetails(_)))
            .count(),
        2
    );
    assert!(commands
        .iter()
        .any(|(_, c)| matches!(c, Command::Resume(key) if key.id == "thread-linked")));
}

#[test]
fn additional_worktrees_preserve_the_thread_and_prior_success_on_partial_failure() {
    let mut app = Workspace::default();
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let [primary, second, third, created] = ["primary", "second", "third", "created"].map(|name| {
        let path = root.join(name);
        std::fs::create_dir_all(path.join(".git")).unwrap();
        let path = path.canonicalize().unwrap().to_string_lossy().into_owned();
        if name != "created" {
            app.projects.push(ProjectInfo {
                name: name.into(),
                path: path.clone(),
            });
        }
        path
    });
    let index = app.new_session(scope(Provider::Codex, &primary));
    app.sessions[index].remote_id = Some("original".into());
    let key = app.sessions[index].key();
    let create = |app: &mut Workspace, project: String| {
        app.create_worktree(
            Task::CreateWorktree {
                project,
                branch: "feature".into(),
                base: "main".into(),
                directory: String::new(),
            },
            WorktreeDestination::Additional(index),
        )
        .unwrap()
    };
    let first = create(&mut app, second);
    app.apply(Event::Completed(first,Ok(Reply::Task(TaskReply::Worktree(serde_json::from_value(json!({
        "path":created,"project":{"name":"New","path":created},"branch":"feature","main":false,"available":true
    })).unwrap())))));
    let next = create(&mut app, third);
    app.apply(Event::Completed(next, Err("branch already exists".into())));
    assert_eq!(app.sessions.len(), 1);
    assert_eq!(app.sessions[index].key(), key);
    assert_eq!(
        app.sessions[index].projects.as_deref(),
        Some(
            [Binding {
                worktree: created.clone(),
                access: Access::Write
            }]
            .as_slice()
        )
    );
    assert!(app.send(index, "inspect changes".into()));
    let sends: Vec<_> = app
        .commands()
        .into_iter()
        .filter_map(|(_, command)| match command {
            Command::Send(key, _, _, _, _, Some(projects)) => Some((key, projects)),
            _ => None,
        })
        .collect();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].0.id, "original");
    assert_eq!(sends[0].1[0].worktree, created);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn creating_a_worktree_for_home_only_retargets_the_captured_draft() {
    for retargeted in [false, true] {
        let mut app = Workspace::default();
        app.projects.push(ProjectInfo {
            name: "Project".into(),
            path: "/project".into(),
        });
        app.home_select_project("/project".into());
        app.home.draft.text = "Keep my prompt".into();
        app.create_worktree(
            Task::CreateWorktree {
                project: "/project".into(),
                branch: "work/new".into(),
                base: "main".into(),
                directory: String::new(),
            },
            WorktreeDestination::Home(app.home.generation()),
        );
        let req = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Task(Task::CreateWorktree { .. })))
            .unwrap()
            .0;
        if retargeted {
            app.home_select_general();
        }
        app.apply(Event::Completed(req, Ok(Reply::Task(TaskReply::Worktree(serde_json::from_value(json!({
            "path":"/worktrees/new","project":{"name":"New","path":"/worktrees/new"},"branch":"work/new","main":false,"available":true
        })).unwrap())))));
        assert_eq!(
            app.home.draft.project.as_deref(),
            (!retargeted).then_some("/worktrees/new")
        );
        assert_eq!(app.home.draft.text, "Keep my prompt");
        assert!(app.sessions.is_empty());
    }
}

#[test]
fn closed_projects_reject_late_open_and_worktree_discovery_without_changing_navigation() {
    let mut app = Workspace::default();
    for path in ["/main", "/other"] {
        app.projects.push(ProjectInfo {
            path: path.into(),
            name: path.into(),
        });
        app.new_session(scope(Provider::Codex, path));
    }
    app.task(Task::Worktrees {
        project: "/main".into(),
        directory: String::new(),
    });
    app.launch_worktree(
        Task::CreateWorktree {
            project: "/main".into(),
            branch: "new-branch".into(),
            base: "main".into(),
            directory: String::new(),
        },
        Provider::Codex,
    );
    app.open_project("/main".into());
    let commands = app.commands();
    let open = commands
        .iter()
        .find(|(_, c)| matches!(c, Command::Open(_)))
        .unwrap()
        .0;
    let listing = commands
        .iter()
        .find(|(_, c)| matches!(c, Command::Task(Task::Worktrees { .. })))
        .unwrap()
        .0;
    let create = commands
        .iter()
        .find(|(_, c)| matches!(c, Command::Task(Task::CreateWorktree { .. })))
        .unwrap()
        .0;
    app.close_project("/main");
    assert_eq!(
        app.selected,
        Some(1),
        "closing a background project retains selection"
    );
    app.apply(Event::Completed(
        open,
        Ok(Reply::Project(ProjectInfo {
            path: "/main".into(),
            name: "Main".into(),
        })),
    ));
    app.apply(Event::Completed(listing, Ok(Reply::Task(TaskReply::Worktrees(Some(serde_json::from_value(json!({
        "project":{"path":"/main","name":"Main"},"storageDirectory":"/worktrees","branches":["main"],"defaultBase":"main",
        "worktrees":[{"path":"/main","project":{"path":"/main","name":"Main"},"branch":"main","main":true,"locked":null,"prunable":null,"available":true},
        {"path":"/late-linked","project":{"path":"/late-linked","name":"Linked"},"branch":"feature","main":false,"locked":null,"prunable":null,"available":true}]
    })).unwrap()))))));
    app.apply(Event::Completed(create, Ok(Reply::Task(TaskReply::Worktree(serde_json::from_value(json!({
        "path":"/created-linked","project":{"path":"/created-linked","name":"Created"},"branch":"new-branch","main":false,"locked":null,"prunable":null,"available":true
    })).unwrap())))));
    assert_eq!(app.projects.len(), 1);
    assert_eq!(app.projects[0].path, "/other");
    assert!(!app.opening_project());
    assert_eq!(app.active_project.as_deref(), Some("/other"));
    assert_eq!(app.selected, Some(1));
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Open(_) | Command::List(_))));

    app.open_project("/main".into());
    let open = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Open(_)))
        .unwrap()
        .0;
    app.apply(Event::Completed(
        open,
        Ok(Reply::Project(ProjectInfo {
            path: "/main".into(),
            name: "Main".into(),
        })),
    ));
    app.launch_worktree(
        Task::CreateWorktree {
            project: "/main".into(),
            branch: "another".into(),
            base: "main".into(),
            directory: String::new(),
        },
        Provider::Codex,
    );
    let create = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Task(Task::CreateWorktree { .. })))
        .unwrap()
        .0;
    app.apply(Event::Completed(create, Ok(Reply::Task(TaskReply::Worktree(serde_json::from_value(json!({
        "path":"/opening-linked","project":{"path":"/opening-linked","name":"Opening"},"branch":"another","main":false,"locked":null,"prunable":null,"available":true
    })).unwrap())))));
    let open = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Open(_)))
        .unwrap()
        .0;
    app.close_project("/main");
    app.apply(Event::Completed(
        open,
        Ok(Reply::Project(ProjectInfo {
            path: "/opening-linked".into(),
            name: "Opening".into(),
        })),
    ));
    assert!(!app.project_is_open("/main"));
    assert!(!app.project_is_open("/opening-linked"));
    assert_eq!(app.projects.len(), 1);
    assert_eq!(app.selected, Some(1));

    app.projects.push(ProjectInfo {
        path: "/main".into(),
        name: "Main".into(),
    });
    app.sessions[0].remote_id = Some("archived".into());
    app.archive(0, true);
    let archive = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Archive(_, true)))
        .unwrap()
        .0;
    app.apply(Event::Completed(archive, Ok(Reply::Done)));
    app.undo_archive();
    let restore = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Archive(_, false)))
        .unwrap()
        .0;
    app.close_project("/main");
    app.apply(Event::Completed(restore, Ok(Reply::Done)));
    assert_eq!(app.selected, Some(1));
    assert!(!app.sessions[0].archived());
    assert!(!app.project_is_open("/main"));
}

#[test]
fn latest_project_selection_wins_when_validations_complete_out_of_order() {
    let mut workspace = Workspace::default();
    workspace.open_project("/a".into());
    let (a, _) = workspace.commands().pop().unwrap();
    workspace.open_project("/b".into());
    let (b, _) = workspace.commands().pop().unwrap();
    for (request, path) in [(b, "/b"), (a, "/a")] {
        workspace.apply(Event::Completed(
            request,
            Ok(Reply::Project(ProjectInfo {
                name: path.into(),
                path: path.into(),
            })),
        ));
    }
    assert_eq!(workspace.active_project.as_deref(), Some("/b"));
    assert_eq!(workspace.projects.len(), 2);
}

#[test]
fn a_stale_project_reply_cannot_clear_the_current_open_and_a_wrong_reply_ends_it() {
    let mut workspace = Workspace::default();
    workspace.open_project("/first".into());
    let (first, _) = workspace.commands().pop().unwrap();
    workspace.open_project("/second".into());
    let (second, _) = workspace.commands().pop().unwrap();

    workspace.apply(Event::Completed(first, Err("Old error".into())));
    assert!(workspace.opening_project());
    assert!(workspace.error.is_none());

    workspace.apply(Event::Completed(second, Ok(Reply::Done)));
    assert!(!workspace.opening_project());
    assert_eq!(
        workspace.error.as_deref(),
        Some("Unexpected project response")
    );
}

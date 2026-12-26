use super::*;

#[test]
fn repairing_codex_origins_persists_only_the_corrected_links() {
    use caelum_protocol::SessionOrigin::Subagent;

    let mut original = Workspace::default();
    let scope = scope(Provider::Codex, "/scratch");
    for (id, parent, entry) in [
        ("worker", "chat", "codex-task"),
        ("chat", "worker", "codex-message"),
        ("nested", "worker", "codex-nested"),
    ] {
        let index = original.new_background_session(scope.clone());
        let session = &mut original.sessions[index];
        session.remote_id = Some(id.into());
        session.origin = Some(Subagent {
            parent_remote_id: parent.into(),
            entry_id: entry.into(),
        });
    }
    let mut snapshot = original.snapshot();
    let chat = &mut snapshot.sessions[1];
    chat.unbound = true;
    chat.draft = "Unsent draft".into();
    chat.queue.push(QueuedPrompt {
        text: "Queued follow-up".into(),
        options: Options::default(),
        skills: Vec::new(),
        provider_command: false,
    });
    chat.previous_threads = Arc::new(vec![crate::application::persistence::PreviousThread {
        key: SessionKey {
            scope: Scope {
                provider: Provider::OpenCode,
                ..scope
            },
            id: "ses_previous".into(),
        },
        context: crate::remote::Chat {
            messages: vec![crate::remote::Message::User("Earlier prompt".into())],
            clipped: false,
        },
    }]);
    snapshot.sessions[2].archived = true;
    let mut expected = snapshot.clone();
    expected.sessions[1].origin = None;

    for pass in 0..2 {
        let decoded = serde_json::from_value(serde_json::to_value(snapshot).unwrap()).unwrap();
        let mut app = Workspace::default();
        app.enable_store("/unused-in-reducer-test".into());
        let (load, _) = app.commands().pop().unwrap();
        app.apply(Event::Completed(
            load,
            Ok(Reply::Snapshot(Some(Box::new(decoded)))),
        ));
        assert_eq!(
            app.general_sidebar_sessions("", false),
            [FeedSession::Local(1)]
        );
        assert_eq!(app.tab_owner(0), Some(1));
        assert_eq!(app.snapshot(), expected);
        let saves: Vec<_> = app
            .commands()
            .into_iter()
            .filter_map(|(_, cmd)| match cmd {
                Command::Save(_, saved) => Some(saved),
                _ => None,
            })
            .collect();
        if pass == 0 {
            assert_eq!(saves.len(), 1);
            assert_eq!(*saves[0], expected);
        } else {
            assert!(saves.is_empty());
        }
        snapshot = app.snapshot();
    }
}

#[test]
fn durable_submission_waits_for_its_snapshot_but_not_for_later_typing() {
    let mut app = Workspace::default();
    let index = app.new_session(scope(Provider::Codex, "/a"));
    app.enable_store("/unused-in-reducer-test".into());
    let (load, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(load, Ok(Reply::Snapshot(None))));
    app.sessions[index].draft = "durable prompt".into();
    assert!(app.send(index, "durable prompt".into()));
    let (save, command) = app.commands().pop().unwrap();
    let Command::Save(_, snapshot) = command else {
        panic!("save must precede provider admission")
    };
    assert_eq!(
        snapshot.sessions[index]
            .pending_submission
            .as_ref()
            .map(|p| p.text.as_str()),
        Some("durable prompt")
    );
    app.sessions[index].draft = "newer draft".into();
    assert!(app.commands().is_empty());
    app.apply(Event::Completed(save, Ok(Reply::Done)));
    let commands = app.commands();
    assert_eq!(
        commands
            .iter()
            .filter(|(_, c)| matches!(c, Command::Start(..)))
            .count(),
        1
    );
    assert!(commands.iter().any(
        |(_, c)| matches!(c, Command::Save(_, s) if s.sessions[index].draft == "newer draft")
    ));
}

#[test]
fn failed_disk_write_blocks_admission_and_retry_keeps_the_original_prompt() {
    let mut app = Workspace::default();
    let index = app.new_session(scope(Provider::Codex, "/a"));
    app.enable_store("/unused-in-reducer-test".into());
    let (load, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(load, Ok(Reply::Snapshot(None))));
    app.send(index, "keep through disk failure".into());
    let (failed_save, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(failed_save, Err("disk full".into())));
    assert!(app.commands().is_empty());
    assert_eq!(
        app.snapshot().sessions[index]
            .pending_submission
            .as_ref()
            .map(|p| p.text.as_str()),
        Some("keep through disk failure")
    );
    app.retry_save();
    let (save, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(failed_save, Ok(Reply::Done)));
    assert!(app.commands().is_empty());
    app.apply(Event::Completed(save, Ok(Reply::Done)));
    assert!(matches!(
        app.commands().as_slice(),
        [(_, Command::Start(..))]
    ));
}

#[test]
fn enabling_persistence_twice_cannot_replace_an_active_load() {
    let mut app = Workspace::default();
    app.enable_store("original.json".into());
    let (load, _) = app.commands().pop().unwrap();
    app.enable_store("replacement.json".into());
    assert!(app.commands().is_empty());
    assert!(!app.restored());

    app.apply(Event::Completed(load, Ok(Reply::Snapshot(None))));
    assert!(app.restored());
    assert!(matches!(
        app.commands().as_slice(),
        [(_, Command::Save(store, _))] if store.0 == std::path::Path::new("original.json")
    ));
}

#[test]
fn workspace_roundtrip_keeps_drafts_and_unknown_versions_are_not_imported() {
    let directory = std::env::temp_dir().join(format!(
        "caelum-snapshot-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let store = Store(directory.join("workspace.json"));
    let mut app = Workspace::default();
    app.preferences.theme_family = "nord".into();
    app.preferences.accent_color = "teal".into();
    let index = app.new_session(scope(Provider::OpenCode, "/project with spaces"));
    app.sessions[index].draft = "café ☁️\nnext line".into();
    app.attach(
        index,
        Attachment::new("a.rs".into(), "内容".into(), Some((2, 2)), false),
    );
    store.save(&app.snapshot()).unwrap();
    assert_eq!(store.load().unwrap(), Some(app.snapshot()));
    let mut legacy = serde_json::to_value(app.snapshot()).unwrap();
    legacy["preferences"]["density"] = "default".into();
    let legacy_preferences = legacy["preferences"].as_object_mut().unwrap();
    legacy_preferences.remove("uiFont");
    legacy_preferences.remove("codeFont");
    std::fs::write(&store.0, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let migrated = store.load().unwrap().unwrap();
    assert_eq!(
        migrated.preferences.density,
        crate::application::TranscriptDensity::Comfortable
    );
    assert!(migrated.preferences.ui_font.is_empty());
    assert!(migrated.preferences.code_font.is_empty());
    for mode in ["light", "dark", "system"] {
        for black in [false, true] {
            let mut old = serde_json::to_value(app.snapshot()).unwrap();
            old["preferences"]["theme"] = mode.into();
            old["preferences"]["blackBackgrounds"] = black.into();
            std::fs::write(&store.0, serde_json::to_vec(&old).unwrap()).unwrap();
            let migrated = store.load().unwrap().unwrap();
            assert_eq!(migrated.preferences.theme, mode);
            assert_eq!(
                migrated.preferences.theme_family,
                if black { "vercel" } else { "nord" }
            );
            assert_eq!(
                migrated.preferences.accent_color,
                if black { "theme" } else { "teal" }
            );
            assert_eq!(migrated.sessions, app.snapshot().sessions);
            store.save(&migrated).unwrap();
            assert_eq!(store.load().unwrap(), Some(migrated.clone()));
            assert!(serde_json::to_value(migrated).unwrap()["preferences"]
                .get("blackBackgrounds")
                .is_none());
        }
    }
    let mut future = app.snapshot();
    future.version = 2;
    assert!(store.save(&future).is_err());
    std::fs::write(&store.0, serde_json::to_vec(&future).unwrap()).unwrap();
    assert!(store.load().is_err());
    assert_eq!(
        serde_json::from_slice::<Snapshot>(&std::fs::read(&store.0).unwrap())
            .unwrap()
            .version,
        2
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn restart_accepts_new_background_prompts_without_replaying_recovered_work() {
    let mut original = Workspace::default();
    let sc = scope(Provider::Codex, "/a");
    let pending = original.new_session(sc.clone());
    assert!(original.send(pending, "unconfirmed".into()));
    let idle = original.new_background_session(sc);
    original.sessions[idle].remote_id = Some("idle".into());

    let mut restored = Workspace::default();
    restored.enable_store("/unused-in-reducer-test".into());
    let (load, _) = restored.commands().pop().unwrap();
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(original.snapshot())))),
    ));
    assert!(restored.send_background(pending, "blocked".into()).is_err());
    restored.send_background(idle, "new work".into()).unwrap();
    assert!(restored.sessions[idle].loading());
    assert_eq!(restored.sessions[idle].queue[0].text, "new work");
    assert_eq!(restored.sessions[pending].queue.len(), 1);
    assert_eq!(restored.sessions[pending].queue[0].text, "unconfirmed");
    assert!(!restored.sessions[pending].working());
}

#[test]
fn restart_preserves_unsent_and_unacknowledged_prompts_and_pauses_all_queues() {
    let mut original = Workspace::default();
    let index = original.new_session(scope(Provider::Codex, "/a"));
    original.sessions[index].failed_prompt = Some("previous failed prompt".into());
    original.send(index, "pending admission".into());
    original.send(index, "queued after admission".into());
    original.sessions[index].draft = "newer draft".into();
    let mut restored = Workspace::default();
    restored.enable_store("/unused-in-reducer-test".into());
    let (load, _) = restored.commands().pop().unwrap();
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(original.snapshot())))),
    ));
    assert_eq!(restored.sessions[index].draft, "newer draft");
    assert_eq!(
        restored.sessions[index].failed_prompt.as_deref(),
        Some("previous failed prompt")
    );
    assert_eq!(
        restored.sessions[index]
            .queue
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>(),
        ["pending admission", "queued after admission"]
    );
    assert!(restored.sessions[index].queue_paused());
    assert!(!restored
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Start(..) | Command::Send(..))));
}

#[test]
fn saving_errors_never_block_cancellation_or_permission_replies() {
    let mut app = Workspace::default();
    let index = started(&mut app, scope(Provider::Codex, "/a"), "s");
    app.enable_store("/unused-in-reducer-test".into());
    let (load, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(load, Ok(Reply::Snapshot(None))));
    let (save, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(save, Err("disk full".into())));
    app.cancel(index);
    app.approve(
        caelum_protocol::ApprovalPrompt {
            attempt: "fixture".into(),
            repeatable: None,
            provider: "codex".into(),
            project_path: "/a".into(),
            session_id: Some("s".into()),
            request_id: "approval".into(),
            summary: "Test".into(),
            description: String::new(),
        },
        caelum_protocol::ApprovalDecision::Deny,
    );
    let commands = app.commands();
    assert!(commands
        .iter()
        .any(|(_, c)| matches!(c, Command::Cancel(_))));
    assert!(commands
        .iter()
        .any(|(_, c)| matches!(c, Command::Approve(..))));
}

#[test]
fn archive_delete_and_worktree_removal_do_not_wait_for_in_flight_saves() {
    let mut app = Workspace::default();
    let active = app.new_session(scope(Provider::Codex, "/a"));
    app.sessions[active].remote_id = Some("s-active".into());
    let archived = app.new_session(scope(Provider::Codex, "/a"));
    app.sessions[archived].remote_id = Some("s-archived".into());
    app.sessions[archived].archive_fixture(ArchiveFixture::Stable(true));
    app.enable_store("/unused-in-reducer-test".into());
    let (load, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(load, Ok(Reply::Snapshot(None))));
    let (save, command) = app.commands().pop().unwrap();
    assert!(matches!(command, Command::Save(..)));

    app.open_project("/b".into());
    app.archive(active, true);
    assert!(app.delete_archived_session(archived));
    app.task(Task::RemoveWorktree {
        project: "/a".into(),
        path: "/worktrees/a".into(),
        discard: None,
    });
    let commands = app.commands();
    assert!(commands
        .iter()
        .any(|(_, c)| matches!(c, Command::Open(path) if path == "/b")));
    assert!(commands
        .iter()
        .any(|(_, c)| matches!(c, Command::Archive(_, true))));
    assert!(commands
        .iter()
        .any(|(_, c)| matches!(c, Command::DeleteSession(_))));
    assert!(commands
        .iter()
        .any(|(_, c)| matches!(c, Command::Task(Task::RemoveWorktree { .. }))));

    app.apply(Event::Completed(save, Ok(Reply::Done)));
}

#[test]
fn pinned_sessions_and_bookmarks_persist_and_order_above_unpinned() {
    let mut app = Workspace::default();
    app.projects.push(caelum_protocol::ProjectInfo {
        name: "a".into(),
        path: "/a".into(),
    });
    let older = started(&mut app, scope(Provider::Codex, "/a"), "s-old");
    app.sessions[older].last_activity = Some(100);
    let newer = started(&mut app, scope(Provider::Codex, "/a"), "s-new");
    app.sessions[newer].last_activity = Some(200);

    assert_eq!(
        app.sidebar_sessions(None, "", false),
        vec![
            crate::application::FeedSession::Local(newer),
            crate::application::FeedSession::Local(older),
        ]
    );

    assert!(app.toggle_pin(older));
    assert_eq!(
        app.sidebar_sessions(None, "", false),
        vec![
            crate::application::FeedSession::Local(older),
            crate::application::FeedSession::Local(newer),
        ]
    );

    assert!(app.toggle_bookmark(older, "msg-1".into()));
    assert!(app.sessions[older].is_bookmarked("msg-1"));
    assert!(app.toggle_bookmark(older, "msg-2".into()));
    assert!(!app.toggle_bookmark(older, "msg-1".into()));
    assert!(!app.sessions[older].is_bookmarked("msg-1"));
    assert!(app.sessions[older].is_bookmarked("msg-2"));

    let snapshot = app.snapshot();
    let json = serde_json::to_string(&snapshot).unwrap();
    let decoded: crate::application::Snapshot = serde_json::from_str(&json).unwrap();
    assert!(decoded.sessions[older].pinned);
    assert_eq!(
        decoded.sessions[older].bookmarked_entries,
        vec!["msg-2".to_owned()]
    );

    let mut restored = Workspace::default();
    restored.enable_store("/unused-in-reducer-test".into());
    let (load, _) = restored.commands().pop().unwrap();
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(decoded)))),
    ));
    assert!(restored.sessions[older].pinned);
    assert!(restored.sessions[older].is_bookmarked("msg-2"));
    assert!(!restored.sessions[newer].pinned);
}

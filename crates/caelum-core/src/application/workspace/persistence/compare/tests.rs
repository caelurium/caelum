use super::*;
use crate::application::{ArchiveFixture, Attachment, Command, Event, Provider, Reply, Scope};
use serde_json::{json, Value};

#[test]
#[ignore = "opt-in costs of workspace projection, discovery and conversation updates"]
fn projection_cost_profile() {
    let mut app = Workspace::default();
    for i in 0..48 {
        app.new_session(Scope {
            project: format!("/worktrees/evaluation/task-{i}"),
            provider: Provider::Codex,
        });
    }
    for i in 0..221 {
        let path = format!("/worktrees/evaluation/task-{i}");
        app.services.checkouts.entry(path.clone()).or_default();
        app.preferences.files.entry(path).or_default();
    }
    let snapshot = app.snapshot();
    fn measure(label: &str, mut f: impl FnMut()) {
        let mut times = vec![];
        for _ in 0..360 {
            let now = std::time::Instant::now();
            f();
            times.push(now.elapsed());
        }
        times.sort();
        eprintln!(
            "cost {label} p50 {:?} p95 {:?} max {:?}",
            times[180], times[342], times[359]
        );
    }
    measure("preferences", || {
        assert!(app.matches_preferences(&snapshot.preferences))
    });
    measure("unchanged", || assert!(app.matches_snapshot(&snapshot)));
    measure("snapshot", || {
        std::hint::black_box(app.snapshot());
    });
    for (label, count) in [("empty", 0), ("populated", 220)] {
        for i in 0..count {
            for provider in Provider::ALL {
                let scope = Scope {
                    project: format!("/worktrees/evaluation/task-{i}"),
                    provider,
                };
                app.refresh_choices_for(scope.clone());
                app.discover_sessions(scope);
            }
        }
        eprintln!("pending {} {}", label, app.pending.len());
        measure(&format!("queues-{label}"), || {
            for index in 0..app.sessions.len() {
                app.advance_queue(index);
            }
        });
        measure(&format!("details-{label}"), || app.schedule_details());
    }
    let session = app.sessions.last_mut().unwrap();
    session.remote_id = Some("thread".into());
    let scope = session.scope.clone();
    let delta = json!({"threadId":"thread","itemId":"answer","delta":"next token "});
    measure("delta", || {
        app.provider_event(
            &scope.project,
            scope.provider,
            "item/agentMessage/delta",
            &delta,
        )
    });
    let messages: Vec<_> = (0..512)
        .map(|n| {
            json!({"id":format!("msg_{n}"),"type":"assistant",
            "time":{"created":n,"completed":n+1},
            "content":[{"type":"text","text":"Some typical conversation text."}]})
        })
        .collect();
    let mut chat = crate::application::Conversation::default();
    measure("initial-history", || {
        chat = Default::default();
        chat.history(Provider::OpenCode, &messages, false);
    });
    measure("refresh-history", || {
        chat.history(Provider::OpenCode, &messages, false);
    });
    chat.history(
        Provider::OpenCode,
        &[json!({"id":"live","type":"assistant",
        "content":[{"type":"text","text":"A short prefix with next token "}]})],
        false,
    );
    let chunk = json!({"assistantMessageID":"live","delta":"next token ".repeat(8)});
    measure("overlapping-delta", || {
        chat.apply(Provider::OpenCode, "session.text.delta", &chunk);
    });
    let summaries: Vec<_> = (0..128)
        .map(|i| crate::application::Summary {
            key: crate::application::SessionKey {
                scope: scope.clone(),
                id: format!("thread-{i}"),
            },
            title: format!("Session {i}"),
            updated_at: None,
            parent_id: None,
            working: false,
            options: Default::default(),
        })
        .collect();
    measure("summaries", || {
        app.apply_summaries(1, &scope, summaries.clone(), false);
    });
}

fn workspace() -> Workspace {
    let mut app = Workspace::default();
    for project in ["/a", "/b", "/c"] {
        app.new_session(Scope {
            project: project.into(),
            provider: Provider::Codex,
        });
    }
    app.sessions[0].attachments.push(Attachment::new(
        "src/context.rs".into(),
        "saved context".into(),
        None,
        false,
    ));
    app
}

#[test]
fn every_persisted_field_participates_in_change_detection() {
    let app = workspace();
    let original = app.snapshot();
    assert!(app.matches_snapshot(&original));
    let check = |section: Option<&str>, key: &str, value: Value| {
        let mut data = serde_json::to_value(&original).unwrap();
        let target = match section {
            Some("sessions") => &mut data["sessions"][0],
            Some(section) => &mut data[section],
            None => &mut data,
        };
        target[key] = value;
        let changed: Snapshot = serde_json::from_value(data).unwrap();
        assert_ne!(changed, original, "{section:?}/{key}");
        assert!(!app.matches_snapshot(&changed), "{section:?}/{key}");
    };
    for (key, value) in [
        ("local_id", json!(uuid::Uuid::new_v4())),
        ("last_activity", json!(12)),
        ("scope", json!({"project":"/other","provider":"opencode"})),
        ("remote_id", json!("remote")),
        ("vm_link", json!({"checkout":"vm", "thread":"chat"})),
        ("title", json!("New title")),
        ("title_refresh_turns", json!(2)),
        ("manual_title", json!(true)),
        (
            "brief",
            json!({"entry":"turn-1", "progress":"Updated docs"}),
        ),
        ("options", json!({"model":"new-model"})),
        ("draft", json!("edited draft")),
        ("attachments", json!([])),
        ("failed_prompt", json!("retry me")),
        ("pending_submission", json!({"text":"pending","options":{}})),
        ("queue", json!([{"text":"queued","options":{}}])),
        (
            "inbox",
            json!([{"id":"queued","text":"pending","state":"pending","created":1,"pending":false}]),
        ),
        ("archived", json!(true)),
        ("reading", json!(12.5)),
        ("unread", json!(true)),
    ] {
        check(Some("sessions"), key, value);
    }
    for (key, value) in [
        ("files", json!({"/a":{"tabs":["src/a.rs"]}})),
        ("theme", json!("dark")),
        ("themeFamily", json!("nord")),
        ("lightThemeFamily", json!("linear")),
        ("darkThemeFamily", json!("vercel")),
        ("accentColor", json!("teal")),
        ("density", json!("relaxed")),
        ("contrast", json!(1)),
        ("translucentSidebar", json!(true)),
        ("uiFont", json!("Inter")),
        ("codeFont", json!("MonoLisa")),
        ("groupToolCalls", json!(false)),
        ("peacefulMode", json!(true)),
        ("sessionScope", json!("currentProject")),
        ("projectOrder", json!(["/b", "", "/a"])),
        ("pinnedProjects", json!(["/b", "/a"])),
        ("defaultProvider", json!("opencode")),
        ("worktreeDirectory", json!("checkouts")),
        ("worktreeExpanded", json!({"/a":true})),
        ("providers", json!({"codex":{"model":"new-model"}})),
        ("focusModels", json!({"codex":"mini"})),
        ("favoriteModels", json!({"codex":["new-model"]})),
        ("notifications", json!(false)),
        ("notificationMode", json!("always")),
        ("soundVolume", json!(75)),
        ("backgroundShells", json!(false)),
        ("inputNeeded", json!(false)),
    ] {
        check(Some("preferences"), key, value);
    }
    for (key, value) in [
        ("text", json!("Home draft")),
        ("project", json!("/b")),
        ("provider", json!("opencode")),
        ("options", json!({"model":"home-model"})),
        ("attachments", json!(app.sessions[0].attachments)),
    ] {
        check(Some("home"), key, value);
    }
    for (key, value) in [
        ("version", json!(2)),
        ("home", json!({"text":"saved home draft"})),
        ("projects", json!([{"name":"Project","path":"/a"}])),
        ("sessions", json!([])),
        ("selected", json!(0)),
        ("open_tabs", json!([{"local":1}])),
        ("remembered", json!({"/a":1})),
        ("remembered_checkouts", json!({"/a":1})),
        ("managed_worktrees", json!(["/a/tree"])),
        ("project_roots", json!({"/a/tree":"/a"})),
    ] {
        check(None, key, value);
    }
}

#[test]
fn projection_handles_forgotten_indices_and_live_file_overrides() {
    use crate::application::FeedSession::{Local, Vm};
    let mut app = workspace();
    app.sessions[1].archive_fixture(ArchiveFixture::Forgotten);
    let remote = Vm(crate::remote::VmLink {
        checkout: "vm".into(),
        thread: "chat".into(),
    });
    app.open_tabs = vec![Local(2), Local(1), remote.clone(), Local(0)];
    assert_eq!(app.snapshot().open_tabs, [Local(1), remote, Local(0)]);
    app.remembered.insert("/forgotten".into(), 1);
    app.remembered.insert("/invalid".into(), usize::MAX);
    app.remembered_checkouts.insert("/forgotten".into(), 1);
    app.remembered_checkouts
        .insert("/invalid".into(), usize::MAX);
    for path in ["", "/a", "/saved-only"] {
        let files = app.preferences.files.entry(path.into()).or_default();
        files.tabs = vec!["remembered.rs".into()];
        files.selected = Some("remembered.rs".into());
        files.scroll.insert("remembered.rs".into(), [2.0, 42.0]);
        files.line.insert("remembered.rs".into(), 5);
        files.expanded.insert("src".into());
    }
    for path in ["", "/a", "/checkout-only"] {
        let checkout = app.services.checkouts.entry(path.into()).or_default();
        checkout.tabs = vec!["live.rs".into()];
        checkout.selected_file = Some("live.rs".into());
    }
    for selected in [None, Some(0), Some(1), Some(2), Some(500)] {
        app.selected = selected;
        let snapshot = app.snapshot();
        assert!(app.matches_snapshot(&snapshot));
        let mut changed = snapshot.clone();
        changed.preferences.files.get_mut("/a").unwrap().selected = None;
        assert!(!app.matches_snapshot(&changed));
    }
    let snapshot = app.snapshot();
    app.preferences.files.get_mut("/a").unwrap().tabs.clear();
    app.services.checkouts.get_mut("").unwrap().tabs.clear();
    app.sessions[1].draft = "forgotten edits".into();
    assert_eq!(app.snapshot(), snapshot);
    assert!(app.matches_snapshot(&snapshot));
    for field in ["scroll", "line", "expanded"] {
        let mut data = serde_json::to_value(&snapshot).unwrap();
        data["preferences"]["files"]["/a"][field] = if field == "expanded" {
            json!([])
        } else {
            json!({})
        };
        let changed = serde_json::from_value(data).unwrap();
        assert!(!app.matches_snapshot(&changed), "{field}");
    }
    app.services.checkouts.remove("/checkout-only");
    assert!(!app.matches_snapshot(&snapshot));
}

#[test]
fn snapshots_keep_their_own_checkpoint_and_attachment_contents() {
    let mut app = workspace();
    app.sessions[0].record_checkpoint(crate::checkpoints::TurnCheckpoint {
        id: "turn".into(),
        tree_oid: "tree".into(),
        ref_name: "refs/caelum/checkpoint".into(),
        prompt_excerpt: "Check edits".into(),
        created_at: 1,
        turn_id: None,
    });
    let saved = app.snapshot();
    let data = serde_json::to_value(&saved).unwrap();
    assert_eq!(data["sessions"][0]["checkpoints"][0]["id"], "turn");
    assert!(app.matches_snapshot(&serde_json::from_value(data).unwrap()));

    app.sessions[0].checkpoints[0].turn_id = Some("provider-id".into());
    assert!(!app.matches_snapshot(&saved));
    assert_eq!(saved.sessions[0].checkpoints[0].turn_id, None);
    let next = app.snapshot();
    app.sessions[0].attachments[0].content = "other context".into();
    assert!(!app.matches_snapshot(&next));
    assert_eq!(next.sessions[0].attachments[0].content, "saved context");
    app.sessions[0].attachments[0].content = "saved context".into();
    assert!(app.matches_snapshot(&next));
    let pending = app.snapshot();
    app.sessions[0].attachments.clear();
    assert!(!app.matches_snapshot(&pending));
    assert_eq!(pending.sessions[0].attachments[0].content, "saved context");
}

#[test]
fn file_projection_detects_extra_keys_even_when_the_other_map_covers_every_saved_path() {
    let mut app = workspace();
    for path in ["/b", "/d"] {
        app.preferences.files.entry(path.into()).or_default();
        app.services.checkouts.entry(path.into()).or_default();
    }
    let saved = app.snapshot();
    for path in ["/a", "/c", "/e"] {
        app.services.checkouts.entry(path.into()).or_default();
        assert!(!app.matches_snapshot(&saved));
        app.services.checkouts.remove(path);
        app.preferences.files.entry(path.into()).or_default();
        assert!(!app.matches_snapshot(&saved));
        app.preferences.files.remove(path);
        assert!(app.matches_snapshot(&saved));
    }
}

#[test]
fn released_submissions_keep_their_order_ahead_of_new_commands() {
    let mut app = workspace();
    app.enable_store("/unused-in-reducer-test".into());
    let (load, Command::Load(_)) = app.commands().pop().unwrap() else {
        panic!("expected store load");
    };
    app.apply(Event::Completed(load, Ok(Reply::Snapshot(None))));
    assert!(app.send(1, "first".into()));
    app.test_sound();
    assert!(app.send(2, "second".into()));
    let commands = app.commands();
    let [(_, Command::Sound(_)), (save, Command::Save(..))] = commands.as_slice() else {
        panic!("only the sound can bypass the save");
    };
    app.apply(Event::Completed(*save, Ok(Reply::Done)));
    app.test_sound();
    assert!(matches!(
        app.commands().as_slice(),
        [(_, Command::Start(first, _)), (_, Command::Start(second, _)), (_, Command::Sound(_))]
            if first.project == "/b" && second.project == "/c"
    ));
}

#[test]
fn direct_edits_save_again_but_transcript_updates_do_not() {
    let mut app = workspace();
    app.enable_store("/unused-in-reducer-test".into());
    let load = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Load(_)))
        .unwrap()
        .0;
    app.apply(Event::Completed(load, Ok(Reply::Snapshot(None))));
    let save = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Save(..)))
        .unwrap()
        .0;
    app.apply(Event::Completed(save, Ok(Reply::Done)));

    app.commands();
    app.sessions[0]
        .conversation
        .optimistic("message".into(), "transcript only".into());
    assert!(app.commands().is_empty());
    app.sessions[0].attachments[0].content = "edited context".into();
    app.sessions[0].draft = "later typing".into();
    app.preferences.theme_family = "nord".into();
    let commands = app.commands();
    let [(save, Command::Save(_, snapshot))] = commands.as_slice() else {
        panic!("expected a new save")
    };
    assert_eq!(snapshot.sessions[0].draft, "later typing");
    assert_eq!(
        snapshot.sessions[0].attachments[0].content,
        "edited context"
    );
    app.sessions[0].draft = "typing during save".into();
    assert!(app.commands().is_empty());
    app.apply(Event::Completed(*save, Ok(Reply::Done)));
    assert!(app.commands().iter().any(
        |(_, c)| matches!(c, Command::Save(_, s) if s.sessions[0].draft == "typing during save")
    ));
}

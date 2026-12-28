use super::*;

fn connected(app: &mut Workspace, provider: Provider, project: &str, id: &str) -> usize {
    let index = app.new_session(scope(provider, project));
    app.sessions[index].remote_id = Some(id.into());
    app.sessions[index].title = "Original title".into();
    index
}

fn event(
    project: &str,
    session: &str,
    id: &str,
    method: &str,
    mut data: serde_json::Value,
) -> Event {
    data["sessionID"] = session.into();
    Event::OpenCode(OpenCodeEvent {
        project_path: project.into(),
        event_type: method.into(),
        id: Some(id.into()),
        created: None,
        data,
        location: None,
    })
}

fn succeeded(app: &mut Workspace, index: usize, turn: usize) {
    let key = app.sessions[index].key().unwrap();
    app.apply(event(
        &key.scope.project,
        &key.id,
        &format!("success-{turn}"),
        "session.execution.succeeded",
        json!({}),
    ));
}

fn focus_request(app: &mut Workspace) -> (u64, String) {
    let mut requests = app
        .commands()
        .into_iter()
        .filter_map(|(id, command)| match command {
            Command::SessionFocus(key, model, text) => {
                assert_eq!(key.id, "one");
                assert_eq!(model, "local/mini");
                Some((id, text))
            }
            Command::RegenerateTitle(_) => panic!("two title generators"),
            _ => None,
        });
    let request = requests.next().expect("one focus request");
    assert!(requests.next().is_none());
    request
}

fn start(id: &str) -> Event {
    event("/a", "one", id, "session.execution.started", json!({}))
}

fn generated(id: u64, label: serde_json::Value) -> Event {
    Event::Completed(id, Ok(Reply::Generated(label.to_string())))
}

fn begin_focus(app: &mut Workspace) -> (usize, u64) {
    let index = connected(app, Provider::OpenCode, "/a", "one");
    let scope = app.sessions[index].scope.clone();
    app.set_focus_model(&scope, Some("local/mini".into()));
    app.sessions[index].options.model = Some("local/main".into());
    assert!(app.send(
        index,
        "Polish slider\n\n<caelum-file-context>private file".into()
    ));
    let send = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Send(..)))
        .unwrap()
        .0;
    app.apply(start("start"));
    app.apply(Event::Completed(send, Ok(Reply::Done)));
    let (request, text) = focus_request(app);
    assert!(text.contains("Polish slider") && !text.contains("private file"));
    (index, request)
}

#[test]
fn focus_follows_the_current_task_across_tabs_and_reuses_the_saved_outcome() {
    let mut app = Workspace::default();
    let (index, request) = begin_focus(&mut app);
    let other = connected(&mut app, Provider::Codex, "/a", "one");
    assert!(app.focus_model(&app.sessions[other].scope).is_none());
    let label = json!({"title":"Reasoning slider", "progress":"Testing compact layouts"});
    app.apply(generated(request, label));
    let rename = app
        .commands()
        .into_iter()
        .find(|(_, c)| {
            matches!(c, Command::Rename(k, title)
                if k.scope == app.sessions[index].scope && title == "Reasoning slider")
        })
        .unwrap()
        .0;
    app.apply(Event::Completed(rename, Ok(Reply::Done)));
    assert_eq!(
        app.sessions[index].focus_progress(),
        Some("Testing compact layouts")
    );
    assert_eq!(
        app.sessions[index].options.model.as_deref(),
        Some("local/main")
    );
    assert_eq!(app.sessions[other].title, "Original title");
    assert_eq!(app.selected, Some(other));
    app.apply(event(
        "/a",
        "one",
        "update",
        "session.text.ended",
        json!({"assistantMessageID":"answer","text":"Checks passed. Review #724."}),
    ));
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::SessionFocus(..))));
    succeeded(&mut app, index, 1);
    let (request, prompt) = focus_request(&mut app);
    assert!(prompt.contains("Review #724"));
    let label = json!({"title":null, "progress":"Checks passed", "next":"Review #724"});
    app.apply(generated(request, label));
    assert!(app.session_matches(&app.sessions[index], "slider #724"));
    let mut restored = Workspace::default();
    restored.enable_store("/unused-in-reducer-test".into());
    let load = restored.commands().pop().unwrap().0;
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(app.snapshot())))),
    ));
    let session = &restored.sessions[index];
    assert_eq!(session.title, "Reasoning slider");
    assert_eq!(session.focus_progress(), Some("Checks passed"));
    assert_eq!(session.focus_next(), Some("Review #724"));
    assert_eq!(restored.focus_model(&session.scope), Some("local/mini"));
    assert!(!restored
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::SessionFocus(..))));
}

#[test]
fn focus_coalesces_completion_and_preserves_manual_titles_and_newer_settings() {
    let mut app = Workspace::default();
    let (index, request) = begin_focus(&mut app);
    let owner = app.sessions[index].key().unwrap();
    assert!(app.rename_session(index, &owner, "My slider"));
    let rename = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Rename(..)))
        .unwrap()
        .0;
    app.apply(Event::Completed(rename, Ok(Reply::Done)));
    succeeded(&mut app, index, 1);
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::SessionFocus(..))));
    app.apply(Event::Completed(request, Err("timeout".into())));
    let (request, _) = focus_request(&mut app);
    let label = json!({"title":"Another title", "progress":"Updated colours"}).to_string();
    app.apply(Event::Completed(
        request,
        Ok(Reply::Generated(label.clone())),
    ));
    assert_eq!(
        app.sessions[index].focus_progress(),
        Some("Updated colours")
    );
    assert_eq!(app.sessions[index].title, "My slider");
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Rename(..))));
    app.apply(start("next"));
    let (late, _) = focus_request(&mut app);
    app.set_focus_model(&owner.scope, None);
    app.apply(Event::Completed(late, Ok(Reply::Generated(label))));
    assert_eq!(app.sessions[index].focus_progress(), None);
    assert!(app.sessions[index].error.is_none());
}

#[test]
fn focus_ignores_retries_invalid_output_and_previous_turn_results() {
    let mut app = Workspace::default();
    let (index, request) = begin_focus(&mut app);
    app.apply(start("retry"));
    app.apply(Event::Completed(
        request,
        Ok(Reply::Generated("not JSON".into())),
    ));
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::SessionFocus(..) | Command::Rename(..))));
    assert!(app.sessions[index].error.is_none());
    let entries = &mut app.sessions[index].conversation.entries;
    for i in 0..8 {
        entries.push(Entry::new(
            format!("answer-{i}"),
            EntryKind::Assistant,
            format!("Updated file {i}"),
            true,
        ));
    }
    for (kind, text) in [
        (EntryKind::Tool, "tool output"),
        (EntryKind::Reasoning, "internal reasoning"),
    ] {
        entries.push(Entry::new(text.into(), kind, text.into(), true));
    }
    succeeded(&mut app, index, 1);
    let (late, prompt) = focus_request(&mut app);
    assert!(prompt.contains("Polish slider") && prompt.contains("Updated file 7"));
    for hidden in [
        "Updated file 0",
        "private file",
        "tool output",
        "internal reasoning",
    ] {
        assert!(!prompt.contains(hidden));
    }
    app.apply(start("new"));
    let (current, _) = focus_request(&mut app);
    let old = json!({"progress":"Old outcome","title":"Old task"});
    app.apply(generated(late, old));
    assert!(app.sessions[index].focus_progress().is_none());
    let update = json!({"progress":"Preparing release"});
    app.apply(generated(current, update));
    assert_eq!(
        app.sessions[index].focus_progress(),
        Some("Preparing release")
    );
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Rename(..))));
}

#[test]
fn focus_survives_antigravity_replay_but_not_newer_history() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::Antigravity, "/a", "one");
    let scope = app.sessions[index].scope.clone();
    app.set_focus_model(&scope, Some("local/mini".into()));
    app.sessions[index]
        .conversation
        .optimistic("local-1".into(), "Ship release".into());
    app.apply(antigravity_event(
        "/a",
        "one",
        "agent_message_chunk",
        json!({"content":{"type":"text","text":"Shipped."}}),
    ));
    antigravity_succeeded(&mut app, index);
    let mut pending = app.commands();
    let request = pending
        .iter()
        .find(|(_, c)| matches!(c, Command::SessionFocus(..)))
        .unwrap()
        .0;
    for (turn, prompt, expected) in [
        (1, "Ship release", Some("Release shipped")),
        (2, "Ship hotfix", None),
    ] {
        let resume = pending
            .iter()
            .find(|(_, c)| matches!(c, Command::Resume(_)))
            .unwrap()
            .0;
        let data = vec![
            json!({"id":format!("acp-user-{}", 2*turn-1),"type":"user","text":prompt}),
            json!({"id":format!("acp-assistant-{}", 2*turn),"type":"assistant","text":"Shipped."}),
        ];
        let Reply::History(page) = page(data, false) else {
            unreachable!()
        };
        let reply = Reply::Resumed(summary(scope.clone(), "one"), Box::new(page));
        app.apply(Event::Completed(resume, Ok(reply)));
        if expected.is_some() {
            app.apply(generated(request, json!({"progress":"Release shipped"})));
        }
        assert_eq!(app.sessions[index].focus_progress(), expected);
        app.refresh(index);
        pending = app.commands();
        assert!(!pending
            .iter()
            .any(|(_, c)| matches!(c, Command::SessionFocus(..))));
    }
}

fn requests(app: &mut Workspace) -> Vec<(u64, SessionKey)> {
    let mut titles = Vec::new();
    loop {
        let commands = app.commands();
        if commands.is_empty() {
            return titles;
        }
        for (request, command) in commands {
            match command {
                Command::RegenerateTitle(key) => titles.push((request, key)),
                Command::Save(..) => app.apply(Event::Completed(request, Ok(Reply::Done))),
                _ => {}
            }
        }
    }
}

#[test]
fn explicit_refreshes_reload_history_without_requesting_titles_or_resetting_the_turn_cadence() {
    for all_sessions in [false, true] {
        let mut app = Workspace::default();
        app.projects.push(ProjectInfo {
            path: "/a".into(),
            name: "Project".into(),
        });
        let index = connected(&mut app, Provider::OpenCode, "/a", "one");
        succeeded(&mut app, index, 1);
        succeeded(&mut app, index, 2);
        assert!(requests(&mut app).is_empty());
        app.sessions[index].draft = "Unsent draft".into();
        let refresh = |app: &mut Workspace| {
            if all_sessions {
                app.refresh_open_sessions();
            } else {
                app.refresh_session(index);
            }
        };
        refresh(&mut app);
        let commands = app.commands();
        assert!(commands
            .iter()
            .any(|(_, command)| matches!(command, Command::Resume(key) if key.id == "one")));
        assert!(!commands
            .iter()
            .any(|(_, command)| matches!(command, Command::RegenerateTitle(_))));
        refresh(&mut app);
        assert!(requests(&mut app).is_empty());
        assert_eq!(app.sessions[index].title, "Original title");
        assert_eq!(app.sessions[index].draft, "Unsent draft");

        succeeded(&mut app, index, 3);
        let pending = requests(&mut app);
        assert_eq!(pending.len(), 1);
        app.apply(Event::Completed(pending[0].0, Ok(Reply::Done)));
        refresh(&mut app);
        assert!(requests(&mut app).is_empty());
        for turn in 4..=5 {
            succeeded(&mut app, index, turn);
            assert!(requests(&mut app).is_empty());
        }
        succeeded(&mut app, index, 6);
        assert_eq!(requests(&mut app).len(), 1);
    }
}

#[test]
fn titles_regenerate_every_three_successes_and_apply_live_renames() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::OpenCode, "/a", "one");
    for turn in 1..=6 {
        app.apply(event(
            "/a",
            "one",
            &format!("start-{turn}"),
            "session.execution.started",
            json!({}),
        ));
        succeeded(&mut app, index, turn);
        let pending = requests(&mut app);
        if turn % 3 != 0 {
            assert!(pending.is_empty());
            continue;
        }
        assert_eq!(pending.len(), 1);
        let (request, key) = &pending[0];
        assert_eq!(key, &app.sessions[index].key().unwrap());
        let title = format!("Updated title {turn}");
        app.apply(event(
            "/a",
            "one",
            &format!("rename-{turn}"),
            "session.renamed",
            json!({"title": title}),
        ));
        app.apply(Event::Completed(*request, Ok(Reply::Done)));
        assert_eq!(app.sessions[index].title, title);
        assert_eq!(app.snapshot().sessions[index].title, title);
        assert!(requests(&mut app).is_empty());
    }
}

#[test]
fn idle_session_refreshes_after_first_success_then_resumes_normal_cadence() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::OpenCode, "/a", "one");
    app.sessions[index].last_activity = Some(crate::application::presentation::now() - 43_200_000);
    assert!(app.send(index, "Switch to a new task".into()));
    assert!(requests(&mut app).is_empty());
    succeeded(&mut app, index, 1);
    let pending = requests(&mut app);
    assert_eq!(pending.len(), 1);
    app.apply(Event::Completed(pending[0].0, Ok(Reply::Done)));
    succeeded(&mut app, index, 2);
    succeeded(&mut app, index, 3);
    assert!(requests(&mut app).is_empty());
    succeeded(&mut app, index, 4);
    assert_eq!(requests(&mut app).len(), 1);
}

#[test]
fn titles_count_success_events_once_even_before_admission_or_after_idle() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::OpenCode, "/a", "one");
    assert!(app.send(index, "Start turn".into()));
    succeeded(&mut app, index, 1);
    succeeded(&mut app, index, 1);
    for (i, method) in [
        "session.execution.failed",
        "session.execution.interrupted",
        "session.step.ended",
        "session.tool.success",
        "session.shell.ended",
        "session.idle",
    ]
    .into_iter()
    .enumerate()
    {
        app.apply(event("/a", "one", &format!("other-{i}"), method, json!({})));
    }
    assert!(!app.sessions[index].conversation.working());
    succeeded(&mut app, index, 2);
    assert!(requests(&mut app).is_empty());
    succeeded(&mut app, index, 3);
    assert_eq!(requests(&mut app).len(), 1);
}

#[test]
fn titles_keep_independent_cadences_and_original_project_provider_session_ownership() {
    let mut app = Workspace::default();
    let first = connected(&mut app, Provider::OpenCode, "/a", "one");
    let same_project = connected(&mut app, Provider::OpenCode, "/a", "two");
    let same_id = connected(&mut app, Provider::OpenCode, "/b", "one");
    let other_provider = connected(&mut app, Provider::Codex, "/a", "one");
    for turn in 1..=3 {
        app.apply(codex(
            "/a",
            "one",
            "turn/completed",
            json!({ "turn": { "status": "completed" } }),
        ));
        succeeded(&mut app, first, turn);
        if turn == 1 {
            succeeded(&mut app, same_project, turn);
            succeeded(&mut app, same_id, turn);
        }
    }
    assert_eq!(app.selected, Some(other_provider));
    let pending = requests(&mut app);
    assert_eq!(pending.len(), 2);
    let open_code_req = pending
        .iter()
        .find(|(_, k)| k == &app.sessions[first].key().unwrap())
        .expect("opencode title request");
    let codex_req = pending
        .iter()
        .find(|(_, k)| k == &app.sessions[other_provider].key().unwrap())
        .expect("codex title request");
    app.apply(event(
        "/a",
        "one",
        "renamed",
        "session.renamed",
        json!({"title":"New direction"}),
    ));
    app.apply(Event::Completed(open_code_req.0, Ok(Reply::Done)));
    app.apply(Event::Completed(codex_req.0, Ok(Reply::Done)));
    assert_eq!(app.sessions[first].title, "New direction");
    for index in [same_project, same_id, other_provider] {
        assert_eq!(app.sessions[index].title, "Original title");
    }
    for turn in 2..=3 {
        succeeded(&mut app, same_id, turn);
    }
    let pending = requests(&mut app);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].1, app.sessions[same_id].key().unwrap());
}

#[test]
fn titles_coalesce_turns_while_one_request_is_in_flight() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::OpenCode, "/a", "one");
    for turn in 1..=3 {
        succeeded(&mut app, index, turn);
    }
    let first = requests(&mut app)[0].0;
    for turn in 4..=12 {
        succeeded(&mut app, index, turn);
        assert!(requests(&mut app).is_empty());
    }
    app.apply(Event::Completed(first, Ok(Reply::Done)));
    let pending = requests(&mut app);
    assert_eq!(pending.len(), 1);
    let second = pending[0].0;
    app.apply(Event::Completed(first, Ok(Reply::Done)));
    assert!(requests(&mut app).is_empty());
    app.apply(Event::Completed(second, Ok(Reply::Done)));
    assert!(requests(&mut app).is_empty());
    for turn in 13..=14 {
        succeeded(&mut app, index, turn);
    }
    assert!(requests(&mut app).is_empty());
    succeeded(&mut app, index, 15);
    assert_eq!(requests(&mut app).len(), 1);
}

#[test]
fn title_failures_preserve_chat_and_wait_another_interval_before_retrying() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::OpenCode, "/a", "one");
    for turn in 1..=3 {
        succeeded(&mut app, index, turn);
    }
    let request = requests(&mut app)[0].0;
    assert!(app.send(index, "Continue while naming is in flight".into()));
    assert!(app.send(index, "Queued work".into()));
    app.sessions[index].draft = "Unsent draft".into();
    let before = app.snapshot();
    app.apply(Event::Completed(
        request,
        Err("title model unavailable".into()),
    ));
    assert_eq!(app.snapshot(), before);
    assert!(app.sessions[index].error.is_none());
    assert!(!app.sessions[index].queue_paused());
    assert!(app.sessions[index].working());
    assert!(requests(&mut app).is_empty());
    for turn in 4..=5 {
        succeeded(&mut app, index, turn);
    }
    assert!(requests(&mut app).is_empty());
    succeeded(&mut app, index, 6);
    assert_eq!(requests(&mut app).len(), 1);
}

#[test]
fn title_followups_do_not_target_archived_forgotten_disconnected_or_replaced_sessions() {
    for state in [
        "archived",
        "archiving",
        "forgotten",
        "deleting",
        "disconnected",
        "replaced",
    ] {
        let mut app = Workspace::default();
        let index = connected(&mut app, Provider::OpenCode, "/a", "one");
        for turn in 1..=3 {
            succeeded(&mut app, index, turn);
        }
        let request = requests(&mut app)[0].0;
        for turn in 4..=6 {
            succeeded(&mut app, index, turn);
        }
        assert!(requests(&mut app).is_empty());
        let session = &mut app.sessions[index];
        match state {
            "archived" => session.archive_fixture(ArchiveFixture::Stable(true)),
            "archiving" => session.archive_fixture(ArchiveFixture::Archiving),
            "forgotten" => session.archive_fixture(ArchiveFixture::Forgotten),
            "deleting" => session.archive_fixture(ArchiveFixture::Deleting),
            "disconnected" => session.disconnected = true,
            "replaced" => session.remote_id = Some("replacement".into()),
            _ => unreachable!(),
        }
        app.apply(Event::Completed(request, Ok(Reply::Done)));
        assert!(requests(&mut app).is_empty(), "{state}");
    }
}

#[test]
fn live_title_renames_survive_stale_resume_snapshots() {
    for provider in Provider::ALL {
        let mut app = Workspace::default();
        let index = connected(&mut app, provider, "/a", "one");
        app.refresh(index);
        let resume = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Resume(_)))
            .unwrap()
            .0;
        let renamed = match provider {
            Provider::OpenCode => event(
                "/a",
                "one",
                "rename",
                "session.renamed",
                json!({"title":"Fresh title"}),
            ),
            Provider::Codex => codex(
                "/a",
                "one",
                "thread/name/updated",
                json!({"threadName":"Fresh title"}),
            ),
            Provider::Antigravity => Event::Antigravity(caelum_protocol::AntigravityEvent {
                project_path: "/a".into(),
                session_id: Some("one".into()),
                method: "session_info_update".into(),
                params: json!({"title":"Fresh title"}),
            }),
        };
        app.apply(renamed);
        app.apply(Event::Completed(
            resume,
            Ok(Reply::Session(summary(scope(provider, "/a"), "one"))),
        ));
        assert_eq!(app.sessions[index].title, "Fresh title");
        let history = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::History(..)))
            .unwrap()
            .0;
        app.apply(Event::Completed(history, Ok(page(vec![], false))));
        app.refresh(index);
        let resume = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Resume(_)))
            .unwrap()
            .0;
        let mut latest = summary(scope(provider, "/a"), "one");
        latest.title = "Later title".into();
        app.apply(Event::Completed(resume, Ok(Reply::Session(latest))));
        assert_eq!(app.sessions[index].title, "Later title");
    }
}

#[test]
fn title_cadence_survives_restart_and_old_snapshots_default_to_zero() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::OpenCode, "/a", "one");
    succeeded(&mut app, index, 1);
    succeeded(&mut app, index, 2);
    let mut saved = serde_json::to_value(app.snapshot()).unwrap();

    saved["sessions"][index]["title_refreshed_at"] = json!(1_000);
    let snapshot: Snapshot = serde_json::from_value(saved.clone()).unwrap();
    let mut restored = Workspace::default();
    restored.enable_store("/unused-in-reducer-test".into());
    let load = restored.commands().pop().unwrap().0;
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(snapshot)))),
    ));
    restored.refresh_session(index);
    assert!(requests(&mut restored).is_empty());
    succeeded(&mut restored, index, 3);
    let save = restored
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Save(..)))
        .unwrap()
        .0;
    restored.apply(Event::Completed(save, Ok(Reply::Done)));
    assert_eq!(requests(&mut restored).len(), 1);

    saved["sessions"][index]
        .as_object_mut()
        .unwrap()
        .remove("title_refresh_turns");
    let legacy: Snapshot = serde_json::from_value(saved).unwrap();
    assert_eq!(legacy.sessions[index].title_refresh_turns, 0);
}

#[test]
fn manual_titles_are_owned_provider_writes_persisted_across_late_reads_events_and_restart() {
    for provider in Provider::ALL {
        let mut app = Workspace::default();
        let index = connected(&mut app, provider, "/a", "one");
        let owner = app.sessions[index].key().unwrap();
        app.refresh(index);
        let resume = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Resume(_)))
            .unwrap()
            .0;
        assert!(app.rename_session(index, &owner, " New title "));
        let save = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c,Command::Rename(k,t) if *k==owner && t=="New title"))
            .unwrap()
            .0;
        assert!(!app.rename_session(index, &owner, "Second write"));
        let other = connected(&mut app, provider, "/b", "one");
        app.apply(Event::Completed(save, Err("offline".into())));
        assert_eq!(app.sessions[index].title, "Original title");
        assert!(app.sessions[other].error.is_none());
        assert!(app.rename_session(index, &owner, "New title"));
        let save = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Rename(..)))
            .unwrap()
            .0;
        app.apply(Event::Completed(save, Ok(Reply::Done)));
        app.apply(Event::Completed(
            resume,
            Ok(Reply::Session(summary(owner.scope.clone(), "one"))),
        ));
        let mut restored = Workspace::default();
        restored.enable_store("/unused-in-reducer-test".into());
        let load = restored.commands().pop().unwrap().0;
        restored.apply(Event::Completed(
            load,
            Ok(Reply::Snapshot(Some(Box::new(app.snapshot())))),
        ));
        restored.apply(event(
            "/a",
            "one",
            "old-rename",
            "session.renamed",
            json!({"title":"Automatic"}),
        ));
        for n in 1..=6 {
            succeeded(&mut restored, index, n);
        }
        assert!(requests(&mut restored).is_empty());
        assert_eq!(restored.sessions[index].title, "New title");
        assert_eq!(restored.sessions[other].title, "Original title");
    }
}

fn antigravity_event(
    project: &str,
    session: &str,
    method: &str,
    params: serde_json::Value,
) -> Event {
    Event::Antigravity(caelum_protocol::AntigravityEvent {
        project_path: project.into(),
        session_id: Some(session.into()),
        method: method.into(),
        params,
    })
}

fn antigravity_succeeded(app: &mut Workspace, index: usize) {
    let key = app.sessions[index].key().unwrap();
    app.apply(antigravity_event(
        &key.scope.project,
        &key.id,
        "antigravity/turnCompleted",
        json!({ "stopReason": "end_turn" }),
    ));
}

#[test]
fn antigravity_titles_regenerate_every_three_successful_turns_and_apply_live_renames() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::Antigravity, "/a", "acp-1");

    for turn in 1..=6 {
        app.apply(antigravity_event(
            "/a",
            "acp-1",
            "antigravity/turnStarted",
            json!({}),
        ));
        antigravity_succeeded(&mut app, index);
        let pending = requests(&mut app);
        if turn % 3 != 0 {
            assert!(pending.is_empty());
            continue;
        }
        assert_eq!(pending.len(), 1);
        let (request, key) = &pending[0];
        assert_eq!(key, &app.sessions[index].key().unwrap());
        let title = format!("Antigravity title {turn}");
        app.apply(antigravity_event(
            "/a",
            "acp-1",
            "session_info_update",
            json!({ "title": title }),
        ));
        app.apply(Event::Completed(*request, Ok(Reply::Done)));
        assert_eq!(app.sessions[index].title, title);
        assert_eq!(app.snapshot().sessions[index].title, title);
        assert!(requests(&mut app).is_empty());
    }
}

#[test]
fn antigravity_failed_cancelled_and_disconnected_turns_do_not_count_toward_title_cadence() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::Antigravity, "/a", "acp-1");

    antigravity_succeeded(&mut app, index);
    app.apply(antigravity_event(
        "/a",
        "acp-1",
        "antigravity/turnCompleted",
        json!({ "stopReason": "error", "error": "boom" }),
    ));
    app.apply(antigravity_event(
        "/a",
        "acp-1",
        "antigravity/turnCompleted",
        json!({ "stopReason": "cancelled" }),
    ));
    app.apply(antigravity_event(
        "/a",
        "acp-1",
        "antigravity/turnCompleted",
        json!({ "stopReason": "disconnected", "error": "closed" }),
    ));
    assert!(requests(&mut app).is_empty());

    antigravity_succeeded(&mut app, index);
    assert!(requests(&mut app).is_empty());

    antigravity_succeeded(&mut app, index);
    let pending = requests(&mut app);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].1, app.sessions[index].key().unwrap());
}

#[test]
fn antigravity_manual_rename_disables_automatic_title_regeneration() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::Antigravity, "/a", "acp-1");
    let owner = app.sessions[index].key().unwrap();

    assert!(app.rename_session(index, &owner, "Pinned Antigravity Title"));
    let save = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Rename(..)))
        .unwrap()
        .0;
    app.apply(Event::Completed(save, Ok(Reply::Done)));

    app.apply(antigravity_event(
        "/a",
        "acp-1",
        "session_info_update",
        json!({ "title": "Automatic overwrite" }),
    ));
    for _ in 0..6 {
        antigravity_succeeded(&mut app, index);
    }
    assert!(requests(&mut app).is_empty());
    assert_eq!(app.sessions[index].title, "Pinned Antigravity Title");
}

fn codex_succeeded(app: &mut Workspace, index: usize) {
    let key = app.sessions[index].key().unwrap();
    app.apply(codex(
        &key.scope.project,
        &key.id,
        "turn/completed",
        json!({ "turn": { "status": "completed" } }),
    ));
}

#[test]
fn codex_vm_titles_regenerate_after_first_turn_and_then_every_three_turns() {
    let vm_project = crate::remote::native::project_key("checkout-1");
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::Codex, &vm_project, "thread-vm-1");

    // Turn 1: Codex has no initial auto-title, so RegenerateTitle fires right after turn 1.
    codex_succeeded(&mut app, index);
    let pending = requests(&mut app);
    assert_eq!(pending.len(), 1);
    let (request, key) = &pending[0];
    assert_eq!(key, &app.sessions[index].key().unwrap());

    app.apply(codex(
        &vm_project,
        "thread-vm-1",
        "thread/name/updated",
        json!({ "threadName": "Fix VM Codex Titles" }),
    ));
    app.apply(Event::Completed(*request, Ok(Reply::Done)));
    assert_eq!(app.sessions[index].title, "Fix VM Codex Titles");

    // Turns 2 & 3: wait for the regular 3-turn cadence.
    codex_succeeded(&mut app, index);
    assert!(requests(&mut app).is_empty());
    codex_succeeded(&mut app, index);
    assert!(requests(&mut app).is_empty());

    // Turn 4 (3 turns after turn 1): regenerates again.
    codex_succeeded(&mut app, index);
    let pending = requests(&mut app);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].1, app.sessions[index].key().unwrap());
}

#[test]
fn codex_failed_or_interrupted_turns_do_not_trigger_title_regeneration() {
    let mut app = Workspace::default();
    let index = connected(&mut app, Provider::Codex, "/a", "thread-1");

    app.apply(codex(
        "/a",
        "thread-1",
        "turn/completed",
        json!({ "turn": { "status": "failed", "error": { "message": "boom" } } }),
    ));
    app.apply(codex(
        "/a",
        "thread-1",
        "turn/completed",
        json!({ "turn": { "status": "interrupted" } }),
    ));
    assert!(requests(&mut app).is_empty());

    codex_succeeded(&mut app, index);
    assert_eq!(requests(&mut app).len(), 1);
}

#[test]
fn codex_regenerate_title_is_admitted_on_vm_checkouts() {
    let target = crate::remote::native::NativeTarget {
        machine: crate::remote::MachineId {
            host: crate::remote::Host::Boat,
            account: "acct".into(),
            id: "dev".into(),
        },
        repository: "org/repo".into(),
        checkout_root: "/home/user/caelum".into(),
    };
    let binding = crate::remote::native::Binding::new("checkout-1", &target).unwrap();
    let key = SessionKey {
        scope: Scope {
            project: crate::remote::native::project_key("checkout-1"),
            provider: Provider::Codex,
        },
        id: "thread-vm-1".into(),
    };
    let command = Command::RegenerateTitle(key.clone());
    let bound = binding
        .outgoing(command)
        .expect("VM must admit Codex RegenerateTitle");
    assert!(matches!(
        bound,
        Command::RegenerateTitle(key)
            if key.scope.project == "/home/user/caelum"
                && key.scope.provider == Provider::Codex
                && key.id == "thread-vm-1"
    ));
    let focus = Command::SessionFocus(key, "vm-mini".into(), "Label this".into());
    assert!(
        matches!(binding.outgoing(focus), Ok(Command::SessionFocus(key, model, _))
        if key.scope.project == "/home/user/caelum" && model == "vm-mini")
    );
}

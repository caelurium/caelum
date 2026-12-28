use super::*;

fn previous(app: &mut Workspace) -> (usize, Summary) {
    let old = summary(scope(Provider::OpenCode, "/project"), "original");
    let i = app.new_session(old.key.scope.clone());
    let s = &mut app.sessions[i];
    s.remote_id = Some(old.key.id.clone());
    s.title = "Investigate the timeout".into();
    s.draft = "What changed?".into();
    s.reading = 114.;
    s.conversation
        .history(Provider::OpenCode, &messages(), false);
    (i, old)
}

fn messages() -> Vec<serde_json::Value> {
    vec![
        json!({"id":"question","type":"user","text":"Which test fails?"}),
        json!({"id":"answer","type":"assistant","content":[{"type":"text","text":"The timeout test."}]}),
    ]
}

fn request(app: &mut Workspace, predicate: impl Fn(&Command) -> bool) -> u64 {
    app.commands()
        .into_iter()
        .find(|(_, c)| predicate(c))
        .unwrap()
        .0
}

#[test]
fn machine_switch_keeps_one_session_and_sends_context_to_the_destination_only() {
    let mut app = Workspace::default();
    let (i, old) = previous(&mut app);
    let session_id = app.sessions[i].local_id;
    let host = app
        .save_ssh_machine(None, "Workbench", "dev@workbench", None)
        .unwrap();
    let checkout = app
        .register_ssh_target(&host, "/srv/project", Provider::OpenCode, "/project")
        .unwrap();
    let project = crate::remote::native::project_key(&format!("{checkout}/opencode"));
    app.sessions[i].conversation.set_working(true);
    assert!(app.retarget_session(i, &project).is_err());
    assert_eq!(app.sessions[i].key(), Some(old.key.clone()));
    app.sessions[i].conversation.settle();
    let listing = discover_session_list(&mut app, &old.key.scope, false);
    assert_eq!(app.retarget_session(i, &project), Ok(true));
    app.apply(Event::Completed(listing, Ok(Reply::Sessions(vec![old]))));
    assert_eq!(app.selected, Some(i));
    assert_eq!(app.sessions.len(), 1);
    let s = &app.sessions[i];
    assert_eq!(s.local_id, session_id);
    assert_eq!(s.draft, "What changed?");
    assert_eq!(s.conversation.entries[1].text, "The timeout test.");
    assert!(s.key().is_none());
    assert!(app
        .commands()
        .iter()
        .all(|(_, c)| !matches!(c, Command::Start(..) | Command::Send(..))));
    assert!(app.send(i, "What changed?".into()));
    let remote = scope(Provider::OpenCode, &project);
    let start = request(
        &mut app,
        |c| matches!(c, Command::Start(owner, _) if owner == &remote),
    );
    let new = summary(remote, "remote-thread");
    app.apply(Event::Completed(start, Ok(Reply::Session(new.clone()))));
    request(&mut app, |c| {
        matches!(c, Command::Send(key, text, ..)
        if key == &new.key && text.contains("The timeout test.") && text.ends_with("What changed?"))
    });
}

#[test]
fn next_turn_changes_backend_in_place_and_delivers_context_until_admitted() {
    let mut app = Workspace::default();
    let (i, old) = previous(&mut app);
    let scope = scope(Provider::Codex, "/project");
    let listing = discover_session_list(&mut app, &old.key.scope, false);
    app.sessions[i].conversation.set_working(true);
    assert!(!app.switch_provider(i, Provider::Codex));
    app.sessions[i].conversation.settle();
    assert!(app.switch_provider(i, Provider::Codex));
    app.apply(Event::Completed(listing, Ok(Reply::Sessions(vec![old]))));
    assert_eq!(app.sessions.len(), 1);
    assert_eq!(app.selected, Some(i));
    let s = &app.sessions[i];
    assert!(s.key().is_none());
    assert_eq!(s.draft, "What changed?");
    assert_eq!(s.reading, 114.);
    assert_eq!(s.conversation.entries.len(), 2);
    assert_eq!(
        s.previous_scope(&s.conversation.entries[1])
            .unwrap()
            .provider,
        Provider::OpenCode
    );
    assert!(app.send(i, "What changed?".into()));
    let start = request(
        &mut app,
        |c| matches!(c, Command::Start(owner, _) if owner == &scope),
    );
    app.apply(Event::Completed(
        start,
        Ok(Reply::Session(summary(scope.clone(), "new"))),
    ));
    let first = |c: &Command| matches!(c, Command::Send(owner, text, ..) if owner.scope == scope && text.contains("The timeout test.") && text.ends_with("What changed?"));
    let send = request(&mut app, first);
    app.apply(Event::Completed(
        send,
        Err("Disconnected before admission".into()),
    ));
    assert!(app.send(i, "What changed?".into()));
    let commands = app.commands();
    let (send, Command::Send(_, envelope, ..)) = commands.iter().find(|(_, c)| first(c)).unwrap()
    else {
        unreachable!()
    };
    app.apply(Event::Completed(*send, Ok(Reply::Done)));
    app.apply(codex("/project", "new", "item/completed", json!({"item":{"id":"question","type":"userMessage","content":[{"type":"text","text":envelope}]}})));
    let s = &mut app.sessions[i];
    assert_eq!(s.title, "Investigate the timeout");
    assert_eq!(s.conversation.entries.len(), 3);
    assert_eq!(s.conversation.entries[2].text, "What changed?");
    s.conversation.settle();
    assert!(app.send(i, "Next".into()));
    request(
        &mut app,
        |c| matches!(c, Command::Send(_, text, ..) if text == "Next"),
    );
}

#[test]
fn restart_restores_old_transcript_from_its_original_provider_without_another_row() {
    let mut original = Workspace::default();
    let (i, old) = previous(&mut original);
    assert!(original.switch_provider(i, Provider::Antigravity));
    let snapshot =
        serde_json::from_slice(&serde_json::to_vec(&original.snapshot()).unwrap()).unwrap();
    let mut restored = Workspace::default();
    restored.enable_store("unused-restore-test.json".into());
    let load = request(&mut restored, |c| matches!(c, Command::Load(_)));
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(snapshot)))),
    ));
    let mut effects = restored.commands();
    if let Some((save, _)) = effects.iter().find(|(_, c)| matches!(c, Command::Save(..))) {
        restored.apply(Event::Completed(*save, Ok(Reply::Done)));
        effects.extend(restored.commands());
    }
    let read = effects
        .into_iter()
        .find(|(_, c)| matches!(c, Command::History(key, None) if key == &old.key))
        .unwrap()
        .0;
    let Reply::History(mut latest) = page(messages(), false) else {
        unreachable!()
    };
    latest.next_cursor = Some("older".into());
    restored.apply(Event::Completed(read, Ok(Reply::History(latest))));
    let session = &restored.sessions[i];
    assert_eq!(restored.selected, Some(i));
    assert_eq!(restored.sessions.len(), 1);
    assert_eq!(session.scope.provider, Provider::Antigravity);
    assert_eq!(session.conversation.entries[1].text, "The timeout test.");
    assert_eq!(
        session.previous_scope(&session.conversation.entries[1]),
        Some(&old.key.scope)
    );
    assert_eq!(session.draft, "What changed?");
    restored.older(i);
    let older = request(
        &mut restored,
        |c| matches!(c, Command::History(key, Some(cursor)) if key == &old.key && cursor == "older"),
    );
    restored.apply(Event::Completed(
        older,
        Ok(page(
            vec![
                json!({"id":"first","type":"user","text":"Set up the test."}),
                messages()[0].clone(),
            ],
            false,
        )),
    ));
    assert_eq!(restored.sessions[i].conversation.entries.len(), 3);
    assert_eq!(
        restored.sessions[i].conversation.entries[0].text,
        "Set up the test."
    );
    assert_eq!(restored.sessions[i].next_cursor(), None);
}

#[test]
fn offsets_skip_older_threads_until_the_current_history_gap_is_filled() {
    let mut app = Workspace::default();
    let (i, _) = previous(&mut app);
    assert!(app.switch_provider(i, Provider::Codex));
    let current = summary(app.sessions[i].scope.clone(), "new");
    app.sessions[i].remote_id = Some(current.key.id.clone());
    app.sessions[i].invalidate_history();
    app.refresh(i);
    let resume = request(&mut app, |c| matches!(c, Command::Resume(_)));
    let turn = |id: &str| json!({"items":[{"id":id,"type":"agentMessage","text":id}]});
    let Reply::History(mut latest) = page(vec![turn("latest")], false) else {
        unreachable!()
    };
    latest.next_cursor = Some("older".into());
    app.apply(Event::Completed(
        resume,
        Ok(Reply::Resumed(current, Box::new(latest))),
    ));
    let tail = app.sessions[i].contiguous_history();
    assert_eq!(tail.len(), 1);
    assert_eq!(tail[0].text, "latest");
    app.older(i);
    let read = request(&mut app, |c| matches!(c, Command::History(_, Some(_))));
    app.apply(Event::Completed(
        read,
        Ok(page(vec![turn("middle")], false)),
    ));
    let tail = app.sessions[i].contiguous_history();
    assert_eq!(
        tail.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(),
        ["Which test fails?", "The timeout test.", "middle", "latest"]
    );
}

#[test]
fn switching_back_keeps_both_providers_turns_and_their_row_identity() {
    let mut app = Workspace::default();
    let (i, _) = previous(&mut app);
    let original_row = app.sessions[i].conversation.entries[0].id.clone();
    assert!(app.switch_provider(i, Provider::Antigravity));
    let session = &mut app.sessions[i];
    session.remote_id = Some("second".into());
    session.conversation.history(
        Provider::Antigravity,
        &[json!({"id":original_row, "type":"assistant", "text":"The retry fixed it."})],
        false,
    );
    let second_row = session
        .transcript_id(&session.conversation.entries[2])
        .into_owned();
    assert_ne!(second_row, original_row);
    assert!(app.switch_provider(i, Provider::OpenCode));
    let s = &app.sessions[i];
    assert_eq!(s.transcript_id(&s.conversation.entries[0]), original_row);
    assert_eq!(s.transcript_id(&s.conversation.entries[2]), second_row);
    assert_eq!(app.sessions.len(), 1);
    assert!(app.send(i, "Summarize".into()));
    let start = request(&mut app, |c| matches!(c, Command::Start(..)));
    app.apply(Event::Completed(
        start,
        Ok(Reply::Session(summary(
            scope(Provider::OpenCode, "/project"),
            "third",
        ))),
    ));
    request(
        &mut app,
        |c| matches!(c, Command::Send(key, text, ..) if key.id == "third" && text.contains("The timeout test.") && text.contains("The retry fixed it.") && text.ends_with("Summarize")),
    );
}

#[test]
fn uninstalled_providers_cannot_be_switched_to() {
    let mut app = Workspace::default();
    let (i, _) = previous(&mut app);

    app.task(Task::InstalledProviders);
    let probe = request(&mut app, |c| {
        matches!(c, Command::Task(Task::InstalledProviders))
    });
    app.apply(Event::Completed(
        probe,
        Ok(Reply::Task(TaskReply::InstalledProviders(vec![
            Provider::OpenCode,
            Provider::Antigravity,
        ]))),
    ));

    assert_eq!(
        app.available_providers(Some("/project")),
        vec![Provider::OpenCode, Provider::Antigravity]
    );
    assert!(app.can_switch_provider(i));
    assert!(!app.switch_provider(i, Provider::Codex));
    assert_eq!(app.sessions[i].scope.provider, Provider::OpenCode);
    assert!(app.switch_provider(i, Provider::Antigravity));
    assert_eq!(app.sessions[i].scope.provider, Provider::Antigravity);
    assert_eq!(app.home_provider(), Provider::OpenCode);
    assert_eq!(app.default_provider_for(None), Provider::OpenCode);

    // Only the current provider installed: switching is disabled.
    app.set_installed_providers(vec![Provider::Antigravity]);
    assert!(!app.can_switch_provider(i));
    assert!(!app.switch_provider(i, Provider::OpenCode));

    // Current session's provider is not installed, but another is: allow switching away.
    app.set_installed_providers(vec![Provider::OpenCode]);
    assert!(app.can_switch_provider(i));
    assert!(app.switch_provider(i, Provider::OpenCode));
    assert!(!app.can_switch_provider(i));
    assert!(!app.switch_provider(i, Provider::Antigravity));
}

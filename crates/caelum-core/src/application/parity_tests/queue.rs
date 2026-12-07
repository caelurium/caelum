use super::*;

#[test]
fn skill_ids_are_resolved_from_the_draft_and_retained_for_inbox_retry() {
    let mut app = workspace();
    let scope = app.sessions[0].scope.clone();
    let catalog = ["review", "review notes", "internal"].map(|id| crate::opencode::Skill {
        id: id.into(),
        name: id.into(),
        description: String::new(),
    });
    app.skills.insert(scope.clone(), Ok(catalog.into()));
    app.sessions[0].attachments.push(Attachment::new(
        "notes".into(),
        "$internal".into(),
        None,
        false,
    ));
    app.sessions[0].conversation.set_working(true);
    let draft = "$review café $review $HOME $20 $Internal $review notes";
    assert!(app.send(0, draft.into()));
    let (request, Command::Enqueue(_, id, text, skills)) = app.commands().pop().unwrap() else {
        panic!("expected a queued prompt");
    };
    assert_eq!(split_context(&text).0, draft);
    assert_eq!(skills, ["review", "review notes"]);
    app.skills.clear();
    app.apply(Event::Completed(request, Err("offline".into())));
    app.retry_queued(0, &id);
    assert!(
        matches!(app.commands().pop().unwrap().1, Command::Enqueue(_, retry_id, _, retry_skills) if retry_id == id && retry_skills == skills)
    );
}

#[test]
fn delayed_enqueue_error_cannot_replace_an_in_flight_removal() {
    let mut app = workspace();
    app.sessions[0].conversation.set_working(true);
    assert!(app.send(0, "Queued prompt".into()));
    let (enqueue, Command::Enqueue(_, id, ..)) = app.commands().pop().unwrap() else {
        panic!("expected enqueue");
    };
    app.apply(opencode(
        "session.inbox.enqueued",
        json!({
            "sessionID":"session-0",
            "inboxID":id,
            "item":{"type":"user","payload":{"text":"Queued prompt"}}
        }),
    ));
    app.remove_queued(0, &id);
    let (remove, Command::RemoveQueued(..)) = app.commands().pop().unwrap() else {
        panic!("expected removal");
    };

    app.apply(Event::Completed(
        enqueue,
        Err("Enqueue response lost".into()),
    ));
    let item = &app.sessions[0].inbox.items[0];
    assert!(item.pending());
    assert!(item.removing());
    assert!(item.error().is_none());
    app.apply(Event::Completed(remove, Ok(Reply::Done)));
    assert!(app.sessions[0].inbox.items.is_empty());
}

#[test]
fn provider_inbox_retries_keep_identity_and_late_snapshots_cannot_resurrect_delivery() {
    let mut app = workspace();
    app.sessions[0].conversation.set_working(true);
    app.refresh_inbox(0);
    let (snapshot, _) = app.commands().pop().unwrap();
    assert!(app.send(0, "Queued café".into()));
    let (admission, command) = app.commands().pop().unwrap();
    let Command::Enqueue(_, id, text, ..) = command else {
        panic!("provider queue")
    };
    assert_eq!(text, "Queued café");
    assert!(app.sessions[0].conversation.entries.is_empty());
    app.apply(Event::Completed(snapshot, Ok(Reply::Inbox(vec![]))));
    assert_eq!(app.sessions[0].inbox.items.len(), 1);
    app.apply(Event::Completed(admission, Err("lost response".into())));
    app.retry_queued(0, &id);
    let (retry, command) = app.commands().pop().unwrap();
    assert!(matches!(command,Command::Enqueue(_,ref same,..) if same == &id));
    app.apply(opencode(
        "session.inbox.delivered",
        json!({"sessionID":"session-0","inboxID":id}),
    ));
    app.apply(Event::Completed(retry, Ok(Reply::Done)));
    app.apply(opencode("session.inbox.enqueued",json!({"sessionID":"session-0","inboxID":id,"item":{"type":"user","payload":{"text":"Queued café"}}})));
    assert!(app.sessions[0].inbox.items.is_empty());
    assert_eq!(app.sessions[0].conversation.entries.len(), 1);
    app.sessions[0].conversation.history(
        Provider::OpenCode,
        &[json!({"id":id,"type":"user","text":"Queued café"})],
        false,
    );
    assert_eq!(app.sessions[0].conversation.entries.len(), 1);

    app.refresh_inbox(0);
    let (snapshot, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(
        snapshot,
        Ok(Reply::Inbox(vec![
            json!({"id":"msg_external","type":"user","payload":{"text":"Restored queue"}}),
        ])),
    ));
    app.remove_queued(0, "msg_external");
    let (remove, command) = app.commands().pop().unwrap();
    assert!(matches!(command,Command::RemoveQueued(_,ref id) if id == "msg_external"));
    app.select(1);
    app.apply(Event::Completed(
        remove,
        Err("Cancellation response lost".into()),
    ));
    app.apply(opencode("session.inbox.enqueued",json!({"sessionID":"session-0","inboxID":"msg_external","item":{"type":"user","payload":{"text":"Restored queue"}}})));
    app.retry_queued(0, "msg_external");
    let (remove, command) = app.commands().pop().unwrap();
    assert!(matches!(command, Command::RemoveQueued(_, ref id) if id == "msg_external"));
    app.apply(Event::Completed(remove, Ok(Reply::Done)));
    assert!(app.sessions[0].inbox.items.is_empty());
    assert_eq!(app.selected, Some(1));
}

#[test]
fn local_prompts_wait_for_provider_inbox_reconciliation() {
    let mut app = workspace();
    app.refresh_inbox(0);
    let (snapshot, _) = app.commands().pop().unwrap();
    assert!(app.send(0, "After the remote queue".into()));
    app.resume_queue(0);
    assert!(app.commands().is_empty());
    let image = Attachment::image("café.png".into(), b"\x89PNG\r\n\x1a\n").unwrap();
    app.apply(Event::Completed(snapshot, Ok(Reply::Inbox(vec![json!({"id":"msg_external","type":"user","payload":{"text":"First","files":[{"uri":image.content,"name":image.path}]}})]))));
    let (text, attachments) = split_context(&app.sessions[0].inbox.items[0].text);
    assert_eq!(text, "First");
    assert_eq!(attachments[0].content, image.content);
    assert_eq!(attachments[0].path, "café.png");
    assert!(app.commands().is_empty());
    app.remove_queued(0, "msg_external");
    let (remove, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(remove, Ok(Reply::Done)));
    assert!(
        matches!(app.commands().pop().unwrap().1, Command::Send(_, ref text, ..) if text == "After the remote queue")
    );
}

#[test]
fn failed_local_queue_retries_its_original_options_before_later_prompts() {
    let mut app = workspace();
    app.sessions[1].conversation.set_working(true);
    app.sessions[1].options.model = Some("queued-model".into());
    app.send(1, "First".into());
    app.send(1, "Second".into());
    app.sessions[1].options.model = Some("newer-model".into());
    app.options_changed(1);
    app.sessions[1].conversation.set_working(false);
    app.resume_queue(1);
    let (request, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(request, Err("offline".into())));
    assert_eq!(app.sessions[1].queue.len(), 2);
    assert!(app.sessions[1].queue_paused);
    app.resume_queue(1);
    let (_, command) = app.commands().pop().unwrap();
    assert!(
        matches!(command,Command::Send(_,ref text,ref options, ..) if text == "First" && options.model.as_deref() == Some("queued-model"))
    );
    assert_eq!(
        app.sessions[1].options.model.as_deref(),
        Some("newer-model")
    );
}

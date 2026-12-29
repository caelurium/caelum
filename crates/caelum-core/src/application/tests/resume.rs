use super::*;

#[test]
fn external_attachment_scopes_events_reuses_the_slot_and_never_submits() {
    let mut app = Workspace::default();
    let local = scope(Provider::OpenCode, "/a");
    let key = local
        .external_session("opencode://session/ses_one")
        .unwrap();
    assert!(local.external_session("ses_one/../other").is_none());
    assert!(local
        .external_session("https://untrusted/session/ses_one")
        .is_none());
    assert!(scope(Provider::Codex, "/a")
        .external_session("ses_one")
        .is_none());
    assert!(scope(Provider::Antigravity, "/a")
        .external_session("ses_one")
        .is_none());
    let remote = scope(Provider::OpenCode, "ssh://checkout/ssh-other/opencode");
    let other = app.new_session(remote);
    app.sessions[other].remote_id = Some(key.id.clone());
    let i = app.new_session(local.clone());
    app.sessions[i].remote_id = Some(key.id.clone());
    app.sessions[i].invalidate_history();
    app.sessions[i].draft = "local draft".into();
    app.sessions[i].reading = 42.;
    app.commands();
    assert_eq!(app.attach_external(key.clone()), Some(i));
    assert_eq!(app.attach_external(key.clone()), Some(i));
    let commands = app.commands();
    let [(request, Command::Attach(owner))] = commands.as_slice() else {
        panic!("{commands:?}")
    };
    assert_eq!(owner, &key);
    let delta = || {
        event(
            "session.text.delta",
            json!({"assistantMessageID":"answer","delta":"work continues","_event_id":"evt_live"}),
        )
    };
    app.apply(delta());
    app.apply(event(
        "session.tool.success",
        json!({"id":"tool","name":"bash","output":"done"}),
    ));
    assert!(app.sessions[i].conversation.entries.is_empty());
    let mut page = history(true);
    page.data
        .push(json!({"id":"answer","type":"assistant","content":[
        {"type":"text","text":"The work"},
        {"id":"tool","type":"tool","name":"bash","state":{"status":"running"}}]}));
    let attached = |interactive| Reply::Attached {
        summary: summary(local.clone(), "ses_one"),
        history: page.clone(),
        interactive,
    };
    app.apply(Event::Completed(*request, Ok(attached(true))));
    app.apply(delta());
    let entries = &app.sessions[i].conversation.entries;
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[1].text, "The work continues");
    assert_eq!(entries[2].output, "done");
    assert!(app.sessions[other].conversation.entries.is_empty());
    assert!(app.sessions[i].interactive());
    assert!(app.sessions[i].working());
    let commands = app.commands();
    assert!(
        commands.iter().all(|(_, c)| matches!(
            c,
            Command::Shells(_) | Command::Inbox(_) | Command::Task(_) | Command::RecordUsage(_)
        )),
        "{commands:?}"
    );
    app.detach_external(i);
    app.apply(event(
        "session.text.delta",
        json!({"assistantMessageID":"ignored","delta":"detached"}),
    ));
    app.refresh(i);
    app.cancel(i);
    assert!(app.commands().is_empty());
    assert_eq!(app.sessions[i].conversation.entries.len(), 3);
    assert!(!app.sessions[i].can_submit());
    assert_eq!(app.attach_external(key), Some(i));
    let request = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(request, Ok(attached(false))));
    app.cancel(i);
    let s = &app.sessions[i];
    assert_eq!(s.external(), Some(ExternalSession::Observing));
    assert!(s.working() && !s.can_submit() && !s.can_answer_request());
    assert_eq!(s.draft, "local draft");
    assert_eq!(s.reading, 42.);
    assert_eq!(app.sessions.len(), 2);
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Cancel(_))));
}

#[test]
fn external_reconnect_revalidates_and_rejects_late_or_wrong_owners() {
    let mut app = Workspace::default();
    let local = scope(Provider::OpenCode, "/a");
    let key = local.external_session("ses_one").unwrap();
    let i = app.attach_external(key.clone()).unwrap();
    app.select(i);
    let request = app.commands().pop().unwrap().0;
    let reply = |scope| Reply::Attached {
        summary: summary(scope, "ses_one"),
        history: history(true),
        interactive: true,
    };
    app.apply(Event::Completed(request, Ok(reply(local.clone()))));
    app.commands();
    app.apply(event("server.disconnected", json!({})));
    let reconnect = app
        .commands()
        .into_iter()
        .find_map(|(id, c)| matches!(c,Command::Attach(k) if k==key).then_some(id))
        .unwrap();
    assert!(!app.sessions[i].interactive());
    app.apply(Event::Completed(
        reconnect,
        Ok(reply(scope(Provider::OpenCode, "/wrong"))),
    ));
    assert_eq!(app.sessions[i].external(), Some(ExternalSession::Detached));
    app.attach_external(key);
    let late = app.commands().pop().unwrap().0;
    app.detach_external(i);
    app.apply(Event::Completed(late, Ok(reply(local))));
    assert!(!app.sessions[i].interactive());
    assert!(!app.sessions[i].working());
}

#[test]
fn external_link_restores_without_reconnecting_or_replaying_a_queue() {
    let mut app = Workspace::default();
    let key = scope(Provider::OpenCode, "/a")
        .external_session("ses_one")
        .unwrap();
    let i = app.attach_external(key.clone()).unwrap();
    app.select(i);
    let request = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(
        request,
        Ok(Reply::Attached {
            summary: summary(key.scope.clone(), &key.id),
            history: history(true),
            interactive: true,
        }),
    ));
    app.send_background(i, "local follow-up".into()).unwrap();
    app.sessions[i].draft = "still editing".into();
    let mut restored = Workspace::default();
    restored.enable_store("/unused-in-reducer-test".into());
    let (load, _) = restored.commands().pop().unwrap();
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(app.snapshot())))),
    ));
    restored.select(i);
    let s = &restored.sessions[i];
    assert_eq!(s.key(), Some(key));
    assert_eq!(s.external(), Some(ExternalSession::Detached));
    assert_eq!(s.draft, "still editing");
    assert!(s.queue_paused());
    assert_eq!(s.queue[0].text, "local follow-up");
    assert!(!restored.commands().iter().any(|(_, c)| matches!(
        c,
        Command::Attach(_)
            | Command::Resume(_)
            | Command::Send(..)
            | Command::Enqueue(..)
            | Command::Start(..)
    )));
}

fn begin(workspace: &mut Workspace) -> (usize, u64, Summary) {
    let summary = summary(scope(Provider::OpenCode, "/a"), "ses_one");
    let index = workspace.new_session(summary.key.scope.clone());
    workspace.sessions[index].remote_id = Some(summary.key.id.clone());
    workspace.sessions[index].invalidate_history();
    workspace.refresh(index);
    let (request, command) = workspace.commands().pop().unwrap();
    assert!(matches!(command, Command::Resume(_)));
    (index, request, summary)
}

fn history(working: bool) -> Box<SessionHistoryPage> {
    Box::new(SessionHistoryPage {
        data: vec![json!({"id":"msg_saved", "type":"user", "text":"Saved prompt"})],
        next_cursor: Some("older".into()),
        is_working: Some(working),
        model: Some("local/saved".into()),
        effort: Some("high".into()),
        agent: Some("build".into()),
    })
}

fn event(method: &str, mut data: serde_json::Value) -> Event {
    data["sessionID"] = "ses_one".into();
    Event::OpenCode(OpenCodeEvent {
        project_path: "/a".into(),
        location: None,
        event_type: method.into(),
        data,
        id: None,
        created: None,
    })
}

fn plan_page(title: &str) -> Box<SessionHistoryPage> {
    let mut page = history(false);
    page.data.push(json!({
        "id":format!("msg_{title}"), "type":"assistant",
        "content":[{"id":format!("tool_{title}"), "type":"tool", "name":"todowrite",
            "state":{"status":"completed", "input":{"todos":[{"content":title}]}}}]
    }));
    page
}

#[test]
fn first_page_restores_tasks_unless_a_live_plan_already_arrived() {
    for live in [false, true] {
        let mut workspace = Workspace::default();
        let (index, request, summary) = begin(&mut workspace);
        if live {
            workspace.apply(event("todo.updated", json!({"todos":[{"content":"Live"}]})));
        }
        workspace.apply(Event::Completed(
            request,
            Ok(Reply::Resumed(summary, plan_page("Saved"))),
        ));
        let tasks = &workspace.sessions[index].conversation.tasks;
        assert_eq!(
            tasks.active_step().unwrap().title,
            if live { "Live" } else { "Saved" }
        );
    }
}

#[test]
fn only_plan_updates_supersede_an_in_flight_task_refresh() {
    for live in [false, true] {
        let mut workspace = Workspace::default();
        let (index, request, summary) = begin(&mut workspace);
        workspace.apply(Event::Completed(
            request,
            Ok(Reply::Resumed(summary.clone(), plan_page("Original"))),
        ));
        workspace.commands();
        workspace.refresh(index);
        let refresh = workspace.commands().pop().unwrap().0;
        if live {
            workspace.apply(event("todo.updated", json!({"todos":[{"content":"Live"}]})));
        }
        workspace.apply(event(
            "session.text.delta",
            json!({"assistantMessageID":"answer","delta":"Working"}),
        ));
        workspace.apply(Event::Completed(refresh, Ok(Reply::Session(summary))));
        let (fetch, command) = workspace.commands().pop().unwrap();
        assert!(matches!(command, Command::History(_, None)));
        workspace.apply(Event::Completed(
            fetch,
            Ok(Reply::History(*plan_page("Updated"))),
        ));
        workspace.apply(event(
            "message.updated",
            json!({
                "message":{"id":"note","type":"assistant","content":[{"type":"text","text":"Done"}]}
            }),
        ));
        let tasks = &workspace.sessions[index].conversation.tasks;
        assert_eq!(
            tasks.active_step().unwrap().title,
            if live { "Live" } else { "Updated" }
        );
    }
}

#[test]
fn bundled_resume_is_ready_without_a_history_command_and_recovers_inbox_before_queueing() {
    let mut workspace = Workspace::default();
    let (index, request, summary) = begin(&mut workspace);
    let delivered = json!({"id":"msg_saved", "type":"user", "payload":{"text":"Saved prompt"}});
    workspace.sessions[index]
        .inbox
        .snapshot(0, std::slice::from_ref(&delivered));
    workspace.sessions[index].queue.push(QueuedPrompt {
        skills: Vec::new(),
        provider_command: false,
        text: "Next".into(),
        options: Options::default(),
    });
    workspace.apply(Event::Completed(
        request,
        Ok(Reply::Resumed(summary.clone(), history(false))),
    ));
    let session = &workspace.sessions[index];
    assert!(session.loaded());
    assert!(!session.loading());
    assert_eq!(session.conversation.entries[0].text, "Saved prompt");
    assert_eq!(session.next_cursor(), Some("older"));
    assert_eq!(session.options.model.as_deref(), Some("local/saved"));
    assert_eq!(session.options.effort.as_deref(), Some("high"));
    assert_eq!(session.options.agent.as_deref(), Some("build"));
    assert!(session.inbox.items.is_empty());
    assert_eq!(session.queue.len(), 1);
    let commands = workspace.commands();
    assert_eq!(commands.len(), 2);
    assert!(matches!(&commands[0].1, Command::Shells(key) if key == &summary.key));
    assert!(matches!(&commands[1].1, Command::Inbox(key) if key == &summary.key));
    workspace.apply(Event::Completed(
        commands[1].0,
        Ok(Reply::Inbox(vec![
            delivered,
            json!({"id":"msg_pending", "type":"user", "payload":{"text":"Still queued"}}),
        ])),
    ));
    assert_eq!(workspace.sessions[index].inbox.items.len(), 1);
    assert_eq!(workspace.sessions[index].inbox.items[0].id, "msg_pending");
    assert_eq!(workspace.sessions[index].queue.len(), 1);
    assert!(workspace.commands().is_empty());
}

#[test]
fn bundled_resume_preserves_navigation_live_text_activity_title_and_edited_options() {
    let mut workspace = Workspace::default();
    let (index, request, mut summary) = begin(&mut workspace);
    let other = workspace.new_session(scope(Provider::OpenCode, "/b"));
    workspace.sessions[other].remote_id = Some("ses_one".into());
    workspace.apply(event(
        "session.text.delta",
        json!({"assistantMessageID":"answer", "delta":"Live answer"}),
    ));
    workspace.apply(event("session.renamed", json!({"title":"Live title"})));
    workspace.sessions[index].options.model = Some("local/chosen".into());
    workspace.options_changed(index);
    summary.options.model = Some("local/stale".into());
    let mut page = history(false);
    page.data.push(
        json!({"id":"answer", "type":"assistant", "content":[{"type":"text", "text":"Live"}]}),
    );
    workspace.apply(Event::Completed(request, Ok(Reply::Resumed(summary, page))));
    let session = &workspace.sessions[index];
    assert!(session.working());
    assert!(session.loaded());
    assert_eq!(session.title, "Live title");
    assert_eq!(session.options.model.as_deref(), Some("local/chosen"));
    assert_eq!(session.conversation.entries.len(), 2);
    assert_eq!(session.conversation.entries[0].text, "Saved prompt");
    assert_eq!(session.conversation.entries[1].text, "Live answer");
    assert_eq!(workspace.selected, Some(other));
    assert!(workspace.sessions[other].conversation.entries.is_empty());
}

#[test]
fn bundled_resume_cannot_resurrect_cancelled_activity() {
    let mut workspace = Workspace::default();
    let (index, request, mut summary) = begin(&mut workspace);
    workspace.apply(event("session.execution.started", json!({})));
    workspace.cancel(index);
    let cancel = workspace
        .commands()
        .into_iter()
        .find(|(_, command)| matches!(command, Command::Cancel(_)))
        .unwrap()
        .0;
    workspace.apply(Event::Completed(cancel, Ok(Reply::Done)));
    summary.working = true;
    workspace.apply(Event::Completed(
        request,
        Ok(Reply::Resumed(summary, history(true))),
    ));
    assert!(!workspace.sessions[index].working());
    assert!(!workspace.sessions[index].stopping());
    assert!(workspace.sessions[index].queue_paused());
}

#[test]
fn bundled_resume_rejects_other_session_project_and_provider_before_applying_history() {
    for wrong in [
        summary(scope(Provider::OpenCode, "/a"), "ses_other"),
        summary(scope(Provider::OpenCode, "/b"), "ses_one"),
        summary(scope(Provider::Codex, "/a"), "ses_one"),
    ] {
        let mut workspace = Workspace::default();
        let (index, request, _) = begin(&mut workspace);
        workspace.apply(Event::Completed(
            request,
            Ok(Reply::Resumed(wrong, history(false))),
        ));
        let session = &workspace.sessions[index];
        assert!(!session.loaded());
        assert!(!session.loading());
        assert!(session
            .error
            .as_deref()
            .unwrap()
            .contains("different session"));
        assert!(session.conversation.entries.is_empty());
        assert!(workspace.commands().is_empty());
    }
}

#[test]
fn bundled_resume_failure_retries_and_ignores_duplicate_old_completions() {
    let mut workspace = Workspace::default();
    let (index, first, summary) = begin(&mut workspace);
    workspace.apply(Event::Completed(first, Err("history unavailable".into())));
    assert!(!workspace.sessions[index].loading());
    assert!(!workspace.sessions[index].loaded());
    assert_eq!(
        workspace.sessions[index].error.as_deref(),
        Some("history unavailable")
    );
    assert!(workspace.commands().is_empty());
    workspace.refresh(index);
    let retry = workspace.commands().pop().unwrap().0;
    workspace.apply(Event::Completed(
        first,
        Ok(Reply::Resumed(summary.clone(), history(false))),
    ));
    assert!(workspace.sessions[index].loading());
    assert!(!workspace.sessions[index].loaded());
    assert!(workspace.sessions[index].conversation.entries.is_empty());
    workspace.apply(Event::Completed(
        retry,
        Ok(Reply::Resumed(summary, history(false))),
    ));
    assert!(workspace.sessions[index].loaded());
    assert!(!workspace.sessions[index].loading());
    assert!(workspace.sessions[index].error.is_none());
}

#[test]
fn disconnect_retires_a_pending_history_reply_before_reconnect() {
    let mut workspace = Workspace::default();
    let (index, first, mut summary) = begin(&mut workspace);
    workspace.apply(event("server.disconnected", json!({})));
    let (reconnect, command) = workspace.commands().pop().unwrap();
    assert!(matches!(command, Command::Resume(_)));
    assert_ne!(first, reconnect);

    summary.working = true;
    workspace.apply(Event::Completed(
        first,
        Ok(Reply::Resumed(summary.clone(), history(true))),
    ));
    let session = &workspace.sessions[index];
    assert!(session.disconnected);
    assert!(session.loading());
    assert!(!session.working());
    assert!(session.conversation.entries.is_empty());

    summary.working = false;
    workspace.apply(Event::Completed(
        reconnect,
        Ok(Reply::Resumed(summary, history(false))),
    ));
    let session = &workspace.sessions[index];
    assert!(!session.disconnected);
    assert!(!session.loading());
    assert!(session.loaded());
}

#[test]
fn failed_older_page_preserves_the_cursor_for_retry() {
    let mut workspace = Workspace::default();
    let (index, request, summary) = begin(&mut workspace);
    workspace.apply(Event::Completed(
        request,
        Ok(Reply::Resumed(summary, history(false))),
    ));
    workspace.commands();

    workspace.older(index);
    let (request, command) = workspace.commands().pop().unwrap();
    assert!(matches!(command, Command::History(_, Some(cursor)) if cursor == "older"));
    assert!(workspace.sessions[index].loaded());
    assert!(workspace.sessions[index].loading());
    workspace.apply(Event::Completed(request, Err("page unavailable".into())));
    assert!(!workspace.sessions[index].loading());
    assert_eq!(workspace.sessions[index].next_cursor(), Some("older"));

    workspace.older(index);
    let command = workspace.commands().pop().unwrap().1;
    assert!(matches!(command, Command::History(_, Some(cursor)) if cursor == "older"));
}

#[test]
fn bundled_refresh_preserves_exhausted_pagination_and_restores_failure_notice() {
    let mut workspace = Workspace::default();
    let (index, request, summary) = begin(&mut workspace);
    workspace.apply(Event::Completed(
        request,
        Ok(Reply::Resumed(summary.clone(), history(false))),
    ));
    workspace.commands();
    workspace.older(index);
    let (older, command) = workspace.commands().pop().unwrap();
    assert!(matches!(command, Command::History(_, Some(cursor)) if cursor == "older"));
    workspace.apply(Event::Completed(older, Ok(page(Vec::new(), false))));
    assert!(workspace.sessions[index].next_cursor().is_none());
    workspace.refresh(index);
    let refresh = workspace.commands().pop().unwrap().0;
    let mut page = history(false);
    page.data.push(json!({"id":"idle", "type":"idle", "outcome":"failed", "time":{"created":123}, "error":{"message":"Provider failure"}}));
    workspace.apply(Event::Completed(refresh, Ok(Reply::Resumed(summary, page))));
    let session = &workspace.sessions[index];
    assert!(session.next_cursor().is_none());
    assert!(session.queue_paused());
    assert_eq!(
        session.conversation.failure.notice().unwrap().message,
        "Provider failure"
    );
}

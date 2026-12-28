use super::*;

#[test]
fn background_submission_keeps_selection_draft_and_failed_work_separate() {
    let mut app = Workspace::default();
    let scope = scope(Provider::OpenCode, "/project");
    let selected = app.new_session(scope.clone());
    let target = app.new_background_session(scope);
    app.sessions[target].draft = "unfinished".into();
    app.send_background(target, "/literal".into()).unwrap();
    let request = app
        .commands()
        .into_iter()
        .find_map(|(id, cmd)| matches!(cmd, Command::Start(..)).then_some(id))
        .unwrap();
    app.send_background(target, "next".into()).unwrap();
    app.apply(Event::Completed(request, Err("offline".into())));
    assert_eq!(app.selected, Some(selected));
    let session = &app.sessions[target];
    assert_eq!(session.draft, "unfinished");
    assert!(session.failed_prompt.is_none());
    assert_eq!(session.queue[0].text, "/literal");
    assert_eq!(session.queue[1].text, "next");
    assert!(app.send_background(target, "blocked".into()).is_err());
}

#[test]
fn submission_trace_conforms_to_spock_spec() {
    use std::io::Write;
    use std::process::{Command as Process, Stdio};

    let mut trace = Vec::new();
    let observe = |w: &Workspace, index: usize| {
        let s = &w.sessions[index];
        json!({
            "has_remote_id": s.remote_id.is_some(),
            "working": s.working(),
            "queue_len": s.queue.len(),
            "queue_paused": s.queue_paused(),
            "has_error": s.error.is_some(),
            "failed_prompt": s.failed_prompt.is_some(),
            "pending_auto_retry": s.queue_state.retries(),
        })
    };

    // Scenario A: cancel during creation recovers prompt and never submits it.
    {
        let mut app = Workspace::default();
        let sc = scope(Provider::Codex, "/a");
        let index = app.new_session(sc.clone());
        trace.push(json!({ "state": observe(&app, index) }));

        assert!(app.send(index, "keep me".into()));
        let (create, _) = app.commands().pop().unwrap();
        trace.push(json!({ "action": "send", "args": [], "state": observe(&app, index) }));

        app.cancel(index);
        trace.push(json!({ "action": "cancel", "args": [], "state": observe(&app, index) }));

        app.apply(Event::Completed(
            create,
            Ok(Reply::Session(summary(sc, "new"))),
        ));
        assert!(app.commands().is_empty());
        assert_eq!(
            app.sessions[index].failed_prompt.as_deref(),
            Some("keep me")
        );
        trace.push(json!({
            "action": "complete_creation_ok",
            "args": [],
            "state": observe(&app, index)
        }));

        // Scenario B: stop before rejected admission clears optimistic work and recovers prompt.
        assert!(app.send(index, "Keep this prompt".into()));
        let (send, command) = app.commands().pop().unwrap();
        assert!(matches!(command, Command::Send(..)));
        trace.push(json!({ "action": "send", "args": [], "state": observe(&app, index) }));

        app.cancel(index);
        assert!(app.sessions[index].stopping());
        assert!(app.commands().is_empty());
        trace.push(json!({ "action": "cancel", "args": [], "state": observe(&app, index) }));

        app.apply(Event::Completed(send, Err("offline".into())));
        assert_eq!(
            app.sessions[index].failed_prompt.as_deref(),
            Some("Keep this prompt")
        );
        assert!(app.sessions[index].auto_resume().is_idle());
        assert!(app.sessions[index].conversation.entries.is_empty());
        trace.push(json!({
            "action": "complete_admission_retryable_err",
            "args": [],
            "state": observe(&app, index)
        }));
    }

    let jsonl = trace
        .iter()
        .map(|line| serde_json::to_string(line).unwrap())
        .collect::<Vec<_>>()
        .join("\n");

    let spock = std::env::var("SPOCK_BIN").unwrap_or_else(|_| "spock".to_owned());
    let spec = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../specs/submission_auto_resume.spock");
    let Ok(mut child) = Process::new(&spock)
        .args(["trace", spec.to_str().unwrap(), "-", "--model", "fixed"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return;
    };
    child
        .stdin
        .take()
        .unwrap()
        .write_all(jsonl.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "spock trace failed (exit {:?}):\n{}\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn antigravity_questions_hold_followups_until_dismissal_or_the_answer_turn_finishes() {
    for dismiss in [false, true] {
        let mut app = Workspace::default();
        let sc = scope(Provider::Antigravity, "/a");
        let i = started(&mut app, sc.clone(), "thread");
        let event = |method: &str, params| {
            Event::Antigravity(caelum_protocol::AntigravityEvent {
                project_path: "/a".into(),
                session_id: Some("thread".into()),
                method: method.into(),
                params,
            })
        };
        let question = caelum_protocol::QuestionPrompt {
            provider: "antigravity".into(),
            project_path: "/a".into(),
            session_id: "thread".into(),
            request_id: "ask".into(),
            title: "Choose".into(),
            fields: vec![json!({"key":"q0","type":"string","title":"Color"})],
        };
        if dismiss {
            app.apply(Event::Questions(vec![question.clone()]));
        }
        app.apply(event(
            "antigravity/turnCompleted",
            json!({"awaitingQuestion":true}),
        ));
        app.send_background(i, "follow up".into()).unwrap();
        assert!(!app.sessions[i].working());
        let answer = json!({"q0":"blue"}).as_object().unwrap().clone();
        if dismiss {
            let failed = app.answer(question.clone(), Some(answer.clone())).unwrap();
            app.apply(Event::Completed(failed, Err("answer rejected".into())));
        } else {
            app.apply(Event::Questions(vec![question.clone()]));
        }
        app.resume_queue(i);
        assert_eq!(app.sessions[i].queue.len(), 1);

        let reply = app.answer(question, (!dismiss).then_some(answer)).unwrap();
        // The broker and provider events travel on independent channels.
        app.apply(Event::Questions(vec![]));
        app.apply(Event::Completed(reply, Ok(Reply::Done)));
        if !dismiss {
            assert_eq!(app.sessions[i].queue.len(), 1);
            app.apply(event("antigravity/turnStarted", json!({})));
            app.apply(event(
                "antigravity/turnCompleted",
                json!({"stopReason":"end_turn"}),
            ));
            let (request, _) = app
                .commands()
                .into_iter()
                .find(|(_, c)| matches!(c, Command::Resume(_)))
                .unwrap();
            let Reply::History(idle) = page(vec![], false) else {
                unreachable!()
            };
            app.apply(Event::Completed(
                request,
                Ok(Reply::Resumed(summary(sc, "thread"), Box::new(idle))),
            ));
        }
        let sent: Vec<_> = app
            .commands()
            .into_iter()
            .filter_map(|(_, c)| match c {
                Command::Send(key, text, ..) => Some((key.id, text)),
                _ => None,
            })
            .collect();
        assert_eq!(sent, [("thread".into(), "follow up".into())]);
    }
}

#[test]
fn provider_interruptions_without_error_details_hold_queued_work_after_refresh() {
    for status in ["interrupted", "cancelled", "failed"] {
        let mut app = Workspace::default();
        let sc = scope(Provider::Codex, "/a");
        let i = started(&mut app, sc.clone(), "thread");
        assert!(app.send(i, "only after success".into()));
        app.apply(codex(
            "/a",
            "thread",
            "turn/completed",
            json!({"turn":{"status":status}}),
        ));
        let (resume, _) = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Resume(_)))
            .unwrap();
        let Reply::History(idle) = page(vec![], false) else {
            unreachable!()
        };
        app.apply(Event::Completed(
            resume,
            Ok(Reply::Resumed(summary(sc, "thread"), Box::new(idle))),
        ));
        assert!(app.sessions[i].queue_paused(), "{status}");
        assert_eq!(app.sessions[i].queue.len(), 1);
        assert!(!app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Send(..))));
    }
}

#[test]
fn queues_wait_for_reconciled_idle_and_stop_requires_explicit_resume() {
    let mut app = Workspace::default();
    let sc = scope(Provider::Codex, "/a");
    let index = started(&mut app, sc.clone(), "thread");
    app.send(index, "queued".into());
    assert!(app.commands().is_empty());
    assert_eq!(app.sessions[index].queue.len(), 1);
    app.cancel(index);
    let (cancel, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(cancel, Ok(Reply::Done)));
    let (resume, _) = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Resume(_)))
        .unwrap();
    app.apply(Event::Completed(
        resume,
        Ok(Reply::Session(summary(sc, "thread"))),
    ));
    let (history, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(history, Ok(page(vec![], false))));
    assert!(app.commands().is_empty());
    assert_eq!(app.sessions[index].queue.len(), 1);
    app.resume_queue(index);
    assert!(
        matches!(app.commands().as_slice(), [(_, Command::Send(_, prompt, ..))] if prompt == "queued")
    );
}

#[test]
fn queued_settings_and_edits_during_creation_keep_their_own_options() {
    let mut app = Workspace::default();
    let sc = scope(Provider::Codex, "/a");
    let index = app.new_session(sc.clone());
    app.sessions[index].options.model = Some("first".into());
    app.send(index, "first prompt".into());
    let (start, _) = app.commands().pop().unwrap();
    app.sessions[index].options.model = Some("second".into());
    app.options_changed(index);
    app.send(index, "queued prompt".into());
    app.sessions[index].options.model = Some("third".into());
    app.options_changed(index);
    app.apply(Event::Completed(
        start,
        Ok(Reply::Session(summary(sc.clone(), "s"))),
    ));
    let (send, command) = app.commands().pop().unwrap();
    assert!(
        matches!(command, Command::Send(_, _, options, ..) if options.model.as_deref() == Some("first"))
    );
    app.apply(Event::Completed(send, Ok(Reply::Done)));
    app.apply(codex(
        "/a",
        "s",
        "turn/completed",
        json!({"turn":{"status":"completed"}}),
    ));
    let (resume, _) = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Resume(_)))
        .unwrap();
    let mut old = summary(sc, "s");
    old.options.model = Some("first".into());
    app.apply(Event::Completed(resume, Ok(Reply::Session(old))));
    let (history, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(history, Ok(page(vec![], false))));
    assert!(
        matches!(app.commands().as_slice(), [(_, Command::Send(_, text, options, ..))] if text == "queued prompt" && options.model.as_deref() == Some("second"))
    );
    assert_eq!(app.sessions[index].options.model.as_deref(), Some("third"));
}

#[test]
fn delayed_creation_and_send_never_steal_selection_or_cross_scopes() {
    let mut workspace = Workspace::default();
    let a = scope(Provider::Codex, "/a");
    let first = workspace.new_session(a.clone());
    workspace.send(first, "first prompt".into());
    let (create, _) = workspace.commands().pop().unwrap();
    let second = workspace.new_session(scope(Provider::OpenCode, "/b"));
    workspace.apply(Event::Completed(
        create,
        Ok(Reply::Session(summary(a, "same-id"))),
    ));
    assert_eq!(workspace.selected, Some(second));
    let (send, command) = workspace.commands().pop().unwrap();
    assert!(matches!(command, Command::Send(key, ..) if key.scope.project == "/a"));
    workspace.apply(codex(
        "/b",
        "same-id",
        "item/agentMessage/delta",
        json!({"itemId":"answer", "delta":"wrong"}),
    ));
    workspace.apply(Event::OpenCode(OpenCodeEvent {
        project_path: "/a".into(),
        event_type: "session.text.delta".into(),
        data: json!({"sessionID":"same-id","assistantMessageID":"answer","delta":"wrong provider"}),
        id: None,
        created: None,
        location: None,
    }));
    workspace.apply(codex(
        "/a",
        "same-id",
        "item/agentMessage/delta",
        json!({"itemId":"answer", "delta":"right"}),
    ));
    workspace.apply(codex(
        "/a",
        "same-id",
        "turn/completed",
        json!({"turn":{"id":"turn","status":"completed"}}),
    ));
    workspace.apply(Event::Completed(send, Ok(Reply::Done)));
    assert!(
        !workspace.sessions[first].working(),
        "late admission cannot resurrect a completed turn"
    );
    assert_eq!(
        workspace.sessions[first].conversation.entries[1].text,
        "right"
    );
    assert!(workspace.sessions[second].conversation.entries.is_empty());
    assert_eq!(workspace.selected, Some(second));
}

#[test]
fn cancellation_waits_for_admission_and_failures_remain_retryable() {
    let mut workspace = Workspace::default();
    let origin = scope(Provider::OpenCode, "/a");
    let index = workspace.new_session(origin.clone());
    workspace.send(index, "recover me".into());
    let (create, _) = workspace.commands().pop().unwrap();
    workspace.apply(Event::Completed(
        create,
        Ok(Reply::Session(summary(origin, "ses_a"))),
    ));
    let (send, _) = workspace.commands().pop().unwrap();
    workspace.cancel(index);
    assert!(workspace.commands().is_empty());
    workspace.apply(Event::Completed(send, Ok(Reply::Done)));
    let (cancel, command) = workspace.commands().pop().unwrap();
    assert!(matches!(command, Command::Cancel(_)));
    workspace.apply(Event::Completed(cancel, Err("cancel unavailable".into())));
    assert!(workspace.sessions[index].working());
    assert!(!workspace.sessions[index].stopping());

    let other = workspace.new_session(scope(Provider::Codex, "/b"));
    workspace.send(other, "failed creation".into());
    let (request, _) = workspace.commands().pop().unwrap();
    workspace.apply(Event::Completed(
        request,
        Err("Provider rejected session creation".into()),
    ));
    assert_eq!(
        workspace.sessions[other].failed_prompt.as_deref(),
        Some("failed creation")
    );
    assert!(workspace.sessions[other].can_send());
}

fn opencode(method: &str, mut data: serde_json::Value) -> Event {
    data["sessionID"] = "ses_test".into();
    Event::OpenCode(OpenCodeEvent {
        project_path: "/a".into(),
        event_type: method.into(),
        data,
        id: None,
        created: None,
        location: None,
    })
}

#[test]
fn send_now_steers_the_started_codex_turn_and_adopts_its_user_echo() {
    let mut app = Workspace::default();
    let i = started(&mut app, scope(Provider::Codex, "/a"), "thread");
    app.apply(codex(
        "/a",
        "thread",
        "turn/started",
        json!({"turn":{"id":"active"}}),
    ));
    app.apply(codex(
        "/a",
        "thread",
        "item/agentMessage/delta",
        json!({"itemId":"answer","delta":"Working"}),
    ));
    let start = app.sessions[i].conversation.turn_started_at();
    assert!(app.send(i, "later".into()));
    app.sessions[i].draft = "urgent".into();
    assert!(app.send_now(i, "urgent".into()));
    let commands = app.commands();
    let [(
        request,
        Command::Steer(
            key,
            text,
            Steering::Codex {
                expected_turn_id, ..
            },
        ),
    )] = commands.as_slice()
    else {
        panic!("expected just turn/steer: {commands:?}");
    };
    assert_eq!(key.id, "thread");
    assert_eq!(expected_turn_id, "active");
    assert_eq!(text, "urgent");
    let s = &app.sessions[i];
    assert!(s.draft.is_empty() && s.working() && !s.stopping());
    assert_eq!(s.queue.len(), 1);
    assert_eq!(s.queue[0].text, "later");
    assert_eq!(s.conversation.turn_started_at(), start);
    assert!(s.conversation.entries[2].optimistic());
    assert!(presentation::steering(&s.conversation.entries, 2));
    assert_eq!(
        app.snapshot().sessions[i]
            .pending_submission
            .as_ref()
            .unwrap()
            .text,
        "urgent"
    );

    let item = json!({"turnId":"active","item":{"id":"follow","type":"userMessage","content":[{"type":"text","text":"urgent"}]}});
    app.apply(codex("/a", "thread", "item/started", item.clone()));
    app.apply(Event::Completed(*request, Ok(Reply::Done)));
    app.apply(codex("/a", "thread", "item/completed", item));
    app.apply(codex(
        "/a",
        "thread",
        "item/agentMessage/delta",
        json!({"itemId":"answer","delta":" still"}),
    ));
    let s = &app.sessions[i];
    assert!(s.working() && !s.stopping() && !s.submitting());
    assert_eq!(s.conversation.entries.len(), 3);
    assert_eq!(s.conversation.entries[1].text, "Working still");
    assert!(!s.conversation.entries[2].optimistic());
    assert_eq!(s.conversation.entries[2].metadata["turnId"], "active");
    assert!(presentation::steering(&s.conversation.entries, 2));
    assert_eq!(
        presentation::turn_start(&s.conversation.entries, 3),
        Some(0)
    );
    // Item completion also invalidates the checkout.
    assert!(app
        .commands()
        .iter()
        .all(|(_, c)| matches!(c, Command::Task(_))));
}

#[test]
fn codex_resume_recovers_only_the_current_in_progress_turn_for_steering() {
    let mut app = Workspace::default();
    let sc = scope(Provider::Codex, "/a");
    let i = app.new_session(sc.clone());
    app.sessions[i].remote_id = Some("thread".into());
    app.sessions[i].invalidate_history();
    app.refresh(i);
    let (r, _) = app.commands().pop().unwrap();
    let Reply::History(history) = page(
        vec![json!({"status":"inProgress","id":"live","items":[]})],
        true,
    ) else {
        unreachable!()
    };
    app.apply(Event::Completed(
        r,
        Ok(Reply::Resumed(summary(sc, "thread"), Box::new(history))),
    ));
    assert!(app.sessions[i].can_steer());
    assert!(app.send_now(i, "more".into()));
    assert!(matches!(app.commands().as_slice(),
        [(_, Command::Steer(_, _, Steering::Codex { expected_turn_id, .. }))] if expected_turn_id == "live"));
    app.apply(codex(
        "/a",
        "thread",
        "turn/completed",
        json!({"turn":{"id":"live","status":"completed"}}),
    ));
    assert!(!app.sessions[i].can_steer());
}

#[test]
fn opencode_send_now_bypasses_inbox_and_reconciles_the_steer_without_a_queue_row() {
    use crate::templates::{Catalog, Target, Template};
    let mut app = Workspace::default();
    let sc = scope(Provider::OpenCode, "/a");
    let i = started(&mut app, sc.clone(), "ses_test");
    assert!(app.send(i, "ordinary".into()));
    let (enqueue, Command::Enqueue(_, queued, ..)) = app.commands().pop().unwrap() else {
        panic!()
    };
    app.apply(Event::Completed(enqueue, Ok(Reply::Done)));
    app.refresh_inbox(i);
    let (snapshot, _) = app.commands().pop().unwrap();
    app.skills.insert(
        sc,
        Ok(vec![crate::opencode::Skill {
            id: "review".into(),
            name: "Review".into(),
            description: String::new(),
        }]),
    );
    app.templates = Catalog::Ready {
        target: Target::Checkout("/a".into()),
        items: vec![Template::parse("explain".into(), "Now $1".into()).unwrap()],
    };
    app.attach(
        i,
        Attachment::new("notes.md".into(), "note".into(), None, false),
    );
    app.sessions[i].draft = "/explain $review".into();
    assert!(app.send_now(i, "/explain $review".into()));
    let commands = app.commands();
    let [(r, Command::Steer(key, text, Steering::OpenCode { message_id, skills }))] =
        commands.as_slice()
    else {
        panic!("expected just OpenCode steering: {commands:?}")
    };
    assert_eq!(key.id, "ses_test");
    assert_eq!(skills, &["review"]);
    let (expanded, files) = split_context(text);
    assert_eq!(expanded, "Now $review");
    assert_eq!(files[0].content, "note");
    let s = &app.sessions[i];
    assert!(s.draft.is_empty() && s.attachments.is_empty());
    assert!(s.queue.is_empty() && !s.stopping());
    assert_eq!(s.inbox.items.len(), 1);
    assert_ne!(message_id, &queued);
    assert!(s.conversation.entries[1].optimistic());
    assert_eq!(
        s.conversation.entries[1].id,
        format!("opencode-{message_id}")
    );
    assert!(presentation::steering(&s.conversation.entries, 1));

    let receipt =
        json!({"id":message_id,"type":"user","delivery":"steer","payload":{"text":expanded}});
    app.apply(Event::Completed(
        snapshot,
        Ok(Reply::Inbox(vec![
            json!({"id":queued,"type":"user","delivery":"queue","payload":{"text":"ordinary"}}),
            receipt.clone(),
        ])),
    ));
    app.apply(opencode(
        "session.inbox.enqueued",
        json!({"inboxID":message_id,"item":receipt}),
    ));
    assert_eq!(app.sessions[i].inbox.items.len(), 1);
    app.apply(opencode(
        "session.inbox.delivered",
        json!({"inboxID":message_id}),
    ));
    // Delivery can beat a lost HTTP response; never interrupt or deliver it twice.
    app.apply(Event::Completed(*r, Err("response lost".into())));
    let s = &app.sessions[i];
    assert!(s.working() && !s.stopping() && s.queue.is_empty());
    assert_eq!(s.inbox.items[0].id, queued);
    assert_eq!(s.conversation.entries.len(), 2);
    assert!(!s.conversation.entries[1].optimistic());
    assert_eq!(&s.conversation.entries[1].text, text);
    assert!(presentation::steering(&s.conversation.entries, 1));
    assert!(app.commands().is_empty());
}

#[test]
fn send_queued_now_steers_the_selected_snapshot_even_with_provider_work_pending() {
    let mut app = Workspace::default();
    let i = started(&mut app, scope(Provider::OpenCode, "/a"), "ses_test");
    assert!(app.send(i, "inbox".into()));
    app.commands();
    app.sessions[i].pause_queue();
    assert!(app.send(i, "first".into()));
    app.attach(
        i,
        Attachment::new("note".into(), "captured".into(), None, false),
    );
    assert!(app.send(i, "second".into()));
    app.sessions[i].queue[1].skills.push("saved".into());
    app.sessions[i].draft = "independent".into();
    assert!(app.send_queued_now(i, 1));
    let (request, Command::Steer(_, text, Steering::OpenCode { skills, .. })) =
        app.commands().pop().unwrap()
    else {
        panic!()
    };
    assert_eq!(skills, ["saved"]);
    assert_eq!(split_context(&text).0, "second");
    assert_eq!(split_context(&text).1[0].content, "captured");
    app.apply(Event::Completed(request, Ok(Reply::Done)));
    let s = &app.sessions[i];
    assert_eq!(s.draft, "independent");
    assert_eq!(s.inbox.items.len(), 1);
    assert!(s.queue_paused() && s.working() && !s.stopping());
    assert_eq!(s.queue.len(), 1);
    assert_eq!(s.queue[0].text, "first");
    assert_eq!(s.conversation.entries.last().unwrap().text, text);
    assert!(app.commands().is_empty());
}

#[test]
fn idle_send_now_dispatches_only_the_selected_work_despite_pause_inbox_and_refresh() {
    for queued in [false, true] {
        let mut app = Workspace::default();
        let i = started(&mut app, scope(Provider::OpenCode, "/a"), "ses_test");
        assert!(app.send(i, "inbox".into()));
        app.commands();
        app.sessions[i].pause_queue();
        assert!(app.send(i, "later".into()));
        if queued {
            assert!(app.send(i, "urgent".into()));
        }
        app.sessions[i].conversation.settle();
        app.refresh(i);
        let (stale, _) = app.commands().pop().unwrap();
        app.refresh_inbox(i);
        app.commands();
        app.sessions[i].error = Some("old failure".into());
        assert!(if queued {
            app.send_queued_now(i, 1)
        } else {
            app.send_now(i, "urgent".into())
        });
        assert!(
            matches!(app.commands().as_slice(), [(_, Command::Send(_, text, ..))] if text == "urgent")
        );
        app.apply(Event::Completed(stale, Err("stale read".into())));
        let s = &app.sessions[i];
        assert!(s.working() && !s.loading() && s.error.is_none());
        assert_eq!(s.queue.len(), 1);
        assert_eq!(s.queue[0].text, "later");
        assert!(s.queue_paused());
        assert_eq!(s.inbox.items.len(), 1);
        assert!(app.commands().is_empty());
    }
}

#[test]
fn antigravity_send_now_waits_for_the_prompt_reply_after_writing_cancel() {
    let mut app = Workspace::default();
    let i = started(&mut app, scope(Provider::Antigravity, "/a"), "thread");
    assert!(app.send_now(i, "replacement".into()));
    let (cancel, Command::Cancel(_)) = app.commands().pop().unwrap() else {
        panic!("expected cancellation");
    };
    app.apply(Event::Completed(cancel, Ok(Reply::Done)));
    app.refresh(i);
    assert!(app.sessions[i].stopping());
    assert!(app.commands().is_empty());
    app.apply(Event::Antigravity(caelum_protocol::AntigravityEvent {
        project_path: "/a".into(),
        session_id: Some("thread".into()),
        method: "antigravity/turnCompleted".into(),
        params: json!({"stopReason":"cancelled"}),
    }));
    let commands = app.commands();
    let turns: Vec<_> = commands
        .iter()
        .filter_map(|(_, command)| match command {
            Command::Send(key, text, ..) => Some((key.id.as_str(), text.as_str())),
            Command::Cancel(_) | Command::Resume(_) | Command::Start(..) => {
                panic!("unexpected lifecycle command: {command:?}")
            }
            _ => None,
        })
        .collect();
    assert_eq!(turns, [("thread", "replacement")], "{commands:?}");
    assert!(app.sessions[i].working() && !app.sessions[i].stopping());
}

#[test]
fn unavailable_steering_interrupts_then_sends_before_refresh_or_queue_advancement() {
    for provider in [Provider::Antigravity, Provider::Codex] {
        let mut app = Workspace::default();
        let i = started(&mut app, scope(provider, "/a"), "thread");
        assert!(app.send(i, "later".into()));
        assert!(app.send(i, "urgent".into()));
        assert!(!app.sessions[i].can_steer());
        assert!(app.send_queued_now(i, 1));
        assert_eq!(app.sessions[i].queue.len(), 1);
        let (cancel, Command::Cancel(_)) = app.commands().pop().unwrap() else {
            panic!()
        };
        assert!(app.sessions[i].stopping());
        app.refresh(i);
        let stale = if provider == Provider::Codex {
            let (stale, _) = app.commands().pop().unwrap();
            app.apply(codex(
                "/a",
                "thread",
                "turn/completed",
                json!({"turn":{"status":"interrupted"}}),
            ));
            Some(stale)
        } else {
            // An ACP session/load would race the cancellation and replace the worker.
            assert!(app.commands().is_empty());
            app.apply(Event::Antigravity(caelum_protocol::AntigravityEvent {
                project_path: "/a".into(),
                session_id: Some("thread".into()),
                method: "antigravity/turnCompleted".into(),
                params: json!({"stopReason":"cancelled"}),
            }));
            None
        };
        assert!(!app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Send(..))));
        let stopped = if provider == Provider::Codex {
            Err("no active turn".into())
        } else {
            Ok(Reply::Done)
        };
        app.apply(Event::Completed(cancel, stopped));
        assert!(
            matches!(app.commands().as_slice(), [(_, Command::Send(_, text, ..))] if text == "urgent")
        );
        if let Some(stale) = stale {
            app.apply(Event::Completed(stale, Err("stale".into())));
        }
        let s = &app.sessions[i];
        assert!(s.working() && !s.queue_paused() && !s.stopping() && !s.loading());
        assert_eq!(s.queue[0].text, "later");
        assert!(s.error.is_none());
    }
}

#[test]
fn rejected_steering_falls_back_once_without_losing_the_original_user_entry() {
    for provider in [Provider::Codex, Provider::OpenCode] {
        let mut app = Workspace::default();
        let i = started(&mut app, scope(provider, "/a"), "ses_test");
        if provider == Provider::Codex {
            app.apply(codex(
                "/a",
                "ses_test",
                "turn/started",
                json!({"turn":{"id":"active"}}),
            ));
        } else {
            assert!(app.send(i, "inbox".into()));
            app.refresh_inbox(i);
            app.commands();
        }
        assert!(app.send_now(i, "urgent".into()));
        let (steer, Command::Steer(_, _, target)) = app.commands().pop().unwrap() else {
            panic!()
        };
        app.apply(Event::Completed(steer, Err("unsupported method".into())));
        let s = &app.sessions[i];
        assert!(s.queue.is_empty() && s.stopping());
        assert_eq!(s.conversation.entries.len(), 1);
        assert_eq!(s.conversation.entries[0].text, "Hello");
        let (cancel, Command::Cancel(_)) = app.commands().pop().unwrap() else {
            panic!()
        };
        if provider == Provider::OpenCode {
            app.apply(opencode("session.execution.interrupted", json!({})));
            assert_eq!(app.sessions[i].inbox.items.len(), 1);
            app.commands();
        }
        app.apply(Event::Completed(cancel, Ok(Reply::Done)));
        let commands = app.commands();
        let [(_, Command::Send(_, text, _, _, id, _))] = commands.as_slice() else {
            panic!("expected immediate fallback, got {commands:?}");
        };
        assert_eq!(text, "urgent");
        if let Steering::OpenCode { message_id, .. } = target {
            assert_eq!(id.as_ref(), Some(&message_id));
        }
        let s = &app.sessions[i];
        assert!(s.working() && s.queue.is_empty() && !s.stopping());
        assert_eq!(s.conversation.entries.len(), 2);
        assert!(!presentation::steering(&s.conversation.entries, 1));
    }
}

#[test]
fn failed_interrupt_recovers_the_priority_prompt_without_overwriting_a_new_draft() {
    let mut app = Workspace::default();
    let i = started(&mut app, scope(Provider::Codex, "/a"), "thread");
    assert!(app.send_now(i, "urgent".into()));
    let (cancel, Command::Cancel(_)) = app.commands().pop().unwrap() else {
        panic!()
    };
    app.sessions[i].draft = "new draft".into();
    app.apply(Event::Completed(cancel, Err("cannot stop".into())));
    let s = &app.sessions[i];
    assert_eq!(s.failed_prompt.as_deref(), Some("urgent"));
    assert_eq!(s.draft, "new draft");
    assert!(s.working() && !s.stopping() && s.queue.is_empty());
    assert!(app.commands().is_empty());
}

#[test]
fn opencode_send_now_cannot_overtake_the_initial_prompt_during_admission() {
    let mut app = Workspace::default();
    let sc = scope(Provider::OpenCode, "/a");
    let i = app.new_session(sc.clone());
    assert!(app.send(i, "first".into()));
    let (create, Command::Start(..)) = app.commands().pop().unwrap() else {
        panic!()
    };
    app.apply(Event::Completed(
        create,
        Ok(Reply::Session(summary(sc, "ses_test"))),
    ));
    let (admit, Command::Send(_, first, ..)) = app.commands().pop().unwrap() else {
        panic!()
    };
    assert_eq!(first, "first");
    assert!(app.send_now(i, "follow up".into()));
    assert!(!app.send_now(i, "another".into()));
    assert!(app.commands().is_empty() && app.sessions[i].queue.is_empty());
    let saved = &app.snapshot().sessions[i];
    assert_eq!(saved.pending_submission.as_ref().unwrap().text, "first");
    assert_eq!(saved.queue[0].text, "follow up");

    app.apply(Event::Completed(admit, Ok(Reply::Done)));
    assert!(
        matches!(app.commands().as_slice(), [(_, Command::Steer(_, text, ..))] if text == "follow up")
    );
    assert!(app.sessions[i].queue.is_empty() && !app.sessions[i].stopping());
}

#[test]
fn rejected_steer_after_turn_completion_sends_directly_before_ordinary_work() {
    let mut app = Workspace::default();
    let i = started(&mut app, scope(Provider::Codex, "/a"), "thread");
    app.apply(codex(
        "/a",
        "thread",
        "turn/started",
        json!({"turn":{"id":"live"}}),
    ));
    assert!(app.send(i, "later".into()));
    assert!(app.send(i, "selected".into()));
    assert!(app.send_queued_now(i, 1));
    let (steer, Command::Steer(_, text, ..)) = app.commands().pop().unwrap() else {
        panic!()
    };
    assert_eq!(text, "selected");
    app.apply(codex(
        "/a",
        "thread",
        "turn/completed",
        json!({"turn":{"id":"live","status":"completed"}}),
    ));
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Send(..) | Command::Cancel(_))));
    app.apply(Event::Completed(steer, Err("no active turn".into())));
    assert!(
        matches!(app.commands().as_slice(), [(_, Command::Send(_, text, ..))] if text == "selected")
    );
    assert_eq!(app.sessions[i].queue.len(), 1);
    assert_eq!(app.sessions[i].queue[0].text, "later");
    assert_eq!(app.sessions[i].conversation.entries.len(), 2);
    assert!(!presentation::steering(
        &app.sessions[i].conversation.entries,
        1
    ));
}

#[test]
fn stop_during_a_steer_prevents_a_rejected_prompt_from_starting_a_new_turn() {
    let mut app = Workspace::default();
    let i = started(&mut app, scope(Provider::OpenCode, "/a"), "ses_test");
    assert!(app.send_now(i, "urgent".into()));
    let (steer, Command::Steer(..)) = app.commands().pop().unwrap() else {
        panic!()
    };
    app.cancel(i);
    assert!(app.sessions[i].stopping() && app.sessions[i].queue_paused());
    assert!(app.commands().is_empty());
    app.apply(Event::Completed(steer, Err("unsupported".into())));
    let (cancel, Command::Cancel(_)) = app.commands().pop().unwrap() else {
        panic!()
    };
    app.apply(Event::Completed(cancel, Ok(Reply::Done)));
    assert_eq!(app.sessions[i].failed_prompt.as_deref(), Some("urgent"));
    assert!(!app.sessions[i].working() && app.sessions[i].queue.is_empty());
    assert!(matches!(
        app.commands().as_slice(),
        [(_, Command::Resume(_))]
    ));
}

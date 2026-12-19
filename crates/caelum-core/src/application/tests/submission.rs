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
                Ok(Reply::Resumed(summary(sc, "thread"), idle)),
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
            Ok(Reply::Resumed(summary(sc, "thread"), idle)),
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

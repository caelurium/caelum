use super::*;

fn failed(at: u64) -> Event {
    opencode(
        "session.execution.failed",
        json!({
            "sessionID":"session-0", "_created":at,
            "error":{"type":"provider.transport", "status":200,
                "message":"Timed out waiting for response data"}
        }),
    )
}

fn codex(method: &str, mut params: serde_json::Value) -> Event {
    params["threadId"] = "session-1".into();
    Event::Codex(caelum_protocol::CodexEvent {
        project_path: "/project".into(),
        method: method.into(),
        params,
        request_id: None,
    })
}

#[test]
fn codex_turn_failure_is_one_dismissible_notice_with_full_details() {
    let mut app = workspace();
    let error = json!({
        "message": "Model unavailable", "codexErrorInfo": "modelNotFound",
        "additionalDetails": "Choose another model"
    });
    let turn = json!({"id":"a", "status":"failed", "error":error});
    app.apply(codex(
        "error",
        json!({"turnId":"a", "error":error, "willRetry":false}),
    ));
    app.apply(codex("turn/completed", json!({"turn":turn})));
    let session = &mut app.sessions[1];
    assert!(!session.working());
    assert!(session.unread && session.queue_paused());
    assert!(session.error.is_none());
    let c = &mut session.conversation;
    let notice = c.failure.notice().unwrap();
    assert_eq!(notice.message, "Model unavailable");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&notice.details).unwrap(),
        error
    );
    let generation = notice.generation;
    c.failure.dismiss(generation);
    c.history(Provider::Codex, &[turn], false);
    assert!(c.failure.notice().is_none());
    assert!(c.entries.is_empty());
    assert!(app.sessions[0].conversation.failure.notice().is_none());

    app.apply(codex(
        "turn/completed",
        json!({"turn":{"id":"b","error":{"message":"Try later"}}}),
    ));
    let failure = &mut app.sessions[1].conversation.failure;
    failure.dismiss(generation);
    assert_eq!(failure.notice().unwrap().message, "Try later");
    assert!(app.send(1, "Retry".into()));
    assert!(app.sessions[1].conversation.failure.notice().is_none());
}

#[test]
fn codex_failure_settles_output_and_clears_on_retry_or_recovery() {
    for (method, data) in [
        ("turn/started", json!({"turn":{"id":"next"}})),
        ("thread/status/changed", json!({"status":{"type":"active"}})),
        (
            "item/agentMessage/delta",
            json!({"itemId":"new", "delta":"Recovered"}),
        ),
        (
            "turn/completed",
            json!({"turn":{"status":"completed","error":null}}),
        ),
    ] {
        let mut c = Conversation::default();
        c.apply(
            Provider::Codex,
            "item/agentMessage/delta",
            &json!({"itemId":"old","delta":"Partial"}),
        );
        c.apply(
            Provider::Codex,
            "turn/completed",
            &json!({
                "turn":{"id":"first", "status":"failed", "error":{"codexErrorInfo":"badRequest"}}
            }),
        );
        assert!(!c.working());
        assert_eq!(c.entries.len(), 1);
        assert!(c.entries[0].complete());
        assert_eq!(c.entries[0].text, "Partial");
        c.apply(
            Provider::Codex,
            "thread/status/changed",
            &json!({"status":{"type":"idle"}}),
        );
        assert_eq!(
            c.failure.notice().unwrap().message,
            "The provider could not finish this response."
        );
        c.apply(Provider::Codex, method, &data);
        assert!(c.failure.notice().is_none(), "{method}");
        assert!(c.entries.iter().all(|e| e.kind() != EntryKind::Status));
    }
}

#[test]
fn codex_retry_does_not_leave_a_session_error_or_accept_a_stale_failure() {
    let mut app = workspace();
    app.apply(codex(
        "turn/started",
        json!({"turn":{"id":"new"}, "_created":200}),
    ));
    app.apply(codex(
        "error",
        json!({"turnId":"new", "willRetry":true, "error":{"message":"Reconnecting"}}),
    ));
    app.apply(codex(
        "error",
        json!({"turnId":"old", "willRetry":false, "error":{"message":"Previous failure"}}),
    ));
    app.apply(codex(
        "turn/completed",
        json!({"turn":{"id":"old", "status":"failed", "error":{"message":"Previous failure"}}}),
    ));
    app.apply(codex(
        "turn/completed",
        json!({"_created":100, "turn":{"status":"failed", "error":{"message":"Late failure"}}}),
    ));
    let session = &app.sessions[1];
    assert!(session.working());
    assert!(!session.queue_paused());
    assert!(session.error.is_none());
    assert!(session.conversation.failure.notice().is_none());
}

#[test]
fn provider_failures_are_scoped_notices_and_clear_on_new_submission() {
    let mut app = workspace();
    let other = app.new_session(Scope {
        project: "/other".into(),
        provider: Provider::OpenCode,
    });
    app.sessions[other].remote_id = Some("session-0".into());
    app.sessions[0].draft = "Keep this draft".into();
    app.apply(failed(100));
    let session = &app.sessions[0];
    let notice = session.conversation.failure.notice().unwrap();
    assert_eq!(notice.message, "Timed out waiting for response data");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&notice.details).unwrap()["type"],
        "provider.transport"
    );
    assert!(session.conversation.entries.is_empty());
    assert!(session.unread);
    assert!(session.queue_paused());
    assert_eq!(session.draft, "Keep this draft");
    assert!(app.sessions[1].conversation.failure.notice().is_none());
    assert!(app.sessions[other].conversation.failure.notice().is_none());
    assert!(app.send(0, "Try again".into()));
    assert!(app.sessions[0].conversation.failure.notice().is_none());
    assert!(app.sessions[0].working());
    app.sessions[0].queue_state = QueueState::Active;
    app.apply(failed(150));
    assert!(app.sessions[0].conversation.failure.notice().is_none());
    assert!(!app.sessions[0].queue_paused());
    assert!(app.sessions[0].working());
}

#[test]
fn dismissal_recovery_and_late_events_cannot_replace_a_newer_failure_or_turn() {
    let mut app = workspace();
    app.apply(failed(100));
    let old = app.sessions[0]
        .conversation
        .failure
        .notice()
        .unwrap()
        .generation;
    app.apply(failed(200));
    let failure = &mut app.sessions[0].conversation.failure;
    failure.dismiss(old);
    let current = failure.notice().unwrap().generation;
    failure.dismiss(current);
    failure.history(
        &[
            json!({"type":"idle","outcome":"failed","time":{"created":200},
        "error":{"message":"Timed out waiting for response data"}}),
        ],
        false,
    );
    assert!(failure.notice().is_none());
    app.apply(failed(300));
    app.apply(opencode(
        "session.execution.started",
        json!({"sessionID":"session-0", "_created":400}),
    ));
    app.sessions[0].queue_state = QueueState::Active;
    app.apply(failed(350));
    assert!(app.sessions[0].conversation.failure.notice().is_none());
    assert!(app.sessions[0].working());
    assert!(!app.sessions[0].queue_paused());
    for (index, method) in [
        "session.retry.scheduled",
        "session.text.delta",
        "session.execution.succeeded",
    ]
    .into_iter()
    .enumerate()
    {
        app.sessions[0].invalidate_history();
        let at = 500 + index as u64 * 200;
        app.apply(failed(at));
        assert!(app.sessions[0].conversation.failure.notice().is_some());
        app.apply(opencode(
            method,
            json!({"sessionID":"session-0", "_created":at+100,
            "assistantMessageID":"reply", "delta":"Recovered"}),
        ));
        assert!(
            app.sessions[0].conversation.failure.notice().is_none(),
            "{method}"
        );
    }
    assert!(app.sessions[0]
        .conversation
        .entries
        .iter()
        .all(|e| e.kind() != EntryKind::Status));
}

#[test]
fn unsupported_capability_has_recovery_guidance_and_copyable_provider_details() {
    let mut app = workspace();
    app.apply(opencode("session.execution.failed", json!({
        "sessionID":"session-0", "error":{
            "type":"provider.invalid-request", "message":"Unsupported feature",
            "response":{"body":json!({"error":{"code":"subscription_sharing_unsupported_capability",
                "param":"input"},"status":400}).to_string()}
        }
    })));
    let notice = app.sessions[0].conversation.failure.notice().unwrap();
    assert!(notice
        .message
        .contains("model and effort selected before sending"));
    assert!(!notice.message.contains("response"));
    assert!(notice
        .details
        .contains("subscription_sharing_unsupported_capability"));
    app.apply(opencode(
        "session.execution.failed",
        json!({"sessionID":"session-0",
        "error":{"type":"provider.unknown","response":{"body":"<html>Bad gateway</html>"}}}),
    ));
    assert_eq!(
        app.sessions[0]
            .conversation
            .failure
            .notice()
            .unwrap()
            .message,
        "The provider could not finish this response."
    );
}

#[test]
fn current_history_restores_failures_but_an_obsolete_refresh_cannot_resurrect_them() {
    use caelum_protocol::SessionHistoryPage;
    let mut app = workspace();
    app.sessions[0].invalidate_history();
    let page = || {
        Reply::History(SessionHistoryPage {
            data: vec![
                json!({"id":"idle", "type":"idle", "outcome":"failed", "time":{"created":300},
            "error":{"message":"Timed out waiting for response data"}}),
            ],
            is_working: Some(false),
            next_cursor: None,
            model: None,
            effort: None,
            agent: None,
        })
    };
    let history = |app: &mut Workspace| {
        app.refresh(0);
        let (request, _) = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Resume(_)))
            .unwrap();
        let key = app.sessions[0].key().unwrap();
        app.apply(Event::Completed(
            request,
            Ok(Reply::Session(Summary {
                key,
                title: "Example".into(),
                updated_at: None,
                working: false,
                parent_id: None,
                options: Options::default(),
            })),
        ));
        app.commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::History(..)))
            .unwrap()
            .0
    };
    let request = history(&mut app);
    app.apply(Event::Completed(request, Ok(page())));
    assert!(app.sessions[0].queue_paused());
    let generation = app.sessions[0]
        .conversation
        .failure
        .notice()
        .unwrap()
        .generation;
    app.sessions[0].conversation.failure.dismiss(generation);
    let request = history(&mut app);
    app.apply(Event::Completed(request, Ok(page())));
    assert!(app.sessions[0].conversation.failure.notice().is_none());
    let request = history(&mut app);
    app.apply(opencode(
        "session.execution.started",
        json!({"sessionID":"session-0", "_created":400}),
    ));
    app.apply(Event::Completed(request, Ok(page())));
    assert!(app.sessions[0].conversation.failure.notice().is_none());
    assert!(app.sessions[0].working());
}

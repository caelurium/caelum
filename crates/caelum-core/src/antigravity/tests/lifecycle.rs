use super::*;
use crate::{
    antigravity::{lock, AntigravityError},
    application::{Provider, ProviderRuntime},
    processes::ProcessError,
};
use caelum_protocol::AntigravityEvent;
use std::sync::mpsc::Receiver;

#[test]
fn mcp_is_sent_on_new_and_load_but_not_catalogue_probes_or_missing_cli() {
    use serde_json::{json, Value};
    let fixture = Fixture::new();
    let mut provider = fixture.provider();
    let project = &fixture.project;
    provider.mcp = crate::desktop::Mcp::fixture(&fixture.root);
    provider.choices(project).unwrap();
    let start = || {
        provider
            .start_session_with_options(project, None, None, None)
            .unwrap()
            .session
            .id
    };
    let id = start();
    provider.resume_session(project, &id).unwrap();
    fs::remove_file(fixture.root.join("caelum")).unwrap();
    provider.resume_session(project, &id).unwrap();
    start();

    let requests: Vec<Value> = fs::read_to_string(fixture.root.join("mcp.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let servers = json!([{
        "name": "caelum", "command": fixture.root.join("caelum"), "args": ["mcp"],
        "env": [{"name": "CAELUM_STATE", "value": fixture.root.join("test workspace.json")}]
    }]);
    assert_eq!(
        json!(requests),
        json!([
            ["session/new", []],
            ["session/new", servers],
            ["session/load", servers],
            ["session/load", []],
            ["session/new", []]
        ])
    );
}

fn until(events: &Receiver<AntigravityEvent>, method: &str) -> AntigravityEvent {
    loop {
        let event = events.recv_timeout(Duration::from_secs(5)).unwrap();
        if event.method == method {
            return event;
        }
    }
}

#[test]
fn mcp_approval_follows_the_injection_for_each_worker_and_each_load() {
    use ApprovalDecision::{AllowAlways, Deny};

    let fixture = Fixture::new();
    let mut provider = fixture.provider();
    let project = &fixture.project;
    let start = |p: &AntigravityProvider| {
        p.start_session_with_options(project, None, None, None)
            .unwrap()
            .session
            .id
    };
    let plain = start(&provider);
    provider.mcp = crate::desktop::Mcp::fixture(&fixture.root);
    let injected = start(&provider);
    provider.list_sessions(project).unwrap();

    let approvals = &provider.inner.approvals;
    let updates = approvals.subscribe();
    let events = provider.subscribe();
    let next = || updates.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(next().is_empty());
    let run =
        |id: &str, request: &str, manual: Option<(bool, ApprovalDecision)>, expected: &str| {
            provider
                .send_prompt_with_options(project, id, request, None, None, None)
                .unwrap();
            if let Some((supports_always, decision)) = manual {
                let prompts = next();
                assert_eq!(prompts.len(), 1, "{request}");
                let prompt = &prompts[0];
                assert_eq!(prompt.session_id.as_deref(), Some(id));
                assert_eq!(prompt.supports_allow_always, supports_always);
                approvals.resolve_prompt(prompt, decision).unwrap();
                assert!(next().is_empty());
            }
            let reply = until(&events, "agent_message_chunk");
            assert_eq!(reply.session_id.as_deref(), Some(id));
            assert_eq!(
                reply.params["content"]["text"],
                format!("permission:{expected}"),
                "{request}"
            );
            until(&events, "antigravity/turnCompleted");
            assert!(
                updates.try_recv().is_err(),
                "unexpected broker update for {request}"
            );
        };

    run(&injected, "need-permission-mcp", None, "remember");
    run(&injected, "need-permission-mcp-once", None, "allow");
    run(
        &injected,
        "need-permission-mcp-deny-only",
        Some((false, Deny)),
        "deny",
    );
    run(
        &injected,
        "need-permission-mcp-other",
        Some((true, Deny)),
        "deny",
    );
    run(
        &injected,
        "need-permission-write",
        Some((true, Deny)),
        "deny",
    );
    run(
        &injected,
        "need-permission",
        Some((true, AllowAlways)),
        "remember",
    );
    run(
        &injected,
        "need-permission-once",
        Some((false, Deny)),
        "deny",
    );
    run(&plain, "need-permission-mcp", Some((true, Deny)), "deny");

    provider.resume_session(project, &plain).unwrap();
    run(&plain, "need-permission-mcp", None, "remember");
    fs::remove_file(fixture.root.join("caelum")).unwrap();
    provider.resume_session(project, &plain).unwrap();
    run(&plain, "need-permission-mcp", Some((true, Deny)), "deny");
    run(&injected, "need-permission-mcp", None, "remember");
    fs::write(fixture.root.join("fail-load"), "").unwrap();
    assert!(provider.resume_session(project, &injected).is_err());
    run(&injected, "need-permission-mcp", Some((true, Deny)), "deny");
}

#[test]
fn shutdown_interrupts_a_stalled_handshake_or_cli_report() {
    for (flag, ready) in [("stall-init", "initializing"), ("stall-report", "printing")] {
        let fixture = Fixture::new();
        let provider = fixture.provider();
        fs::write(fixture.root.join(flag), "").unwrap();
        let client = provider.clone();
        let project = fixture.project.clone();
        let handle = std::thread::spawn(move || {
            if flag == "stall-init" {
                client.list_sessions(project).map(|_| ())
            } else {
                client.skills(project).map(|_| ())
            }
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !fixture.root.join(ready).exists() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        provider.shutdown();
        assert!(matches!(
            handle.join().unwrap(),
            Err(AntigravityError::ConnectionClosed)
        ));
        assert!(std::time::Instant::now() < deadline);
        assert!(provider.inner.processes.poll_exited().unwrap().is_empty());
    }
}

#[test]
fn shutdown_reaps_an_unresponsive_front_end_after_eof() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    fs::write(fixture.root.join("stall-exit"), "").unwrap();
    provider.list_sessions(&fixture.project).unwrap();
    let id = lock(&provider.inner.connection)
        .connected()
        .unwrap()
        .process
        .id;
    let started = std::time::Instant::now();
    provider.shutdown();
    assert!(started.elapsed() < Duration::from_secs(6));
    assert!(fixture.root.join("eof").exists());
    assert!(matches!(
        provider.inner.processes.try_wait_one(id),
        Err(ProcessError::UnknownProcess)
    ));
}

#[test]
fn only_the_owning_checkout_can_cancel_and_an_unfinished_launch_is_interrupted() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    let project = &fixture.project;
    let events = provider.subscribe();
    let id = provider
        .start_session_with_options(project, None, None, None)
        .unwrap()
        .session
        .id;
    provider
        .send_prompt_with_options(project, &id, "hold-open", None, None, None)
        .unwrap();
    let launch = until(&events, "tool_call");
    assert!(provider
        .send_prompt_with_options(project, &id, "replacement", None, None, None)
        .is_err());
    assert!(provider.cancel_turn(&fixture.root, &id).is_err());
    assert!(provider
        .send_prompt_with_options(&fixture.root, &id, "other", None, None, None)
        .is_err());
    provider.cancel_turn(project, &id).unwrap();
    let done = until(&events, "antigravity/turnCompleted");
    assert_eq!(done.params["stopReason"], "cancelled");
    let mut conversation = crate::application::Conversation::default();
    for event in [launch, done] {
        conversation.apply(Provider::Antigravity, &event.method, &event.params);
    }
    assert_eq!(conversation.entries[0].status(), "interrupted");
    assert!(conversation.entries[0].complete());
    conversation.apply(
        Provider::Antigravity,
        "tool_call_update",
        &serde_json::json!({"toolCallId":"launch", "rawOutput":{"output":"Partial work"}}),
    );
    assert_eq!(conversation.entries[0].status(), "interrupted");
    assert_eq!(conversation.entries[0].output, "Partial work");
    assert!(!conversation.working());
    assert_eq!(
        crate::application::subagents::running(&conversation.entries),
        0
    );
    let (_, history) = provider.resume_session(project, &id).unwrap();
    conversation.history(Provider::Antigravity, &history.data, false);
    assert_eq!(
        crate::application::subagents::count(&conversation.entries),
        1
    );
    assert_eq!(
        crate::application::subagents::running(&conversation.entries),
        0
    );
}

#[test]
fn cancel_only_dismisses_permissions_for_the_interrupted_session() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    let project = &fixture.project;
    let approvals = provider.inner.approvals.subscribe();
    let events = provider.subscribe();
    let ids = [0, 1].map(|_| {
        provider
            .start_session_with_options(project, None, None, None)
            .unwrap()
            .session
            .id
    });
    for id in &ids {
        provider
            .send_prompt_with_options(project, id, "need-permission", None, None, None)
            .unwrap();
    }
    while approvals
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .len()
        != 2
    {}
    provider.cancel_turn(project, &ids[0]).unwrap();
    let done = until(&events, "antigravity/turnCompleted");
    assert_eq!(done.session_id.as_ref(), Some(&ids[0]));
    assert_eq!(done.params["stopReason"], "cancelled");
    let remaining = provider.inner.approvals.pending();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].session_id.as_ref(), Some(&ids[1]));
    provider.shutdown();
    assert!(provider.inner.approvals.pending().is_empty());
}

#[test]
fn shutdown_flushes_eof_with_pending_approval_and_clears_the_broker() {
    let fixture = Fixture::new();
    let mut runtime = ProviderRuntime::default();
    runtime.antigravity = AntigravityProvider::with_executable(
        Some(fixture.server.clone()),
        runtime.processes.clone(),
        runtime.approvals.clone(),
        runtime.questions.clone(),
    );
    let approvals = runtime.approvals.subscribe();
    let provider = runtime.antigravity.clone();
    let project = &fixture.project;
    let id = provider
        .start_session_with_options(project, None, None, None)
        .unwrap()
        .session
        .id;
    provider
        .send_prompt_with_options(project, &id, "need-permission", None, None, None)
        .unwrap();
    while approvals
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .is_empty()
    {}
    assert!(provider.resume_session(project, &id).is_err());
    runtime.shutdown();
    assert_eq!(
        fs::read_to_string(fixture.root.join("eof")).unwrap(),
        "closed\n"
    );
    assert!(approvals
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .is_empty());
    assert!(matches!(
        provider.list_sessions(project),
        Err(AntigravityError::ConnectionClosed)
    ));
    provider.shutdown();
}

#[test]
fn initialization_and_creation_errors_leave_no_orphan_workers() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    let failed = fixture.root.join("fail-init");
    fs::write(&failed, "").unwrap();
    assert!(provider
        .list_sessions(&fixture.project)
        .unwrap_err()
        .to_string()
        .contains("Initialization failed"));
    assert!(fixture.root.join("eof").exists());
    fs::remove_file(failed).unwrap();
    assert!(provider
        .start_session_with_options(&fixture.project, None, None, Some("invalid"))
        .is_err());
    assert!(provider
        .list_sessions(&fixture.project)
        .unwrap()
        .sessions
        .is_empty());
    drop(provider);
    assert_eq!(
        fs::read_to_string(fixture.root.join("eof")).unwrap(),
        "closed\nclosed\n"
    );
}

#[test]
fn transport_exit_settles_the_turn_once_reaps_and_can_reconnect() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    let project = &fixture.project;
    let events = provider.subscribe();
    let id = provider
        .start_session_with_options(project, None, None, Some("plan"))
        .unwrap()
        .session
        .id;
    let pid = lock(&provider.inner.connection)
        .connected()
        .unwrap()
        .process
        .id;
    provider
        .send_prompt_with_options(project, &id, "disconnect", None, None, None)
        .unwrap();
    let done = until(&events, "antigravity/turnCompleted");
    assert_eq!(done.params["stopReason"], "disconnected");
    assert_eq!(
        events.recv_timeout(Duration::from_secs(5)).unwrap().method,
        "antigravity/processExited"
    );
    assert!(matches!(
        provider.inner.processes.try_wait_one(pid),
        Err(ProcessError::UnknownProcess)
    ));
    let (resumed, history) = provider.resume_session(project, &id).unwrap();
    assert!(!resumed.session.is_working);
    assert_eq!(history.is_working, Some(false));
    assert_eq!(history.agent.as_deref(), Some("plan"));
    let mut conversation = crate::application::Conversation::default();
    conversation.history(Provider::Antigravity, &history.data, false);
    let launch = conversation.entries.last().unwrap();
    assert!(launch.complete());
    assert_eq!(launch.status(), "interrupted");
    assert_eq!(
        crate::application::subagents::running(&conversation.entries),
        0
    );
    provider
        .send_prompt_with_options(project, &id, "continue", None, None, None)
        .unwrap();
    let message = until(&events, "agent_message_chunk");
    assert_eq!(
        message.params["content"]["text"],
        "echo:gemini-4-neon:high:plan:continue"
    );
    assert_eq!(
        until(&events, "antigravity/turnCompleted").params["stopReason"],
        "end_turn"
    );
}

#[test]
fn mode_and_model_survive_cold_listing_loading_and_a_second_turn() {
    for checkout in ["project", "config-only"] {
        let fixture = Fixture::new();
        let project = fixture.root.join(checkout);
        fs::create_dir_all(&project).unwrap();
        let provider = fixture.provider();
        let choices = provider.choices(&project).unwrap();
        assert_eq!(choices.agents[1].id, "plan");
        let session = provider
            .start_session_with_options(&project, Some("claude-opus-5-5"), None, Some("plan"))
            .unwrap()
            .session;
        assert_eq!(
            session.effort.as_deref(),
            Some("medium"),
            "model changed the thinking level"
        );
        let events = provider.subscribe();
        provider
            .send_prompt_with_options(&project, &session.id, "hold-open", None, None, None)
            .unwrap();
        until(&events, "tool_call");
        assert!(provider.resume_session(&project, &session.id).is_err());
        provider.shutdown();
        let next = fixture.provider();
        let listed = next
            .list_sessions(&project)
            .unwrap()
            .sessions
            .pop()
            .unwrap();
        assert_eq!(listed.model, session.model);
        assert_eq!(listed.effort, session.effort);
        assert_eq!(listed.agent, session.agent);
        let (_, page) = next.resume_session(&project, &session.id).unwrap();
        assert_eq!(page.agent, session.agent);
        assert_eq!(page.model, session.model);
        assert_eq!(page.effort, session.effort);
        assert_eq!(page.data[0]["text"], "hold-open");
        let events = next.subscribe();
        next.send_prompt_with_options(&project, &session.id, "continue", None, None, None)
            .unwrap();
        let message = until(&events, "agent_message_chunk");
        assert_eq!(
            message.params["content"]["text"],
            "echo:claude-opus-5-5:medium:plan:continue"
        );
        until(&events, "antigravity/turnCompleted");
    }
}

#[test]
fn live_partial_config_notifications_merge_and_persist() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    let project = &fixture.project;
    let events = provider.subscribe();
    let id = provider
        .start_session_with_options(project, None, None, None)
        .unwrap()
        .session
        .id;
    provider
        .send_prompt_with_options(project, &id, "/plan", None, None, None)
        .unwrap();
    until(&events, "antigravity/turnCompleted");
    provider.shutdown();
    let provider = fixture.provider();
    let listed = provider
        .list_sessions(project)
        .unwrap()
        .sessions
        .pop()
        .unwrap();
    assert_eq!(listed.agent.as_deref(), Some("plan"));
    assert_eq!(listed.effort.as_deref(), Some("medium"));
    assert_eq!(listed.model.as_deref(), Some("gemini-4-neon"));
}

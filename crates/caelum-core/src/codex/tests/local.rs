use super::*;
use rustix::process::{getpgid, test_kill_process, Pid};
use std::os::unix::fs::PermissionsExt;

struct Fixture {
    servers: Arc<local::TestServers>,
    directory: TestDirectory,
    project: PathBuf,
    executable: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = TestDirectory::new();
        Self {
            servers: Arc::default(),
            project: directory.project().canonicalize().unwrap(),
            executable: directory.fake_codex(true),
            directory,
        }
    }

    fn provider(&self) -> CodexProvider {
        let mut provider = CodexProvider::with_executable(
            Arc::new(ProcessRegistry::default()),
            ApprovalBroker::default(),
            QuestionBroker::default(),
            &self.executable,
        );
        Arc::get_mut(&mut provider.inner).unwrap().servers = self.servers.clone();
        provider
    }

    fn launches(&self) -> Vec<i32> {
        fs::read_to_string(self.directory.0.join("launches"))
            .unwrap()
            .lines()
            .map(|line| line.parse().unwrap())
            .collect()
    }
}

fn state(provider: &CodexProvider) -> Value {
    let path = provider.server_path().unwrap();
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn next(events: &Receiver<CodexEvent>, method: &str) -> CodexEvent {
    loop {
        let event = events.recv_timeout(Duration::from_secs(3)).unwrap();
        if event.method == method {
            return event;
        }
    }
}

#[test]
fn mcp_overrides_only_the_missing_server_on_start_resume_and_fork() {
    let fixture = Fixture::new();
    let root = &fixture.project;
    let mut provider = fixture.provider();
    fs::write(root.join("record-mcp"), "").unwrap();
    provider.start_session(root).unwrap();
    provider.mcp = crate::desktop::Mcp::fixture(root);
    provider.start_session(root).unwrap();
    let servers = root.join("mcp-servers.json");
    fs::write(
        &servers,
        r#"{"other":{"command":"custom","env":{"KEY":"private"}}}"#,
    )
    .unwrap();
    provider.start_session(root).unwrap();
    provider.resume_session(root, "thread-existing").unwrap();
    provider
        .fork_session(root.to_str().unwrap(), "thread-existing", "turn-a", false)
        .unwrap();

    fs::write(
        &servers,
        r#"{"caelum":{"command":"custom","enabled":false}}"#,
    )
    .unwrap();
    provider.start_session(root).unwrap();
    fs::write(&servers, "[]").unwrap();
    provider.resume_session(root, "thread-existing").unwrap();
    fs::remove_file(&servers).unwrap();
    fs::write(root.join("config-unavailable"), "").unwrap();
    provider.start_session(root).unwrap();
    fs::remove_file(root.join("config-unavailable")).unwrap();
    fs::remove_file(root.join("caelum")).unwrap();
    provider.start_session(root).unwrap();

    let requests: Vec<Value> = fs::read_to_string(root.join("mcp.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let config = json!({"mcp_servers.caelum": {
        "command": root.join("caelum"), "args": ["mcp"],
        "env": {"CAELUM_STATE": root.join("test workspace.json")}
    }});
    assert_eq!(
        json!(requests),
        json!([
            ["thread/start", null],
            ["thread/start", config],
            ["thread/start", config],
            ["thread/resume", config],
            ["thread/fork", config],
            ["thread/start", null],
            ["thread/resume", null],
            ["thread/start", null],
            ["thread/start", null]
        ])
    );
}

#[test]
fn a_detached_turn_rejoins_with_live_items_history_and_no_second_start() {
    let fixture = Fixture::new();
    let path = &fixture.project;
    let first = fixture.provider();
    let thread = first.start_session(path).unwrap().thread.id;
    first.send_prompt(path, &thread, "persistent").unwrap();
    let original = state(&first);
    let pid = Pid::from_raw(original["pid"].as_i64().unwrap() as i32).unwrap();
    assert_eq!(getpgid(Some(pid)).unwrap(), pid);
    drop(first);
    test_kill_process(pid).expect("dropping a provider left the server running");

    let second = fixture.provider();
    assert!(second.ensure_checkout_idle(path).is_err());
    fs::write(fixture.directory.0.join("reject-next-initialize"), "").unwrap();
    let events = second.subscribe();
    let list = second.list_sessions(path).unwrap();
    assert!(list.threads.iter().any(|t| t.id == thread && t.is_working));
    assert_eq!(state(&second), original);
    let status = next(&events, "thread/status/changed");
    assert_eq!(status.params["status"]["type"], "active");
    let replay = next(&events, "item/started");
    assert_eq!(replay.params["threadId"], thread);
    assert_eq!(replay.params["item"]["text"], "before");
    let turn = replay.params["turnId"].as_str().unwrap();
    second
        .steer_prompt(path, &thread, turn, "Adjust course", &[])
        .unwrap();
    let echo = next(&events, "item/completed");
    assert_eq!(echo.params["threadId"], thread);
    assert_eq!(echo.params["turnId"], turn);
    assert_eq!(echo.params["item"]["content"][0]["text"], "Adjust course");
    fs::write(path.join("finish-turn"), "").unwrap();
    let page = second.session_history(path, &thread, None).unwrap();
    assert_eq!(page.is_working, Some(true));
    assert_eq!(page.data[0]["id"], "persistent");
    assert_eq!(page.data[0]["items"][0]["text"], "before");
    assert_eq!(
        next(&events, "item/agentMessage/delta").params["delta"],
        " after"
    );
    let completed = next(&events, "turn/completed");
    assert_eq!(completed.params["threadId"], thread);
    assert_eq!(completed.params["turn"]["id"], "persistent");
    second.ensure_checkout_idle(path).unwrap();
    assert_eq!(
        fs::read_to_string(path.join("turns")).unwrap(),
        format!("{thread}\n")
    );
    assert_eq!(fixture.launches(), [pid.as_raw_nonzero().get()]);
    second.shutdown();
    test_kill_process(pid).unwrap();
    drop(second);
    drop(fixture);
    assert!(test_kill_process(pid).is_err(), "test server leaked");
}

#[test]
fn detached_subagents_rejoin_without_becoming_sidebar_roots() {
    let fixture = Fixture::new();
    let path = &fixture.project;
    fs::write(path.join("subagents"), "").unwrap();
    fixture.provider().list_sessions(path).unwrap();

    let rejoined = || {
        let provider = fixture.provider();
        let events = provider.subscribe();
        let roots = provider.list_sessions(path).unwrap().threads;
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].id, "thread-existing");
        events
            .try_iter()
            .map(|event| {
                assert_eq!(event.method, "thread/status/changed");
                event.params["threadId"].clone()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(rejoined(), ["thread-worker", "thread-unindexed"]);
    fs::write(fixture.directory.0.join("incomplete-snapshot"), "").unwrap();
    assert_eq!(rejoined(), ["thread-worker"]);
    assert_eq!(fixture.launches().len(), 1);
}

#[test]
fn a_broken_socket_rebinds_the_same_approval_to_the_new_client() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    let path = &fixture.project;
    let events = provider.subscribe();
    provider
        .send_prompt(path, "thread-existing", "request-approval")
        .unwrap();
    let old = provider.inner.approvals.pending().pop().unwrap();
    fs::write(path.join("disconnect-after-list"), "").unwrap();
    provider.list_sessions(path).unwrap();
    next(&events, "codex/processExited");
    assert!(provider.inner.approvals.pending().is_empty());
    provider.list_sessions(path).unwrap();
    let replay = provider.inner.approvals.pending().pop().unwrap();
    assert!(provider
        .inner
        .approvals
        .resolve_prompt(&old, ApprovalDecision::AllowOnce)
        .is_err());
    provider
        .inner
        .approvals
        .resolve_prompt(&replay, ApprovalDecision::Deny)
        .unwrap();
    assert_eq!(
        next(&events, "test/approvalResolved").params["decision"],
        "decline"
    );
    assert_eq!(fixture.launches().len(), 1);
}

#[test]
fn concurrent_providers_share_one_listener_but_not_checkout_events_or_permissions() {
    let fixture = Fixture::new();
    let other = fixture.directory.0.join("other");
    fs::create_dir(&other).unwrap();
    let first = fixture.provider();
    let second = fixture.provider();
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            start.wait();
            first.list_sessions(&fixture.project).unwrap();
        });
        start.wait();
        second.list_sessions(&other).unwrap();
    });
    assert_eq!(fixture.launches().len(), 1);
    assert_eq!(state(&first), state(&second));
    first
        .send_prompt(&fixture.project, "thread-existing", "request-approval")
        .unwrap();
    assert_eq!(first.inner.approvals.pending().len(), 1);
    fs::write(other.join("foreign"), "").unwrap();
    let events = second.subscribe();
    second.release_checkout(&other.canonicalize().unwrap());
    assert!(second.list_sessions(&other).unwrap().threads.is_empty());
    assert!(matches!(
        second.resume_session(&other, "thread-existing"),
        Err(CodexError::ThreadNotInProject)
    ));
    assert!(events.try_recv().is_err());
    assert!(second.inner.approvals.pending().is_empty());
    assert_eq!(
        second.start_session(&other).unwrap().thread.id,
        "thread-other"
    );
    assert_eq!(fixture.launches().len(), 1);
}

#[test]
fn pending_requests_are_replayed_to_fresh_callbacks_after_shutdown() {
    let fixture = Fixture::new();
    let path = &fixture.project;
    let first = fixture.provider();
    let tid = first.start_session(path).unwrap().thread.id;
    first
        .send_prompt(path, "thread-existing", "request-approval")
        .unwrap();
    first.send_prompt(path, &tid, "request-question").unwrap();
    let old = first.inner.approvals.pending().pop().unwrap();
    assert_eq!(first.inner.questions.pending().len(), 2);
    first.shutdown();
    assert!(first.inner.approvals.pending().is_empty());
    assert!(first.inner.questions.pending().is_empty());
    first.inner.approvals.shutdown();

    let second = fixture.provider();
    let events = second.subscribe();
    second.list_sessions(path).unwrap();
    let prompt = second.inner.approvals.pending().pop().unwrap();
    assert_eq!(prompt.request_id, old.request_id);
    assert_ne!(prompt.attempt, old.attempt);
    second
        .inner
        .approvals
        .resolve_prompt(&prompt, ApprovalDecision::AllowOnce)
        .unwrap();
    assert_eq!(
        next(&events, "test/approvalResolved").params["decision"],
        "accept"
    );
    assert_eq!(second.inner.questions.pending().len(), 2);
    second
        .inner
        .questions
        .resolve(PROVIDER_NAME, path.to_str().unwrap(), &tid, "41", None)
        .unwrap();
    assert_eq!(next(&events, "test/questionResolved").params["id"], 41);
    second.cancel_turn(path, &tid).unwrap();
    assert!(second.inner.questions.pending().is_empty());
    assert_eq!(fixture.launches().len(), 1);
}

#[test]
fn timed_out_start_retires_the_socket_before_a_waiting_start_and_rejoins_other_turns() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    let path = &fixture.project;
    provider
        .send_prompt(path, "thread-existing", "persistent")
        .unwrap();
    let first = provider.start_session(path).unwrap().thread.id;
    let connection = provider.connection(&Project::open(path).unwrap()).unwrap();
    let events = provider.subscribe();
    std::thread::scope(|scope| {
        let stalled = scope.spawn(|| {
            connection.request_timeout(
                "turn/start",
                json!({"threadId": first, "input": [{"text":"never-reply"}]}),
                Duration::from_millis(250),
            )
        });
        next(&events, "test/waiting");
        let waiting = connection.request(
            "turn/start",
            json!({
                "threadId":"second", "input":[{"text":"must not send"}]
            }),
        );
        assert!(matches!(
            stalled.join().unwrap(),
            Err(CodexError::RequestTimedOut(_))
        ));
        assert!(matches!(waiting, Err(CodexError::ConnectionClosed)));
    });
    next(&events, "codex/processExited");
    let sent: Value =
        serde_json::from_slice(&fs::read(path.join("turn-request.json")).unwrap()).unwrap();
    assert_eq!(sent["threadId"], first);
    provider.list_sessions(path).unwrap();
    assert_eq!(
        next(&events, "item/started").params["threadId"],
        "thread-existing"
    );
    provider
        .steer_prompt(path, "thread-existing", "persistent", "continue", &[])
        .unwrap();
    assert_eq!(fixture.launches().len(), 1);
}

#[test]
fn stale_pid_and_failed_protocol_handshake_are_replaced() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    let path = &fixture.project;
    let events = provider.subscribe();
    fs::write(path.join("die-after-list"), "").unwrap();
    provider.list_sessions(path).unwrap();
    next(&events, "codex/processExited");
    let dead = state(&provider);
    drop(provider);
    let provider = fixture.provider();
    provider.list_sessions(path).unwrap();
    let replacement = state(&provider);
    assert_ne!(dead["pid"], replacement["pid"]);
    drop(provider);

    fs::write(
        fixture
            .directory
            .0
            .join(format!("reject-{}", replacement["pid"])),
        "",
    )
    .unwrap();
    let provider = fixture.provider();
    provider.list_sessions(path).unwrap();
    assert_ne!(state(&provider)["pid"], replacement["pid"]);
    assert_eq!(fixture.launches().len(), 3);
}

#[test]
fn upgrades_wait_for_active_turns_in_other_checkouts() {
    let fixture = Fixture::new();
    let path = &fixture.project;
    let other = fixture.directory.0.join("other");
    fs::create_dir(&other).unwrap();
    let provider = fixture.provider();
    provider
        .send_prompt(path, "thread-existing", "persistent")
        .unwrap();
    let before = state(&provider);
    drop(provider);
    fs::write(path.join("checkpoint-codex"), "").unwrap();
    let provider = fixture.provider();
    provider.list_sessions(&other).unwrap();
    assert_eq!(state(&provider), before);
    assert!(
        provider
            .resume_session(path, "thread-existing")
            .unwrap()
            .thread
            .is_working
    );
    provider.cancel_turn(path, "thread-existing").unwrap();
    drop(provider);
    let incomplete = fixture.directory.0.join("incomplete-snapshot");
    fs::write(&incomplete, "").unwrap();
    let provider = fixture.provider();
    provider.list_sessions(path).unwrap();
    assert_eq!(state(&provider), before);
    drop(provider);
    fs::remove_file(incomplete).unwrap();
    let provider = fixture.provider();
    provider.list_sessions(path).unwrap();
    let after = state(&provider);
    assert_ne!(before["pid"], after["pid"]);
    assert_ne!(before["executable"], after["executable"]);
    assert_eq!(fixture.launches().len(), 2);
}

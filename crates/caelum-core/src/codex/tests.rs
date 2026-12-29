use super::sessions::file_change_lines;
use super::*;
use caelum_protocol::{ApprovalDecision, LineChanges};
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

#[path = "tests/local.rs"]
mod local_tests;
mod parity;
#[path = "tests/websocket.rs"]
mod websocket_tests;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        loop {
            let path = std::env::temp_dir().join(format!(
                "caelum-codex-test-{}-{}",
                std::process::id(),
                NEXT_DIR.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create test directory: {error}"),
            }
        }
    }

    fn project(&self) -> PathBuf {
        let project = self.0.join("project");
        fs::create_dir_all(&project).expect("create project directory");
        project
    }

    fn fake_codex(&self, authenticated: bool) -> PathBuf {
        let executable = self.0.join("fake-codex");
        let script = format!(
            "#!/usr/bin/env python3\nAUTHENTICATED = {}\n{PYTHON_FAKE_SERVER}",
            if authenticated { "True" } else { "False" }
        );
        crate::test_support::write_executable(&executable, script);
        executable
    }

    fn provider(&self) -> CodexProvider {
        CodexProvider::with_executable(
            Arc::new(ProcessRegistry::default()),
            ApprovalBroker::default(),
            QuestionBroker::default(),
            self.fake_codex(true),
        )
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const PYTHON_FAKE_SERVER: &str = include_str!("tests/fixtures/server.py");

#[test]
fn steering_targets_the_started_turn_and_preserves_multimodal_input() {
    let dir = TestDirectory::new();
    let root = dir.project();
    let provider = dir.provider();
    let events = provider.subscribe();
    let thread = "thread-existing";
    provider.send_prompt(&root, thread, "stay-active").unwrap();
    let started = events.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(started.method, "turn/started");
    let turn = started.params["turn"]["id"].as_str().unwrap();
    assert!(matches!(
        provider.steer_prompt(&root, thread, "stale", "wrong turn", &[]),
        Err(CodexError::Rpc(_))
    ));
    assert!(matches!(
        provider.steer_prompt(&root, "foreign-thread", turn, "wrong checkout", &[]),
        Err(CodexError::ThreadNotInProject)
    ));
    let image =
        crate::application::Attachment::image("café.png".into(), b"\x89PNG\r\n\x1a\n").unwrap();
    let prompt = format!(
        "Use this instead\n\n<caelum-image-context>\n{}\n</caelum-image-context>",
        json!({"version":1,"images":[image]})
    );
    provider
        .steer_prompt(&root, thread, turn, &prompt, &[])
        .unwrap();
    let params: Value =
        serde_json::from_slice(&fs::read(root.join("steer-request.json")).unwrap()).unwrap();
    assert_eq!(
        params,
        json!({
            "threadId":thread, "expectedTurnId":turn,
            "input":[{"type":"text","text":"Use this instead"},{"type":"image","url":image.content}]
        })
    );
    let echo = events.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(echo.method, "item/completed");
    assert_eq!(echo.params["turnId"], turn);
    assert_eq!(echo.params["item"]["content"], params["input"]);
    provider
        .steer_prompt(&root, thread, turn, "One more thing", &[])
        .unwrap();
    provider.shutdown();
}

#[test]
fn codex_subagents_are_scoped_resumable_and_interruptible_but_not_sidebar_roots() {
    let dir = TestDirectory::new();
    let root = dir.project().canonicalize().unwrap();
    fs::write(root.join("subagents"), "").unwrap();
    let provider = dir.provider();
    let events = provider.subscribe();
    let roots = provider.list_sessions(&root).unwrap().threads;
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].id, "thread-existing");
    for id in ["thread-worker", "thread-unindexed"] {
        let history = provider.session_history(&root, id, None).unwrap();
        assert_eq!(history.data[0]["items"][0]["text"], "From the child");
        assert_eq!(history.is_working, Some(true));
        let session = provider.resume_session(&root, id).unwrap();
        assert_eq!(session.thread.id, id);
        assert_eq!(session.model.as_deref(), Some("worker-model"));
        let status = events.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(status.method, "thread/status/changed");
        assert_eq!(status.params["threadId"], id);
        assert_eq!(status.params["status"]["type"], "active");
        if id == "thread-worker" {
            assert!(provider.ensure_checkout_idle(&root).is_err());
        }
        provider.cancel_turn(&root, id).unwrap();
        let event = events.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(event.method, "turn/completed");
        assert_eq!(event.params["threadId"], id);
        assert_eq!(event.params["turn"]["id"], format!("turn-{id}"));
    }
    provider.ensure_checkout_idle(&root).unwrap();
    for id in ["foreign-thread", "wrong-id", "unlisted-root"] {
        assert!(matches!(
            provider.cancel_turn(&root, id),
            Err(CodexError::ThreadNotInProject)
        ));
    }
    provider.shutdown();
}

#[test]
fn bounded_fork_rejects_older_servers_and_revalidates_the_thread_checkout_and_activity() {
    for old in [true, false] {
        let dir = TestDirectory::new();
        let root = dir.project().canonicalize().unwrap();
        if old {
            fs::write(root.join("old-codex"), "").unwrap();
        }
        let provider = dir.provider();
        let fork = |id: &str| provider.fork_session(root.to_str().unwrap(), id, "turn-a", false);
        assert!(fork("foreign-thread").is_err());
        fs::write(root.join("active-thread"), "").unwrap();
        assert!(fork("thread-existing").is_err());
        fs::remove_file(root.join("active-thread")).unwrap();
        assert!(!root.join("fork-request").exists());
        if old {
            assert!(fork("thread-existing").is_err());
            assert!(!root.join("fork-request").exists());
        } else {
            let child = fork("thread-existing").unwrap();
            assert_eq!(child.thread.id, "thread-child");
            assert_eq!(child.model.as_deref(), Some("saved-model"));
        }
    }
}

#[test]
fn session_archiving_is_reversible_scoped_and_keeps_recorded_branch_details() {
    let directory = TestDirectory::new();
    let project_path = directory.project();
    let provider = directory.provider();
    let details = provider
        .session_details(&project_path, "thread-existing")
        .unwrap();
    assert_eq!(details.branch.as_deref(), Some("feature/sidebar"));
    assert!(!details.branch_is_current);
    assert_eq!(
        details.changes,
        Some(LineChanges {
            additions: 4,
            deletions: 1
        })
    );
    fs::write(project_path.join("missing-details"), "").unwrap();
    let details = provider
        .session_details(&project_path, "thread-existing")
        .unwrap();
    assert_eq!(details.branch.as_deref(), Some("feature/sidebar"));
    assert_eq!(details.changes, None);
    assert!(matches!(
        provider.session_details(&project_path, "foreign-thread"),
        Err(CodexError::ThreadNotInProject)
    ));
    for archived in [true, false] {
        assert!(matches!(
            provider.set_session_archived(&project_path, "foreign-thread", archived),
            Err(CodexError::ThreadNotInProject)
        ));
    }
    fs::write(project_path.join("active-thread"), "").unwrap();
    assert!(provider
        .set_session_archived(&project_path, "thread-existing", true)
        .is_err());
    assert_eq!(
        provider.list_sessions(&project_path).unwrap().threads.len(),
        1
    );
    fs::remove_file(project_path.join("active-thread")).unwrap();
    fs::write(project_path.join("archive-error"), "").unwrap();
    assert!(matches!(
        provider.set_session_archived(&project_path, "thread-existing", true),
        Err(CodexError::Rpc(_))
    ));
    fs::remove_file(project_path.join("archive-error")).unwrap();
    provider
        .set_session_archived(&project_path, "thread-existing", true)
        .unwrap();
    assert_eq!(
        provider
            .list_archived_sessions(&project_path)
            .unwrap()
            .threads[0]
            .id,
        "thread-existing"
    );
    assert!(provider
        .list_sessions(&project_path)
        .unwrap()
        .threads
        .is_empty());
    provider
        .set_session_archived(&project_path, "thread-existing", false)
        .unwrap();
    assert_eq!(
        provider.list_sessions(&project_path).unwrap().threads[0].id,
        "thread-existing"
    );
    assert!(matches!(
        provider.delete_session(&project_path, "thread-existing"),
        Err(CodexError::Protocol(message)) if message.contains("only archived")
    ));
    fs::write(project_path.join("active-thread"), "").unwrap();
    assert!(provider
        .delete_session(&project_path, "thread-existing")
        .is_err());
    fs::remove_file(project_path.join("active-thread")).unwrap();
    assert!(matches!(
        provider.delete_session(&project_path, "foreign-thread"),
        Err(CodexError::ThreadNotInProject)
    ));
    provider
        .set_session_archived(&project_path, "thread-existing", true)
        .unwrap();
    fs::write(project_path.join("active-thread"), "").unwrap();
    assert!(provider
        .delete_session(&project_path, "thread-existing")
        .is_err());
    fs::remove_file(project_path.join("active-thread")).unwrap();
    fs::write(project_path.join("delete-error"), "").unwrap();
    assert!(provider
        .delete_session(&project_path, "thread-existing")
        .is_err());
    fs::remove_file(project_path.join("delete-error")).unwrap();
    provider
        .delete_session(&project_path, "thread-existing")
        .unwrap();
    assert!(provider
        .list_sessions(&project_path)
        .unwrap()
        .threads
        .is_empty());
    provider.shutdown();
}

#[test]
fn session_controls_use_owned_id_addressed_operations_and_reject_unsupported_boundaries() {
    for supported in [false, true] {
        let dir = TestDirectory::new();
        let root = dir.project().canonicalize().unwrap();
        if supported {
            fs::write(root.join("checkpoint-codex"), "").unwrap();
        }
        let provider = dir.provider();
        let path = root.to_str().unwrap();
        assert!(provider
            .rename(path, "foreign-thread", "Named café")
            .is_err());
        provider
            .rename(path, "thread-existing", "Named café")
            .unwrap();
        assert!(provider
            .rewind(path, "thread-existing", "turn-a", "stale")
            .is_err());
        assert_eq!(
            provider
                .rewind(path, "thread-existing", "turn-a", "latest")
                .is_ok(),
            supported
        );
        assert_eq!(
            provider
                .fork_session(path, "thread-existing", "turn-a", true)
                .is_ok(),
            supported
        );
        assert_eq!(root.join("fork-request").exists(), supported);
    }
}

#[test]
fn concurrent_prompts_preserve_unscoped_turn_ownership_across_early_completion() {
    let dir = TestDirectory::new();
    let root = dir.project().canonicalize().unwrap();
    let provider = dir.provider();
    let first = provider.start_session(&root).unwrap().thread.id;
    let events = provider.subscribe();
    let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();
    std::thread::scope(|scope| {
        let sending = scope.spawn(|| provider.send_prompt(&root, &first, "wait-for-list"));
        let started = next();
        assert_eq!(started.method, "turn/started");
        assert_eq!(started.params["threadId"], first);
        // The first RPC stays open until the second prompt looks up its thread.
        let busy = provider.ensure_checkout_idle(&root).is_err();
        provider
            .send_prompt(&root, "thread-existing", "second")
            .unwrap();
        sending.join().unwrap().unwrap();
        assert!(busy);
    });
    let completed = next();
    assert_eq!(completed.method, "turn/completed");
    assert_eq!(completed.params["threadId"], first);
    // The fixture reuses the completed turn ID. A late reply must not restore
    // the first owner, even on another submission after both callers return.
    provider.send_prompt(&root, &first, "third").unwrap();
    for owner in ["thread-existing", first.as_str()] {
        for method in ["turn/started", "item/agentMessage/delta", "turn/completed"] {
            let event = next();
            assert_eq!(event.method, method);
            assert_eq!(event.params["threadId"], owner);
        }
    }
    provider.shutdown();
}

#[test]
fn late_turn_events_do_not_consume_another_threads_pending_start() {
    let dir = TestDirectory::new();
    let root = dir.project();
    let provider = dir.provider();
    let first = provider.start_session(&root).unwrap().thread.id;
    let events = provider.subscribe();
    provider
        .send_prompt(&root, &first, "reply-before-start")
        .unwrap();
    provider
        .send_prompt(&root, "thread-existing", "deliver-earlier-turn")
        .unwrap();
    for (method, owner) in [
        ("turn/started", first.as_str()),
        ("turn/completed", first.as_str()),
        ("turn/started", "thread-existing"),
        ("item/agentMessage/delta", "thread-existing"),
        ("turn/completed", "thread-existing"),
    ] {
        let event = events.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(event.method, method);
        assert_eq!(event.params["threadId"], owner);
    }
    provider.shutdown();
}

#[test]
fn checkout_cleanup_rejects_active_turns_and_releases_only_its_connections() {
    let directory = TestDirectory::new();
    let project = Project::open(directory.project()).unwrap();
    let nested = project.path().join("src");
    let other = directory.0.join("project-other");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&other).unwrap();
    let provider = directory.provider();
    for path in [project.path(), &nested, &other] {
        provider.list_sessions(path).unwrap();
    }
    fs::write(nested.join("active-thread"), "").unwrap();
    assert!(provider.ensure_checkout_idle(project.path()).is_err());
    fs::remove_file(nested.join("active-thread")).unwrap();
    let connection = provider.connection(&project).unwrap();
    provider.ensure_checkout_idle(project.path()).unwrap();
    let nested_connection = provider
        .inner
        .lock_connections()
        .as_ref()
        .unwrap()
        .get(&nested)
        .unwrap()
        .stored()
        .unwrap();
    nested_connection.alive.store(false, Ordering::Release);
    provider.ensure_checkout_idle(project.path()).unwrap();
    assert!(Arc::ptr_eq(
        &provider
            .inner
            .lock_connections()
            .as_ref()
            .unwrap()
            .get(&nested)
            .unwrap()
            .stored()
            .unwrap(),
        &nested_connection
    ));
    provider.release_checkout(project.path());
    assert_eq!(provider.inner.lock_connections().as_ref().unwrap().len(), 1);
    for connection in [connection, nested_connection] {
        assert!(!connection.alive.load(Ordering::Acquire));
    }
    provider.list_sessions(&other).unwrap();
    provider.shutdown();
}

#[test]
fn line_counts_handle_patch_headers_context_and_full_file_contents() {
    for (kind, diff, additions, deletions) in [
            ("update", "--- a/file\n+++ b/file\n@@ -1,2 +1,3 @@\n context\n-old\n+++literal\n+\n\\ No newline at end of file\n@@ -9 +10 @@\n-old2\n+new2\n", 3, 2),
            ("add", "first\n\nlast", 3, 0),
            ("delete", "first\nlast\n", 0, 2),
            ("add", "", 0, 0),
            ("update", "Binary files a/file and b/file differ", 0, 0),
        ] {
            assert_eq!(file_change_lines(&json!({ "kind": { "type": kind }, "diff": diff })), LineChanges { additions, deletions });
        }
}

#[test]
fn project_sessions_can_be_listed_started_resumed_and_cancelled() {
    let directory = TestDirectory::new();
    let project_path = directory.project();
    let provider = directory.provider();

    let sessions = provider.list_sessions(&project_path).unwrap();
    assert_eq!(
        sessions.project.path,
        project_path.canonicalize().unwrap().to_string_lossy()
    );
    assert_eq!(sessions.threads[0].id, "thread-existing");
    assert_eq!(sessions.threads[0].updated_at, Some(123));
    let usage = provider.usage_limits(&sessions.project.path).unwrap();
    assert_eq!(usage["rateLimits"]["primary"]["usedPercent"], 35);
    assert!(matches!(
        provider.send_prompt(&project_path, "another-project-thread", "Do work"),
        Err(CodexError::ThreadNotInProject)
    ));

    let created = provider.start_session(&project_path).unwrap();
    assert_eq!(created.thread.id, "thread-new");
    assert_eq!(created.model.as_deref(), Some("default-model"));
    assert_eq!(created.effort.as_deref(), Some("medium"));
    let resumed = provider
        .resume_session(&project_path, "thread-existing")
        .unwrap();
    assert_eq!(resumed.thread.name.as_deref(), Some("Resumed"));
    assert_eq!(resumed.model.as_deref(), Some("saved-model"));
    assert_eq!(resumed.effort.as_deref(), Some("low"));
    let image =
        crate::application::Attachment::image("café.png".into(), b"\x89PNG\r\n\x1a\n").unwrap();
    let prompt = format!(
        "Describe this\n\n<caelum-image-context>\n{}\n</caelum-image-context>",
        json!({"version":1,"images":[image.clone()]})
    );
    provider
        .send_prompt(&project_path, "thread-existing", &prompt)
        .unwrap();
    let body: Value =
        serde_json::from_slice(&fs::read(project_path.join("turn-request.json")).unwrap()).unwrap();
    assert_eq!(body["input"][0]["text"], "Describe this");
    assert_eq!(
        body["input"][1],
        json!({"type":"image","url":image.content})
    );
    let choices = provider.choices(&project_path).unwrap();
    assert_eq!(choices.models[0].id, "test-model");
    assert_eq!(
        choices
            .models
            .iter()
            .map(|m| (m.id.as_str(), m.context_window))
            .collect::<Vec<_>>(),
        [
            ("test-model", Some(200_000)),
            ("snake", Some(64_000)),
            ("max", Some(128_000)),
            ("invalid", None),
            ("missing", None),
            ("configured-model", Some(96_000)),
        ]
    );
    assert_eq!(
        choices.models[0]
            .efforts
            .iter()
            .map(|choice| choice.id.as_str())
            .collect::<Vec<_>>(),
        ["low", "medium", "high"]
    );
    assert_eq!(choices.models[0].default_effort.as_deref(), Some("medium"));
    assert_eq!(choices.default_model.as_deref(), Some("configured-model"));
    let history = provider
        .session_history(&project_path, "thread-existing", None)
        .unwrap();
    assert_eq!(history.data[0]["id"], "turn-a");
    assert_eq!(history.data[1]["items"][0]["aggregatedOutput"], "clean");
    let older = provider
        .session_history(
            &project_path,
            "thread-existing",
            history.next_cursor.as_deref(),
        )
        .unwrap();
    assert_eq!(older.data[0]["items"][0]["content"][0]["text"], "Oldest");
    assert_eq!(older.next_cursor, None);
    assert!(matches!(
        provider.session_history(&project_path, "another-project-thread", None),
        Err(CodexError::ThreadNotInProject)
    ));

    let events = provider.subscribe();
    provider
        .send_prompt(&project_path, "thread-existing", "Say hello")
        .unwrap();
    let streamed = events.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(streamed.method, "turn/started");
    let streamed = events.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(streamed.method, "item/agentMessage/delta");
    assert_eq!(streamed.params["delta"], "Hello from Codex");
    let completed = events.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(completed.method, "turn/completed");
    assert_eq!(completed.params["threadId"], "thread-existing");

    provider
        .cancel_turn(&project_path, "thread-existing")
        .unwrap();
    provider
        .send_prompt(&project_path, "thread-new", "stop-before-history")
        .unwrap();
    provider.cancel_turn(&project_path, "thread-new").unwrap();
    provider
        .send_prompt_with_options(
            &project_path,
            "thread-existing",
            "Use the selected model",
            Some("test-model"),
            Some("high"),
        )
        .unwrap();
    let resumed = provider
        .resume_session(&project_path, "thread-existing")
        .unwrap();
    assert_eq!(resumed.thread.id, "thread-existing");
    assert_eq!(resumed.model.as_deref(), Some("test-model"));
    assert_eq!(resumed.effort.as_deref(), Some("high"));
    provider
        .send_prompt(&project_path, "thread-existing", "Keep this model")
        .unwrap();
    assert_eq!(
        provider
            .resume_session(&project_path, "thread-existing")
            .unwrap()
            .model
            .as_deref(),
        Some("test-model")
    );
    assert_eq!(
        provider
            .resume_session(&project_path, "thread-existing")
            .unwrap()
            .effort
            .as_deref(),
        Some("high")
    );
    provider
        .send_prompt_with_options(
            &project_path,
            "thread-existing",
            "Change only effort",
            None,
            Some("low"),
        )
        .unwrap();
    let resumed = provider
        .resume_session(&project_path, "thread-existing")
        .unwrap();
    assert_eq!(resumed.model.as_deref(), Some("test-model"));
    assert_eq!(resumed.effort.as_deref(), Some("low"));
    assert!(matches!(
        provider.send_prompt(&project_path, "thread-existing", "rpc-error"),
        Err(CodexError::Rpc(message)) if message == "fake request error"
    ));
    provider.shutdown();
}

#[test]
fn raw_listed_models_and_picker_choices_share_ids_but_not_defaults() {
    let directory = TestDirectory::new();
    let project_path = directory.project();
    let provider = directory.provider();
    let project = provider.project(&project_path).unwrap();
    let connection = provider.connection(&project).unwrap();
    let listed = CodexProvider::listed_models(&connection).unwrap();
    let configured = provider.choices(&project_path).unwrap();
    let listed_ids: Vec<_> = listed.models.iter().map(|model| &model.id).collect();
    let configured_ids: Vec<_> = configured.models.iter().map(|model| &model.id).collect();
    assert_eq!(listed_ids, configured_ids);
    assert_eq!(listed.default_model.as_deref(), Some("test-model"));
    assert_eq!(
        configured.default_model.as_deref(),
        Some("configured-model")
    );
    provider.shutdown();
}

#[test]
fn local_websocket_loads_history_over_32_mib_and_stays_open() {
    let directory = TestDirectory::new();
    let project = Project::open(directory.project()).unwrap();
    fs::write(project.path().join("large-history"), "").unwrap();
    let provider = directory.provider();
    let connection = provider.connection(&project).unwrap();

    let page = provider
        .session_history(project.path(), "thread-existing", None)
        .unwrap();
    let text = page.data[0]["items"][0]["text"].as_str().unwrap();
    assert_eq!(text.len(), 33 * 1024 * 1024);

    // Use the original connection so an automatic reconnect cannot hide a failure.
    let limits = connection
        .request("account/rateLimits/read", Value::Null)
        .unwrap();
    assert_eq!(limits["rateLimits"]["primary"]["usedPercent"], 35);
}

#[test]
fn local_websocket_read_failure_reaches_all_pending_requests() {
    let directory = TestDirectory::new();
    let project = Project::open(directory.project()).unwrap();
    let provider = directory.provider();
    let connection = provider.connection(&project).unwrap();
    let events = provider.subscribe();

    std::thread::scope(|scope| {
        let first = scope.spawn(|| connection.request("test/wait", Value::Null));
        let waiting = events.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(waiting.method, "test/waiting");

        let second = connection.request("test/invalidFrame", Value::Null);
        let event = events.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(event.method, "codex/transportError");
        for result in [first.join().unwrap(), second] {
            let CodexError::Transport(message) = result.unwrap_err() else {
                panic!("expected a WebSocket transport error");
            };
            assert!(message.starts_with("Codex WebSocket read failed: "));
            assert_eq!(message, event.params["message"]);
        }
    });
}

#[test]
fn local_websocket_normal_close_reports_connection_closed() {
    let directory = TestDirectory::new();
    let project = Project::open(directory.project()).unwrap();
    let provider = directory.provider();
    let connection = provider.connection(&project).unwrap();
    assert!(matches!(
        connection.request("test/close", Value::Null),
        Err(CodexError::ConnectionClosed)
    ));
}

#[test]
fn a_crashed_app_server_is_reaped_and_restarted_for_the_project() {
    let directory = TestDirectory::new();
    let project_path = directory.project();
    fs::write(project_path.join("die-after-list"), "").unwrap();
    let provider = directory.provider();
    let events = provider.subscribe();

    provider.list_sessions(&project_path).unwrap();
    loop {
        let event = events.recv_timeout(Duration::from_secs(2)).unwrap();
        if event.method == "codex/processExited" {
            break;
        }
    }

    let session = provider.start_session(&project_path).unwrap();
    assert_eq!(session.thread.id, "thread-new");
    provider.shutdown();
}

#[test]
fn command_approval_is_forwarded_and_resolved_over_websocket() {
    let directory = TestDirectory::new();
    let project_path = directory.project();
    let approvals = ApprovalBroker::default();
    let updates = approvals.subscribe();
    let _initial_snapshot = updates.recv_timeout(Duration::from_secs(1)).unwrap();
    let provider = CodexProvider::with_executable(
        Arc::new(ProcessRegistry::default()),
        approvals.clone(),
        QuestionBroker::default(),
        directory.fake_codex(true),
    );
    provider.list_sessions(&project_path).unwrap();
    let events = provider.subscribe();

    provider
        .send_prompt(&project_path, "thread-existing", "request-approval")
        .unwrap();
    let prompts = updates.recv_timeout(Duration::from_secs(2)).unwrap();
    let prompt = prompts.first().expect("Codex approval reaches the broker");
    assert_eq!(prompt.provider, PROVIDER_NAME);
    assert_eq!(
        prompt.project_path,
        project_path.canonicalize().unwrap().to_string_lossy()
    );
    assert_eq!(prompt.session_id.as_deref(), Some("thread-existing"));
    assert!(prompt.description.contains("git status"));
    approvals
        .resolve(
            PROVIDER_NAME,
            &prompt.project_path,
            &prompt.request_id,
            ApprovalDecision::AllowOnce,
        )
        .unwrap();

    let resolved = loop {
        let event = events.recv_timeout(Duration::from_secs(2)).unwrap();
        if event.method == "test/approvalResolved" {
            break event;
        }
    };
    assert_eq!(resolved.params["decision"], "accept");
    provider.shutdown();
}

#[test]
fn missing_installation_and_authentication_have_actionable_errors() {
    let directory = TestDirectory::new();
    let project_path = directory.project();
    let processes = Arc::new(ProcessRegistry::default());
    let approvals = ApprovalBroker::default();

    let missing = CodexProvider::with_executable(
        Arc::clone(&processes),
        approvals.clone(),
        QuestionBroker::default(),
        directory.0.join("missing-codex"),
    );
    assert!(matches!(
        missing.list_sessions(&project_path),
        Err(CodexError::ExecutableNotFound(_))
    ));

    let signed_out = CodexProvider::with_executable(
        processes,
        approvals,
        QuestionBroker::default(),
        directory.fake_codex(false),
    );
    assert!(matches!(
        signed_out.list_sessions(&project_path),
        Err(CodexError::NotAuthenticated)
    ));
}

#[test]
fn questions_round_trip_original_rpc_ids_and_clear_on_resolution_or_interrupt() {
    let directory = TestDirectory::new();
    let project = directory.project();
    let questions = QuestionBroker::default();
    let provider = CodexProvider::with_executable(
        Arc::new(ProcessRegistry::default()),
        ApprovalBroker::default(),
        questions.clone(),
        directory.fake_codex(true),
    );
    provider.list_sessions(&project).unwrap();
    let events = provider.subscribe();
    let next = |method: &str| loop {
        let event = events.recv_timeout(Duration::from_secs(3)).unwrap();
        if event.method == method {
            break event;
        }
    };
    provider
        .send_prompt(&project, "thread-existing", "request-question")
        .unwrap();
    assert_eq!(questions.pending().len(), 2);
    let path = project
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let answer = json!({"choice": "Small", "detail": "Keep compatibility"})
        .as_object()
        .unwrap()
        .clone();
    assert!(questions
        .resolve(
            PROVIDER_NAME,
            &path,
            "thread-existing",
            "41",
            Some(serde_json::Map::new())
        )
        .is_err());
    assert_eq!(questions.pending().len(), 2);
    assert_eq!(questions.pending()[0].fields[1]["secret"], true);
    questions
        .resolve(PROVIDER_NAME, &path, "thread-existing", "41", Some(answer))
        .unwrap();
    assert_eq!(
        next("test/questionResolved").params,
        json!({ "id": 41, "result": {"answers": {
            "choice": {"answers": ["Small"]}, "detail": {"answers": ["Keep compatibility"]}
        }}})
    );
    questions
        .resolve(PROVIDER_NAME, &path, "thread-existing", "\"41\"", None)
        .unwrap();
    assert_eq!(
        next("test/questionResolved").params,
        json!({ "id": "41", "result": { "answers": {} }})
    );
    provider
        .send_prompt(&project, "thread-existing", "request-question")
        .unwrap();
    provider
        .send_prompt(&project, "thread-existing", "resolve-question")
        .unwrap();
    assert!(questions.pending().is_empty());
    provider
        .send_prompt(&project, "thread-existing", "request-question")
        .unwrap();
    provider.cancel_turn(&project, "thread-existing").unwrap();
    assert!(questions.pending().is_empty());
    provider
        .send_prompt(&project, "thread-existing", "request-question")
        .unwrap();
    provider.shutdown();
    assert!(questions.pending().is_empty());
}

#[test]
fn additional_roots_are_scoped_to_the_current_turn() {
    use crate::application::{Access, Binding, CodexPermissions, Options};
    let directory = TestDirectory::new();
    let [primary, second, third] = ["primary", "second", "third"].map(|name| {
        let path = directory.0.join(name);
        assert!(Command::new("git")
            .args(["init", "-q"])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        path.canonicalize().unwrap().to_string_lossy().into_owned()
    });
    let provider = directory.provider();
    let thread = provider.start_session(&primary).unwrap().thread.id;
    let send = |projects: Vec<Binding>| {
        provider
            .start_prompt(
                &primary,
                &thread,
                "review",
                &Options {
                    permissions: Some(CodexPermissions::AutoReview),
                    ..Default::default()
                },
                &[],
                Some(&projects),
            )
            .unwrap();
        serde_json::from_slice::<Value>(
            &fs::read(Path::new(&primary).join("turn-request.json")).unwrap(),
        )
        .unwrap()
    };
    let turn = send(vec![
        Binding {
            worktree: second.clone(),
            access: Access::Write,
        },
        Binding {
            worktree: third.clone(),
            access: Access::Read,
        },
    ]);
    assert_eq!(turn["cwd"], primary);
    assert_eq!(turn["approvalPolicy"], "never");
    assert_eq!(turn["approvalsReviewer"], "user");
    assert_eq!(turn["sandboxPolicy"]["networkAccess"], false);
    assert_eq!(turn["sandboxPolicy"]["writableRoots"], json!([second]));
    assert_eq!(turn["sandboxPolicy"]["excludeSlashTmp"], true);
    assert_eq!(turn["sandboxPolicy"]["excludeTmpdirEnvVar"], true);
    assert!(turn["input"][1]["text"].as_str().unwrap().contains(&third));
    let cleared = send(vec![]);
    assert_eq!(cleared["threadId"], thread);
    assert_eq!(cleared["sandboxPolicy"]["writableRoots"], json!([]));
    provider.shutdown();
}

#[test]
fn codex_permissions_flow_through_thread_start_and_turn_start() {
    use crate::application::CodexPermissions;
    let directory = TestDirectory::new();
    let project = directory.project();
    fs::write(project.join("record-start"), "").unwrap();
    let provider = directory.provider();
    let session = provider
        .start_session_with_options(&project, Some("gpt-5"), Some(CodexPermissions::FullAccess))
        .unwrap();
    let start: Value =
        serde_json::from_str(&fs::read_to_string(project.join("start-request.json")).unwrap())
            .unwrap();
    assert_eq!(start["approvalPolicy"], "never");
    assert_eq!(start["sandbox"], "danger-full-access");

    provider
        .send_prompt_with_permissions(
            &project,
            &session.thread.id,
            "run tests",
            Some("gpt-5"),
            Some("high"),
            Some(CodexPermissions::AutoWorkspace),
        )
        .unwrap();
    let turn: Value =
        serde_json::from_str(&fs::read_to_string(project.join("turn-request.json")).unwrap())
            .unwrap();
    assert_eq!(turn["approvalPolicy"], "never");
    assert_eq!(
        turn["sandboxPolicy"],
        json!({ "type": "workspaceWrite", "networkAccess": true })
    );

    provider
        .send_prompt_with_permissions(
            &project,
            &session.thread.id,
            "full access turn",
            None,
            None,
            Some(CodexPermissions::FullAccess),
        )
        .unwrap();
    let turn: Value =
        serde_json::from_str(&fs::read_to_string(project.join("turn-request.json")).unwrap())
            .unwrap();
    assert_eq!(turn["approvalPolicy"], "never");
    assert_eq!(turn["sandboxPolicy"], json!({ "type": "dangerFullAccess" }));

    provider
        .send_prompt_with_permissions(
            &project,
            &session.thread.id,
            "back to ask",
            None,
            None,
            Some(CodexPermissions::Ask),
        )
        .unwrap();
    let turn: Value =
        serde_json::from_str(&fs::read_to_string(project.join("turn-request.json")).unwrap())
            .unwrap();
    assert_eq!(turn["approvalPolicy"], "untrusted");
    assert_eq!(
        turn["sandboxPolicy"],
        json!({ "type": "workspaceWrite", "networkAccess": true })
    );
    provider.shutdown();
}

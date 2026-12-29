use crate::application::{
    AutoResume, AutoResumeReason, Provider, QueueState, QueuedPrompt, Scope, Workspace,
};

use super::auto_resume::{backoff_ms, classify_retryable_error, MAX_AUTO_RETRIES, MAX_BACKOFF_MS};

#[test]
fn classifies_rate_limit_and_offline_errors_with_reset_delays() {
    let now = 1_000_000;
    assert_eq!(
        classify_retryable_error("HTTP 429 Too Many Requests: try again in 14m", now),
        Some(AutoResumeReason::RateLimited {
            reset_at_ms: Some(now + 14 * 60_000),
        })
    );
    assert_eq!(
        classify_retryable_error("Quota exceeded, retry-after: 45s", now),
        Some(AutoResumeReason::RateLimited {
            reset_at_ms: Some(now + 45_000),
        })
    );
    assert_eq!(
        classify_retryable_error("Provider overloaded — please retry later", now),
        Some(AutoResumeReason::RateLimited { reset_at_ms: None })
    );
    assert_eq!(
        classify_retryable_error("error sending request: connection refused", now),
        Some(AutoResumeReason::Offline)
    );
    assert_eq!(classify_retryable_error("Invalid API key", now), None);
}

#[test]
fn backoff_grows_exponentially_and_caps_at_maximum() {
    assert_eq!(backoff_ms(0), 15_000);
    assert_eq!(backoff_ms(1), 30_000);
    assert_eq!(backoff_ms(2), 60_000);
    assert_eq!(backoff_ms(3), 120_000);
    assert_eq!(backoff_ms(6), MAX_BACKOFF_MS);
    assert_eq!(backoff_ms(10), MAX_BACKOFF_MS);
}

fn queued(provider: Provider, remote_id: Option<&str>, text: &str) -> (Workspace, usize) {
    let mut workspace = Workspace::default();
    let index = workspace.new_session(Scope {
        project: "/tmp/demo".into(),
        provider,
    });
    workspace.sessions[index].remote_id = remote_id.map(str::to_owned);
    workspace.sessions[index].queue.push(QueuedPrompt {
        skills: Vec::new(),
        provider_command: false,
        text: text.into(),
        options: Default::default(),
    });
    (workspace, index)
}

#[test]
fn closed_secondary_checkout_preserves_queue_order_until_retry() {
    use crate::application::{Access, Binding, Command};

    let root = tempfile::tempdir().unwrap();
    let [primary, secondary] = ["primary", "secondary"].map(|name| {
        let path = root.path().join(name);
        std::fs::create_dir_all(path.join(".git")).unwrap();
        caelum_protocol::ProjectInfo {
            path: path.canonicalize().unwrap().to_string_lossy().into_owned(),
            name: name.into(),
        }
    });
    let mut workspace = Workspace::default();
    workspace.register_project(&primary);
    workspace.register_project(&secondary);
    let index = workspace.new_session(Scope {
        project: primary.path,
        provider: Provider::Codex,
    });
    workspace.sessions[index].remote_id = Some("sess-bound".into());
    let bindings = vec![Binding {
        worktree: secondary.path.clone(),
        access: Access::Read,
    }];
    workspace
        .set_session_projects(index, bindings.clone())
        .unwrap();
    workspace.sessions[index].conversation.set_working(true);
    assert!(workspace.send(index, "first".into()));
    assert!(workspace.send(index, "second".into()));
    let original = workspace.sessions[index].queue.clone();
    workspace.close_project(&secondary.path);
    workspace.sessions[index].conversation.set_working(false);
    workspace.advance_queue(index);

    let session = &workspace.sessions[index];
    assert!(session.error.as_deref().unwrap().contains(&secondary.path));
    assert_eq!(session.queue, original);
    assert!(!session.submitting());

    workspace.register_project(&secondary);
    workspace.resume_queue(index);
    assert!(workspace.commands().into_iter().any(|(_, command)| matches!(
        command,
        Command::Send(_, text, _, _, _, Some(projects)) if text == "first" && projects == bindings
    )));
    assert_eq!(workspace.sessions[index].queue, original[1..]);
}

#[test]
fn poll_dispatches_at_deadline_and_rejects_stale_attempts() {
    let (mut workspace, index) = queued(Provider::Codex, Some("sess-1"), "Continue refactoring");

    assert!(workspace.schedule_auto_resume(index, "429 rate limit: try again in 2m", 10_000));
    let waiting = workspace.sessions[index]
        .waiting_resume()
        .expect("waiting state set")
        .clone();
    assert_eq!(waiting.resume_at_ms, 10_000 + 120_000);

    let before = workspace.poll_auto_resume(50_000);
    assert_eq!(before.resumed, 0);
    assert_eq!(before.next_deadline_ms, Some(130_000));

    assert!(!workspace.trigger_auto_resume_attempt(index, waiting.attempt + 99, 130_000));
    assert!(workspace.sessions[index].waiting_resume().is_some());

    let at_deadline = workspace.poll_auto_resume(130_000);
    assert_eq!(at_deadline.resumed, 1);
    assert_eq!(at_deadline.next_deadline_ms, None);
    assert!(workspace.sessions[index].auto_resume().is_idle());
    assert!(workspace.sessions[index].queue.is_empty());
}

#[test]
fn manual_cancel_and_retry_invalidate_pending_attempts_and_caps_retries() {
    let (mut workspace, index) = queued(Provider::OpenCode, Some("sess-2"), "Check offline queue");

    assert!(workspace.schedule_auto_resume(index, "network unreachable", 5_000));
    let stale_attempt = workspace.sessions[index].waiting_resume().unwrap().attempt;

    assert!(workspace.cancel_auto_resume(index));
    assert_eq!(workspace.sessions[index].queue_state, QueueState::Paused);
    assert!(workspace.sessions[index].queue_paused());
    assert!(!workspace.trigger_auto_resume_attempt(index, stale_attempt, 999_999));

    workspace.sessions[index].queue_state = QueueState::Retrying {
        retries: MAX_AUTO_RETRIES,
    };
    assert!(!workspace.schedule_auto_resume(index, "network unreachable", 10_000));
    assert_eq!(workspace.sessions[index].queue_state, QueueState::Paused);
    assert!(workspace.sessions[index]
        .error
        .as_deref()
        .is_some_and(|e| e.contains("Auto-resume paused")));
}

#[test]
fn snapshot_persists_waiting_auto_resume_state() {
    let (mut workspace, index) = queued(Provider::Antigravity, None, "Resume after restart");
    assert!(workspace.schedule_auto_resume(index, "429 quota exceeded: try again in 5m", 2_000));

    let snapshot = workspace.snapshot();
    assert_eq!(
        snapshot.sessions[index].auto_resume,
        workspace.sessions[index].auto_resume()
    );
    let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
    let decoded: crate::application::Snapshot =
        serde_json::from_str(&json).expect("deserialize snapshot");
    assert_eq!(
        decoded.sessions[index].auto_resume,
        workspace.sessions[index].auto_resume()
    );
    assert_ne!(decoded.sessions[index].auto_resume, AutoResume::Idle);
}

#[test]
fn disconnected_auto_resume_reschedules_on_retryable_refresh_failure_and_pauses_on_fatal() {
    use crate::application::{Command, Event};

    let (mut workspace, index) = queued(
        Provider::Codex,
        Some("sess-offline"),
        "Continue when back online",
    );
    workspace.sessions[index].disconnected = true;

    assert!(workspace.schedule_auto_resume(index, "network unreachable", 10_000));
    let deadline = workspace.sessions[index]
        .waiting_resume()
        .unwrap()
        .resume_at_ms;

    let poll = workspace.poll_auto_resume(deadline);
    assert_eq!(poll.resumed, 1);
    let (resume_req, _) = workspace
        .commands()
        .into_iter()
        .find(|(_, cmd)| matches!(cmd, Command::Resume(_)))
        .expect("resume_queue triggers refresh when disconnected");

    // Retryable failure during reconnect reschedules auto-resume instead of abandoning it.
    workspace.apply(Event::Completed(
        resume_req,
        Err("connection refused".into()),
    ));
    let rescheduled = workspace.sessions[index]
        .waiting_resume()
        .expect("auto-resume rescheduled")
        .clone();
    assert_eq!(rescheduled.retries, 1);
    assert!(workspace.sessions[index].queue_paused());
    assert!(workspace.sessions[index].error.is_none());

    // Fatal failure during reconnect pauses the queue and clears retries.
    let poll = workspace.poll_auto_resume(rescheduled.resume_at_ms);
    assert_eq!(poll.resumed, 1);
    let (resume_req, _) = workspace
        .commands()
        .into_iter()
        .find(|(_, cmd)| matches!(cmd, Command::Resume(_)))
        .expect("second refresh triggered");
    workspace.apply(Event::Completed(resume_req, Err("Invalid API key".into())));
    assert_eq!(workspace.sessions[index].queue_state, QueueState::Paused);
    assert_eq!(workspace.sessions[index].queue_state.retries(), 0);
    assert!(workspace.sessions[index].queue_paused());
    assert_eq!(
        workspace.sessions[index].error.as_deref(),
        Some("Invalid API key")
    );
}

#[test]
fn manual_resume_queue_clears_waiting_auto_resume_and_retry_counter() {
    let (mut workspace, index) = queued(Provider::Codex, Some("sess-manual"), "Run immediately");
    workspace.sessions[index].queue_state = QueueState::Retrying { retries: 2 };

    assert!(workspace.schedule_auto_resume(index, "429 rate limit", 1_000));
    assert!(workspace.sessions[index].waiting_resume().is_some());

    workspace.resume_queue(index);
    assert_eq!(workspace.sessions[index].queue_state, QueueState::Active);
    assert_eq!(workspace.sessions[index].queue_state.retries(), 0);
    assert!(!workspace.sessions[index].queue_paused());
    assert!(workspace.sessions[index].submitting());
}

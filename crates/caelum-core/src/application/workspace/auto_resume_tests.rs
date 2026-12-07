use crate::application::{AutoResume, AutoResumeReason, Provider, QueuedPrompt, Scope, Workspace};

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

#[test]
fn poll_dispatches_at_deadline_and_rejects_stale_attempts() {
    let mut workspace = Workspace::default();
    let scope = Scope {
        project: "/tmp/demo".into(),
        provider: Provider::Codex,
    };
    let index = workspace.new_session(scope);
    workspace.sessions[index].remote_id = Some("sess-1".into());
    workspace.sessions[index].queue.push(QueuedPrompt {
        skills: Vec::new(),
        provider_command: false,
        text: "Continue refactoring".into(),
        options: Default::default(),
    });

    assert!(workspace.schedule_auto_resume(index, "429 rate limit: try again in 2m", 10_000));
    let waiting = workspace.sessions[index]
        .auto_resume
        .waiting()
        .expect("waiting state set")
        .clone();
    assert_eq!(waiting.resume_at_ms, 10_000 + 120_000);

    let before = workspace.poll_auto_resume(50_000);
    assert_eq!(before.resumed, 0);
    assert_eq!(before.next_deadline_ms, Some(130_000));

    assert!(!workspace.trigger_auto_resume_attempt(index, waiting.attempt + 99, 130_000));
    assert!(workspace.sessions[index].auto_resume.waiting().is_some());

    let at_deadline = workspace.poll_auto_resume(130_000);
    assert_eq!(at_deadline.resumed, 1);
    assert_eq!(at_deadline.next_deadline_ms, None);
    assert!(workspace.sessions[index].auto_resume.is_idle());
    assert!(workspace.sessions[index].queue.is_empty());
}

#[test]
fn manual_cancel_and_retry_invalidate_pending_attempts_and_caps_retries() {
    let mut workspace = Workspace::default();
    let scope = Scope {
        project: "/tmp/demo".into(),
        provider: Provider::OpenCode,
    };
    let index = workspace.new_session(scope);
    workspace.sessions[index].remote_id = Some("sess-2".into());
    workspace.sessions[index].queue.push(QueuedPrompt {
        skills: Vec::new(),
        provider_command: false,
        text: "Check offline queue".into(),
        options: Default::default(),
    });

    assert!(workspace.schedule_auto_resume(index, "network unreachable", 5_000));
    let stale_attempt = workspace.sessions[index]
        .auto_resume
        .waiting()
        .unwrap()
        .attempt;

    assert!(workspace.cancel_auto_resume(index));
    assert_eq!(workspace.sessions[index].auto_resume, AutoResume::Idle);
    assert!(workspace.sessions[index].queue_paused);
    assert!(!workspace.trigger_auto_resume_attempt(index, stale_attempt, 999_999));

    workspace.sessions[index].pending_auto_retry = MAX_AUTO_RETRIES;
    assert!(!workspace.schedule_auto_resume(index, "network unreachable", 10_000));
    assert_eq!(workspace.sessions[index].auto_resume, AutoResume::Idle);
    assert!(workspace.sessions[index]
        .error
        .as_deref()
        .is_some_and(|e| e.contains("Auto-resume paused")));
}

#[test]
fn snapshot_persists_waiting_auto_resume_state() {
    let mut workspace = Workspace::default();
    let scope = Scope {
        project: "/tmp/demo".into(),
        provider: Provider::Antigravity,
    };
    let index = workspace.new_session(scope);
    workspace.sessions[index].queue.push(QueuedPrompt {
        skills: Vec::new(),
        provider_command: false,
        text: "Resume after restart".into(),
        options: Default::default(),
    });
    assert!(workspace.schedule_auto_resume(index, "429 quota exceeded: try again in 5m", 2_000));

    let snapshot = workspace.snapshot();
    assert_eq!(
        snapshot.sessions[index].auto_resume,
        workspace.sessions[index].auto_resume
    );
    let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
    let decoded: crate::application::Snapshot =
        serde_json::from_str(&json).expect("deserialize snapshot");
    assert_eq!(
        decoded.sessions[index].auto_resume,
        workspace.sessions[index].auto_resume
    );
}

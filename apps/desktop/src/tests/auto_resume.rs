use super::*;
use caelum_core::application::{AutoResume, AutoResumeReason, QueuedPrompt, WaitingResume};

#[test]
fn inline_queue_displays_auto_resume_countdown_and_handles_cancel_and_retry() {
    let mut rt = design_runtime("composer-long", (1280.0, 900.0));
    let now = caelum_core::application::presentation::now();
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let session = &mut l.app.sessions[0];
        session.remote_id = Some("sess-1".into());
        session.queue_paused = true;
        session.queue.push(QueuedPrompt {
            skills: Vec::new(),
            provider_command: false,
            text: "Continue after quota resets".into(),
            options: Default::default(),
        });
        session.auto_resume = AutoResume::Waiting(WaitingResume {
            attempt: 42,
            reason: AutoResumeReason::RateLimited {
                reset_at_ms: Some(now + 14 * 60_000),
            },
            resume_at_ms: now + 14 * 60_000,
            retries: 0,
            detail: "HTTP 429 Too Many Requests".into(),
        });
    });
    advance(&mut rt, 0.2);

    let summary = element(&rt, "toggle-queued-messages");
    assert!(
        summary
            .label
            .as_deref()
            .is_some_and(|l| l.contains("Rate-limited"))
    );

    click(&mut rt, "toggle-queued-messages");
    advance(&mut rt, 0.2);
    assert!(rt.find("auto-resume-banner").is_some());
    assert!(rt.find("retry-auto-resume").is_some());
    assert!(rt.find("switch-model-auto-resume").is_some());
    assert!(rt.find("cancel-auto-resume").is_some());

    click(&mut rt, "cancel-auto-resume");
    advance(&mut rt, 0.2);
    assert!(rt.find("auto-resume-banner").is_none());
    assert!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .auto_resume
            .is_idle()
    );
    assert!(rt.state.live.as_ref().unwrap().app.sessions[0].queue_paused);
}

use super::*;
use caelum_core::application::Provider;
use serde_json::json;

#[test]
fn restored_step_waits_for_a_dated_update_before_ticking() {
    let mut rt = design_runtime("composer-long", (1280.0, 900.0));
    rt.update(|s, tx| {
        let l = s.live.as_mut().unwrap();
        let conv = &mut l.app.sessions[0].conversation;
        conv.set_working(true);
        conv.history(
            Provider::Antigravity,
            &[json!({"id":"acp-plan", "type":"tool", "name":"Plan", "output":"[-] Run checks"})],
            false,
        );
        assert!(!crate::panels::poll_task_rail(l, tx));
    });
    advance(&mut rt, 0.2);
    let header = element(&rt, "live-task-rail-toggle-0").path;
    let labels: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.starts_with(&header))
        .filter_map(|e| e.text)
        .collect();
    assert_eq!(labels, ["0/1 done", "Run checks"]);

    rt.update(|s, tx| {
        let l = s.live.as_mut().unwrap();
        l.app.sessions[0].conversation.apply(
            Provider::Antigravity,
            "plan",
            &json!({
                "_created": caelum_core::application::presentation::now(),
                "entries": [{"content":"Run checks", "status":"in_progress"}]
            }),
        );
        assert!(crate::panels::poll_task_rail(l, tx));
    });
}

#[test]
fn task_rail_renders_collapsed_expands_steers_pending_step_and_dismisses_when_finished() {
    let mut rt = design_runtime("composer-long", (1280.0, 900.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let session = &mut l.app.sessions[0];
        session.conversation.set_working(true);
        session.conversation.apply(
            Provider::Codex,
            "turn/plan/updated",
            &json!({
                "_created": 1_000,
                "plan": [
                    { "step": "Read core state", "status": "completed" },
                    { "step": "Implement rail", "status": "in_progress" },
                    { "step": "Add polish", "status": "pending" }
                ]
            }),
        );
    });
    advance(&mut rt, 0.2);

    assert!(rt.find("live-task-rail-0").is_some());
    assert!(rt.find("live-task-rail-toggle-0").is_some());
    assert!(rt.find("live-task-step-0-step-3").is_none());

    click(&mut rt, "live-task-rail-toggle-0");
    advance(&mut rt, 0.2);
    assert!(rt.find("live-task-step-0-step-3").is_some());

    click(&mut rt, "live-task-step-0-step-3");
    advance(&mut rt, 0.2);
    assert!(rt.find("live-task-steer-skip-0-step-3").is_some());

    click(&mut rt, "live-task-steer-skip-0-step-3");
    advance(&mut rt, 0.2);
    assert!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .queue
            .iter()
            .any(|q| q.text.contains("Skip the planned step \"Add polish\""))
    );

    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let session = &mut l.app.sessions[0];
        session.conversation.set_working(false);
        session.conversation.apply(
            Provider::Codex,
            "turn/plan/updated",
            &json!({
                "_created": 5_000,
                "plan": [
                    { "step": "Read core state", "status": "completed" },
                    { "step": "Implement rail", "status": "completed" },
                    { "step": "Add polish", "status": "skipped" }
                ]
            }),
        );
    });
    advance(&mut rt, 0.2);

    assert!(rt.find("live-task-rail-dismiss-0").is_some());
    click(&mut rt, "live-task-rail-dismiss-0");
    advance(&mut rt, 0.2);
    assert!(rt.find("live-task-rail-0").is_none());
}

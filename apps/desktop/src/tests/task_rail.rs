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
fn task_rail_header_keeps_the_active_step_readable_in_a_narrow_split() {
    let mut rt = design_runtime("composer-long", (1280.0, 900.0));
    rt.update(|s, _| {
        let session = &mut s.live.as_mut().unwrap().app.sessions[1];
        session.conversation.set_working(true);
        session.conversation.apply(
            Provider::Codex,
            "turn/plan/updated",
            &json!({
                "_created": 1_000,
                "plan": [
                    { "step": "Read core state", "status": "completed" },
                    { "step": "Implement streaming rail across narrow split panes", "status": "in_progress" },
                ]
            }),
        );
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.4);
    let header = element(&rt, "split-task-rail-toggle-1");
    let title = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.path.starts_with(&header.path)
                && e.text.as_deref() == Some("Implement streaming rail across narrow split panes")
        })
        .expect("active step title");
    assert!(
        title.visible[2] > 100.0,
        "narrow header squeezed the step title: header={header:?} title={title:?}"
    );
    assert!(
        title
            .rect
            .into_iter()
            .zip(title.visible)
            .all(|(a, b)| (a - b).abs() < 1.0),
        "step title clipped: {title:?}"
    );
}

#[test]
fn terminal_plans_are_dismissible_but_only_success_reports_completion() {
    let mut rt = design_runtime("composer-long", (1280.0, 900.0));
    for (status, expected) in [
        ("failed", "1 failed"),
        ("cancelled", "1 skipped"),
        ("completed", "All steps completed"),
    ] {
        rt.update(|s, _| {
            s.live.as_mut().unwrap().app.sessions[0].conversation.apply(
                Provider::OpenCode,
                "todo.updated",
                &json!({"todos": [
                    {"content": "Read code", "status": "completed"},
                    {"content": "Run checks", "status": status}
                ]}),
            );
        });
        advance(&mut rt, 0.2);
        let header = element(&rt, "live-task-rail-toggle-0").path;
        assert!(rt.elements().iter().any(|e| !e.exiting
            && e.path.starts_with(&header)
            && e.text.as_deref() == Some(expected)));
        assert!(rt.find("live-task-rail-dismiss-0").is_some());
    }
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

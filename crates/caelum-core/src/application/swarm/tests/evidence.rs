use super::{
    scheduling::{admit, event, planned, report},
    *,
};

fn setup() -> (Workspace, SessionKey) {
    let mut app = planned(&[&[], &[1]], 1, 1);
    let [(_, reader, _)] = admit(&mut app);
    (app, reader)
}

fn worker(app: &Workspace) -> &Worker {
    &app.sessions[0].swarm.run.as_ref().unwrap().workers[0]
}

#[test]
fn valid_receipt_after_a_long_report_releases_a_writer_without_generating_more_work() {
    let (mut app, reader) = setup();
    let text = format!("{}\nACCEPTED #1.1: src/cli.rs:31", "界".repeat(2600));
    event(&mut app, &reader, 1, "session.step.started", "");
    event(&mut app, &reader, 1, "session.text.ended", &text);
    app.apply(Event::OpenCode(caelum_protocol::OpenCodeEvent{
        project_path:reader.scope.project.clone(),event_type:"session.text.ended".into(),location:None,id:None,created:None,
        data:serde_json::json!({"sessionID":reader.id,"assistantMessageID":"msg_1","ordinal":1,"text":"End of report."})}));
    event(&mut app, &reader, 1, "session.execution.succeeded", "");
    assert_eq!(worker(&app).report.chars().count(), 1600);
    assert_eq!(worker(&app).evidence_detail(), Some("src/cli.rs:31"));
    assert!(worker(&app).recovery().is_none());
    assert!(app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c,Command::Swarm(o) if matches!(**o,Operation::Create{slot:1,..}))));
}

#[test]
fn one_context_request_preserves_the_report_and_releases_only_on_matching_evidence() {
    let (mut app, reader) = setup();
    app.pause_swarm(0);
    report(&mut app, &reader, 1, "Finished inspecting the CLI.");
    assert_eq!(worker(&app).recovery(), Some(&Recovery::Queued));
    assert!(!app.retry_swarm_worker(0, 0));
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Swarm(_))));
    app.resume_swarm(0);
    let (id, op) = notebook::operation(&mut app);
    assert!(
        matches!(op,Operation::Evidence{child,prompt,..} if child==reader && prompt.contains("Name the failing test") && prompt.contains("Finished inspecting") && !prompt.contains("Your assignment:"))
    );
    event(&mut app, &reader, 1, "session.execution.succeeded", "");
    assert!(app.commands().is_empty());
    let mut restored: Run = serde_json::from_value(
        serde_json::to_value(app.sessions[0].swarm.run.as_ref().unwrap()).unwrap(),
    )
    .unwrap();
    restored.restore();
    assert!(matches!(
        restored.workers[0].recovery(),
        Some(Recovery::Attention(_))
    ));
    app.apply(Event::Completed(
        id,
        Ok(Reply::Swarm(Box::new(Outcome::Evidence(
            "ACCEPTED #1.1: cli.rs:31 overrides the flag".into(),
        )))),
    ));
    assert!(worker(&app).accepted());
    assert_eq!(worker(&app).report, "Finished inspecting the CLI.");
    assert!(app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c,Command::Swarm(o) if matches!(**o,Operation::Create{slot:1,..}))));
}

#[test]
fn queued_evidence_wakes_after_input_and_a_wrong_attempt_never_releases_work() {
    let (mut app, reader) = setup();
    let question = caelum_protocol::QuestionPrompt {
        provider: "opencode".into(),
        project_path: reader.scope.project.clone(),
        session_id: reader.id.clone(),
        request_id: "q".into(),
        title: "Question".into(),
        fields: vec![],
    };
    app.apply(Event::Questions(vec![question]));
    report(&mut app, &reader, 1, "Investigated.");
    assert_eq!(app.swarm_followup_wait(0, 0), Some("Waiting for input"));
    assert_eq!(worker(&app).recovery(), Some(&Recovery::Queued));
    app.commands();
    app.apply(Event::Questions(vec![]));
    let (id, op) = notebook::operation(&mut app);
    assert!(matches!(op, Operation::Evidence { .. }));
    app.apply(Event::Completed(
        id,
        Ok(Reply::Swarm(Box::new(Outcome::Evidence(
            "ACCEPTED #1.9: stale".into(),
        )))),
    ));
    assert!(matches!(
        worker(&app).recovery(),
        Some(Recovery::Attention(_))
    ));
    assert_eq!(worker(&app).report, "Investigated.");
    app.reconnect_swarm(0);
    assert!(!app.commands().iter().any(|(_,c)| matches!(c,Command::Swarm(o) if matches!(**o,Operation::Evidence{..} | Operation::Create{..}))));
}

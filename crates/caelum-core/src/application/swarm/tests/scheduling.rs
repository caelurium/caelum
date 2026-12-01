use super::*;
use serde_json::{json, Value};

fn plan(dependencies: &[&[usize]]) -> Vec<Value> {
    dependencies.iter().enumerate().map(|(n,d)|json!({"title":format!("Task {n}"),"brief":"Check the parser","acceptance":"Name the failing test","depends_on":d})).collect()
}

#[test]
fn malformed_dependencies_are_rejected_before_setup() {
    let setup = Setup {
        workers: 3,
        writers: 1,
        ..Default::default()
    };
    for deps in [
        [&[1][..], &[], &[]],
        [&[4], &[], &[]],
        [&[2, 2], &[], &[]],
        [&[2], &[3], &[1]],
    ] {
        assert!(backend::assignments(&json!(plan(&deps)).to_string(), &setup).is_err());
    }
    let mut tasks = plan(&[&[3], &[], &[]]);
    assert!(backend::assignments(&json!(tasks).to_string(), &setup).is_ok());
    tasks[0]["acceptance"] = json!(" ");
    assert!(backend::assignments(&json!(tasks).to_string(), &setup).is_err());
    let mut tasks = plan(&[&[], &[], &[1]]);
    tasks[0] = json!({"title": "Legacy", "brief": "No evidence contract"});
    assert!(backend::assignments(&json!(tasks).to_string(), &setup).is_err());
}

pub(super) fn planned(deps: &[&[usize]], writers: usize, concurrency: usize) -> Workspace {
    let (mut app, _) = lead();
    let setup = Setup {
        workers: deps.len(),
        writers,
        concurrency,
        ..Default::default()
    };
    app.start_swarm(0, "Fix parser".into(), setup.clone())
        .unwrap();
    let workers = backend::assignments(&json!(plan(deps)).to_string(), &setup).unwrap();
    let (id, _) = app.commands().pop().unwrap();
    let reader = ProjectInfo {
        path: "/worktrees/reader".into(),
        name: "reader".into(),
    };
    app.apply(Event::Completed(
        id,
        Ok(Reply::Swarm(Box::new(Outcome::Plan {
            title: Some("Fix parser".into()),
            base: "a".repeat(40),
            reader: Some(reader.clone()),
            workers,
        }))),
    ));
    app
}

pub(super) fn admit<const N: usize>(app: &mut Workspace) -> [(usize, SessionKey, String); N] {
    for (req, cmd) in app.commands() {
        let Command::Swarm(op) = cmd else {
            panic!("unexpected command")
        };
        let Operation::Create { id, slot, .. } = *op else {
            panic!("expected eligible worker")
        };
        let project = ProjectInfo {
            path: format!("/worktrees/task-{slot}"),
            name: "test".into(),
        };
        let key = SessionKey {
            id: format!("ses_swarm{id}w{slot}"),
            scope: Scope {
                project: project.path.clone(),
                provider: Provider::OpenCode,
            },
        };
        app.apply(Event::Completed(
            req,
            Ok(Reply::Swarm(Box::new(Outcome::Created {
                fresh: true,
                key: key.clone(),
                project,
                options: Options::default(),
            }))),
        ));
    }
    app.commands()
        .into_iter()
        .map(|(n, cmd)| {
            let Command::SwarmAssignment(key, text, ..) = cmd else {
                panic!("expected assignment")
            };
            let slot = key.id.rsplit_once('w').unwrap().1.parse().unwrap();
            app.apply(Event::Completed(n, Ok(Reply::Sent(None))));
            (slot, key, text)
        })
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

fn gated() -> (Workspace, SessionKey) {
    let mut app = planned(&[&[], &[1]], 1, 2);
    let [(0, key, _)] = admit(&mut app) else {
        panic!("only reader is eligible")
    };
    (app, key)
}

pub(super) fn event(
    app: &mut Workspace,
    key: &SessionKey,
    number: usize,
    method: &str,
    text: &str,
) {
    app.apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
        project_path: key.scope.project.clone(),
        event_type: method.into(),
        data: json!({"sessionID":key.id,"assistantMessageID":format!("msg_{number}"),"text":text}),
        location: None,
        id: None,
        created: None,
    }));
}

pub(super) fn report(app: &mut Workspace, key: &SessionKey, number: usize, text: &str) {
    for method in [
        "session.step.started",
        "session.text.ended",
        "session.execution.succeeded",
    ] {
        event(app, key, number, method, text);
    }
}

fn creates(app: &mut Workspace) -> Vec<usize> {
    app.commands()
        .into_iter()
        .filter_map(|(_, cmd)| match cmd {
            Command::Swarm(op) => match *op {
                Operation::Create { slot, .. } => Some(slot),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn only_current_accepted_evidence_releases_work_and_survives_pause_and_restore() {
    let (mut app, key) = gated();
    report(&mut app, &key, 1, "BLOCKED #1.1: fixture missing");
    assert!(creates(&mut app).is_empty());
    assert!(app.retry_swarm_worker(0, 0));
    let retries = app
        .commands()
        .into_iter()
        .filter_map(|(n, cmd)| {
            if let Command::SwarmAssignment(_, text, _, _, attempt) = cmd {
                Some((n, text, attempt))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(retries.len(), 1);
    let (n, text, attempt) = &retries[0];
    assert_eq!(*attempt, 2);
    assert!(text.contains("ACCEPTED #1.2:"));
    app.apply(Event::Completed(*n, Ok(Reply::Sent(None))));
    report(&mut app, &key, 2, "ACCEPTED #1.1: obsolete");
    assert!(creates(&mut app).is_empty());
    app.pause_swarm(0);
    report(
        &mut app,
        &key,
        3,
        "ACCEPTED #1.2: src/parser.rs:71 fails on EOF",
    );
    assert!(creates(&mut app).is_empty());
    let saved = serde_json::to_vec(&app.sessions[0].swarm.run).unwrap();
    let mut r: Run = serde_json::from_slice(&saved).unwrap();
    r.restore();
    assert_eq!(
        r.workers[0].task.as_ref().unwrap().result,
        task::TaskResult::Accepted("src/parser.rs:71 fails on EOF".into())
    );
    assert!(r
        .assignment(1)
        .text
        .contains("#1.2 Task 0: src/parser.rs:71 fails on EOF"));
    app.sessions[0].swarm.run = Some(Arc::new(r));
    app.resume_swarm(0);
    assert_eq!(creates(&mut app), [1]);
    report(&mut app, &key, 4, "ACCEPTED #1.2: different evidence");
    assert!(!app.retry_swarm_worker(0, 0));
    assert!(!app.sessions[0]
        .swarm
        .run
        .as_ref()
        .unwrap()
        .assignment(1)
        .text
        .contains("different evidence"));
    assert!(creates(&mut app).is_empty());
}

#[test]
fn missing_evidence_and_late_reports_after_stop_cannot_release_work() {
    let (mut app, key) = gated();
    report(&mut app, &key, 1, "Done!");
    assert!(creates(&mut app).is_empty());
    assert!(
        !app.retry_swarm_worker(0, 0),
        "the evidence request is already in flight"
    );
    app.stop_swarm(0);
    report(&mut app, &key, 2, "ACCEPTED #1.2: late");
    assert!(creates(&mut app).is_empty());
    assert_eq!(
        app.sessions[0].swarm.run.as_ref().unwrap().workers[1].state,
        WorkerState::Stopped
    );
}

#[test]
fn each_writer_gets_its_accepted_evidence_without_waiting_for_unrelated_explorers() {
    let mut app = planned(&[&[], &[], &[], &[1, 2], &[2]], 2, 2);
    let [(0, first, _), (1, second, _)] = admit(&mut app) else {
        panic!("two slots")
    };
    event(&mut app, &first, 1, "session.step.started", "");
    event(
        &mut app,
        &first,
        1,
        "session.text.ended",
        "ACCEPTED #1.1: parser.rs:12",
    );
    assert!(app.commands().is_empty());
    report(&mut app, &second, 2, "ACCEPTED #2.1: loader.rs:30");
    let [(4, _, text)] = admit(&mut app) else {
        panic!("only task five has its evidence")
    };
    assert!(text.contains("#2.1 Task 1: loader.rs:30"));
    assert!(!text.contains("parser.rs:12"));
    event(&mut app, &first, 1, "session.execution.succeeded", "");
    let [(3, _, text)] = admit(&mut app) else {
        panic!("task four now has both reports")
    };
    assert!(
        text.contains("#1.1 Task 0: parser.rs:12") && text.contains("#2.1 Task 1: loader.rs:30")
    );
    assert_eq!(
        app.sessions[0].swarm.run.as_ref().unwrap().workers[2].state,
        WorkerState::Queued
    );
}

#[test]
fn a_reconnect_only_releases_dependents_for_the_attempt_it_read() {
    let (mut app, key) = gated();
    let child = app.swarm_child(0, 0).unwrap();
    let reconnect = |app: &mut Workspace, attempt| {
        app.swarm_turn(child, Turn::Unconfirmed);
        app.reconnect_swarm(0);
        app.commands().into_iter().find_map(|(n,c)| matches!(c, Command::Swarm(op) if matches!(*op, Operation::Reconnect { attempt: a, .. } if a == attempt)).then_some(n)).unwrap()
    };
    let first = reconnect(&mut app, 1);
    report(&mut app, &key, 1, "BLOCKED #1.1: no fixture");
    assert!(app.retry_swarm_worker(0, 0));
    let retry = app
        .commands()
        .into_iter()
        .find_map(|(n, c)| matches!(c, Command::SwarmAssignment(_, _, _, _, 2)).then_some(n))
        .unwrap();
    app.apply(Event::Completed(retry, Ok(Reply::Sent(None))));
    let second = reconnect(&mut app, 2);
    let finished = |n, text: &str| {
        Event::Completed(
            n,
            Ok(Reply::Swarm(Box::new(Outcome::Reconnected {
                key: key.clone(),
                turn: Turn::Complete,
                report: Some(FinalReport::read(0, if n == first { 1 } else { 2 }, text)),
            }))),
        )
    };
    app.apply(finished(first, "ACCEPTED #1.1: stale"));
    assert!(creates(&mut app).is_empty());
    assert!(matches!(
        app.sessions[0].swarm.run.as_ref().unwrap().workers[0].state,
        WorkerState::Child {
            turn: Turn::Unconfirmed,
            ..
        }
    ));
    app.apply(finished(second, "ACCEPTED #1.2: loader.rs:40"));
    assert_eq!(creates(&mut app), [1]);
    assert!(app.sessions[0]
        .swarm
        .run
        .as_ref()
        .unwrap()
        .assignment(1)
        .text
        .contains("#1.2 Task 0: loader.rs:40"));
}

#[test]
fn an_explorer_can_use_a_writers_evidence_and_both_lead_reports_still_arrive_in_order() {
    let mut app = planned(&[&[2], &[]], 1, 2);
    let [(1, writer, _)] = admit(&mut app) else {
        panic!("writer must run first")
    };
    report(
        &mut app,
        &writer,
        1,
        "ACCEPTED #2.1: parser regression test passes",
    );
    let [(0, reader, text)] = admit(&mut app) else {
        panic!("explorer must be unblocked")
    };
    let run = app.sessions[0].swarm.run.as_ref().unwrap();
    assert!(text.contains("#2.1 Task 1: parser regression test passes"));
    assert!(text.contains(&branch(&run.id, Some(1))) && text.contains(run.base().unwrap()));
    report(&mut app, &reader, 1, "ACCEPTED #1.1: checked parser.rs");
    for (expected, text) in [
        (Role::Explore, "Explorer findings"),
        (Role::Write, "Writer review"),
    ] {
        let [(id, Command::Swarm(op))]: [_; 1] = app.commands().try_into().unwrap() else {
            panic!("expected one lead report")
        };
        assert!(matches!(*op, Operation::Confirm { stage, .. } if stage == expected));
        app.apply(Event::Completed(
            id,
            Ok(Reply::Swarm(Box::new(Outcome::Confirmation(
                expected,
                text.into(),
            )))),
        ));
    }
    assert_eq!(
        app.sessions[0]
            .conversation
            .entries
            .iter()
            .map(|e| e.text.as_str())
            .collect::<Vec<_>>(),
        ["Explorer findings", "Writer review"]
    );
}

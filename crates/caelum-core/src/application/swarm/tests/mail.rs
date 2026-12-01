use super::{
    notebook::operation,
    scheduling::{admit, event, planned, report},
    *,
};

fn run(app: &Workspace) -> &Run {
    app.sessions[0].swarm.run.as_ref().unwrap()
}
fn finish(app: &mut Workspace, id: u64, out: Outcome) {
    app.apply(Event::Completed(id, Ok(Reply::Swarm(Box::new(out)))))
}

#[test]
fn one_available_explorer_claims_a_batch_without_reopening_its_assignment() {
    let mut app = planned(&[&[], &[], &[]], 0, 3);
    let [(_, asker, _), (_, peer, _), (_, other, _)] = admit(&mut app);
    event(&mut app, &asker, 1, "session.step.started", "");
    report(&mut app, &peer, 1, "ACCEPTED #2.1: first result");
    report(&mut app, &other, 1, "ACCEPTED #3.1: second result");
    app.set_swarm_concurrency(0, 1);
    event(
        &mut app,
        &asker,
        2,
        "session.text.ended",
        "NOTE #1.1 FINDING: Shared reference",
    );
    assert!(app.commands().is_empty());
    app.pause_swarm(0);
    event(
        &mut app,
        &asker,
        3,
        "session.text.ended",
        "NOTE #1.1 ASK #2.1: Which setting?\nNOTE #1.1 ASK ANY: Which flag?",
    );
    assert!(app.commands().is_empty());
    app.resume_swarm(0);
    assert!(app.commands().is_empty(), "active asker uses the only slot");
    app.set_swarm_concurrency(0, 2);
    let (send, op) = operation(&mut app);
    assert!(
        matches!(op,Operation::DeliverQuestions{child,text,..} if child==peer && text.contains("Which setting?") && text.contains("Which flag?"))
    );
    assert!(run(&app).workers[1].assignment_complete());
    assert_eq!(run(&app).mail_state(1), Some(MailState::Claimed));
    assert_eq!(run(&app).mail_state(2), None);
    finish(&mut app, send, Outcome::QuestionsSent);
    let (read, op) = operation(&mut app);
    assert!(matches!(op,Operation::InspectMail{child,..} if child==peer));
    event(&mut app, &peer, 4, "session.execution.succeeded", "");
    finish(&mut app, read, Outcome::Mail(MailRead::Accepted));
    let (again, _) = operation(&mut app);
    finish(
        &mut app,
        again,
        Outcome::Mail(MailRead::Finished {
            succeeded: true,
            reply: "follow-up".into(),
            answers: vec![
                "NOTE #2.1 ANSWER #1.1 @2: settings.rs:9".into(),
                "NOTE #2.1 ANSWER #1.1 @3: cli.rs:7".into(),
                "NOTE #2.1 ANSWER #1.1 @1: unrelated".into(),
            ],
        }),
    );
    let (_, op) = operation(&mut app);
    assert!(matches!(op,Operation::Notebook{child,..} if child==asker));
    let r = run(&app);
    assert_eq!(r.mail_state(1), None);
    assert_eq!(r.workers[1].report, "ACCEPTED #2.1: first result");
    assert_eq!(
        r.messages()
            .filter(|m| m.work == Some(MailState::Handled))
            .count(),
        2
    );
    assert_eq!(
        r.messages().filter_map(|m| m.reply_to).collect::<Vec<_>>(),
        [2, 3]
    );
}

#[test]
fn uncertain_followups_reconcile_by_id_without_resubmission_or_duplicate_answers() {
    let mut app = planned(&[&[], &[]], 0, 2);
    let [(_, asker, _), (_, peer, _)] = admit(&mut app);
    event(&mut app, &asker, 1, "session.step.started", "");
    report(&mut app, &peer, 1, "ACCEPTED #2.1: README:1");
    event(
        &mut app,
        &asker,
        2,
        "session.text.ended",
        "NOTE #1.1 ASK #2.1: Check README",
    );
    let (id, _) = operation(&mut app);
    app.apply(Event::Completed(id, Err("Disconnected".into())));
    let (lookup, Operation::InspectMail { message, .. }) = operation(&mut app) else {
        panic!()
    };
    finish(&mut app, lookup, Outcome::Mail(MailRead::Unknown));
    let mut restored: Run =
        serde_json::from_value(serde_json::to_value(run(&app)).unwrap()).unwrap();
    restored.restore();
    assert_eq!(restored.mail_state(1), Some(MailState::Unconfirmed));
    app.sessions[0].swarm.run = Some(Arc::new(restored));
    app.reconnect_swarm(0);
    let mut lookups = 0;
    for (id, cmd) in app.commands() {
        if let Command::Swarm(op) = cmd {
            match *op {
                Operation::InspectMail {
                    message: ref actual,
                    ..
                } => {
                    assert_eq!(*actual, message);
                    lookups += 1;
                    finish(
                        &mut app,
                        id,
                        Outcome::Mail(MailRead::Finished {
                            succeeded: true,
                            reply: "answered".into(),
                            answers: vec!["NOTE #2.1 ANSWER #1.1 @1: README:1".into()],
                        }),
                    );
                }
                Operation::Reconnect { .. } => {}
                other => panic!("restored work was replayed: {other:?}"),
            }
        }
    }
    assert_eq!(lookups, 1);
    assert_eq!(run(&app).workers[1].report, "ACCEPTED #2.1: README:1");
    assert_eq!(
        run(&app)
            .messages()
            .filter(|m| m.reply_to == Some(1))
            .count(),
        1
    );
}

#[test]
fn an_open_question_does_not_keep_a_run_alive_when_no_other_explorer_can_answer() {
    let mut app = planned(&[&[], &[]], 0, 2);
    let [(_, a, _), (_, b, _)] = admit(&mut app);
    report(&mut app, &b, 1, "BLOCKED #2.1: checkout unavailable");
    event(&mut app, &a, 1, "session.step.started", "");
    event(
        &mut app,
        &a,
        1,
        "session.text.ended",
        "NOTE #1.1 ASK ANY: Who can check the flag?",
    );
    assert!(app.commands().is_empty());
    assert_eq!(
        run(&app).messages().next().unwrap().work,
        Some(MailState::Unavailable)
    );
    report(&mut app, &a, 2, "ACCEPTED #1.1: cli.rs:31");
    let (id, Operation::GroupReport { .. }) = operation(&mut app) else {
        panic!()
    };
    finish(
        &mut app,
        id,
        Outcome::Confirmation(Role::Explore, "Result".into()),
    );
    assert!(!run(&app).active());
}

#[test]
fn stop_interrupts_an_admitted_followup_even_before_its_first_execution_event() {
    let mut app = planned(&[&[], &[]], 0, 2);
    let [(_, a, _), (_, b, _)] = admit(&mut app);
    event(&mut app, &a, 1, "session.step.started", "");
    report(&mut app, &b, 1, "ACCEPTED #2.1: original report");
    event(
        &mut app,
        &a,
        2,
        "session.text.ended",
        "NOTE #1.1 ASK #2.1: Check the flag",
    );
    let (send, _) = operation(&mut app);
    app.stop_swarm(0);
    assert!(app
        .commands()
        .iter()
        .any(|(_, cmd)| matches!(cmd,Command::Cancel(k) if k==&b)));
    finish(&mut app, send, Outcome::QuestionsSent);
    assert!(!run(&app).active());
    assert_eq!(
        run(&app).workers[1].report,
        "ACCEPTED #2.1: original report"
    );
    assert!(app
        .commands()
        .iter()
        .all(|(_, c)| !matches!(c, Command::Swarm(_))));
}

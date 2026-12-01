use super::{
    scheduling::{admit, event, planned, report},
    *,
};

pub(super) fn operation(app: &mut Workspace) -> (u64, Operation) {
    let mut ops = app
        .commands()
        .into_iter()
        .filter_map(|(id, cmd)| match cmd {
            Command::Swarm(op) => Some((id, *op)),
            Command::SwarmAssignment(..) => panic!("unexpected worker assignment"),
            _ => None,
        });
    let op = ops.next().expect("expected a swarm operation");
    assert!(
        ops.next().is_none(),
        "unexpected additional swarm operation"
    );
    op
}

fn post(app: &mut Workspace, key: &SessionKey, number: usize, text: &str) {
    event(app, key, number, "session.text.ended", text);
}

fn complete(app: &mut Workspace, id: u64, outcome: Outcome) {
    app.apply(Event::Completed(id, Ok(Reply::Swarm(Box::new(outcome)))));
}

#[test]
fn only_the_addressed_explorer_gets_steered_and_peers_can_read_without_releasing_a_writer() {
    let mut app = planned(&[&[], &[], &[], &[2]], 1, 4);
    let [(_, a, roster), (_, b, _), (_, c, _)] = admit(&mut app);
    assert!(roster.contains("#2.1: Task 1") && roster.contains("NOTE #1.1 ASK #N.A:"));
    for key in [&a, &b, &c] {
        event(&mut app, key, 1, "session.step.started", "");
    }
    let question = "NOTE #1.1 ASK #2.1: Which flag overrides the default?";
    event(&mut app, &a, 1, "session.text.delta", question);
    post(&mut app, &a, 1, "NOTE #2.1 ASK #3.1: spoofed\nNOTE #1.9 ASK #2.1: stale\nNOTE #1.1 ANSWER #2.9: stale recipient\nNOTE #1.1 ASK #4.1: writer\nNOTE #1.1 ASK #1.1: self");
    post(&mut app, &a, 2, "NOTE #1.1 CLAIM: Trace config defaults");
    assert!(app.commands().is_empty());
    post(&mut app, &a, 3, question);
    let (
        receipt,
        Operation::Notebook {
            child,
            text,
            revision,
            ..
        },
    ) = operation(&mut app)
    else {
        panic!()
    };
    assert_eq!(child, b);
    assert_eq!(revision, 2);
    assert!(
        text.contains("Claim: Trace config defaults")
            && text.contains("Question for #2.1: Which flag")
    );
    post(&mut app, &a, 3, question);
    complete(&mut app, receipt, Outcome::NotebookSent);
    assert!(app.commands().is_empty());

    post(&mut app, &c, 4, "NOTE #3.1 READ");
    let (receipt, Operation::Notebook { child, text, .. }) = operation(&mut app) else {
        panic!()
    };
    assert_eq!(child, c);
    assert!(text.contains("#1.1 · Claim: Trace config defaults"));
    complete(&mut app, receipt, Outcome::NotebookSent);
    post(
        &mut app,
        &b,
        5,
        "NOTE #2.1 ANSWER #1.1: cli.rs:31 overrides it\nACCEPTED #2.1: not final",
    );
    let (receipt, Operation::Notebook { child, text, .. }) = operation(&mut app) else {
        panic!()
    };
    assert_eq!(child, a);
    assert!(text.contains("#2.1 · Answer for #1.1: cli.rs:31"));
    complete(&mut app, receipt, Outcome::NotebookSent);
    assert!(app.commands().is_empty());
    report(&mut app, &b, 6, "ACCEPTED #2.1: verified cli.rs:31");
    let [(3, _, prompt)] = admit(&mut app) else {
        panic!()
    };
    assert!(prompt.contains("#2.1 Task 1: verified cli.rs:31") && !prompt.contains("not final"));
}

#[test]
fn queued_peers_pick_up_notes_in_their_assignment_and_snapshots_reconcile_only_unsent_pages() {
    let mut app = planned(&[&[], &[], &[]], 0, 2);
    let [(_, a, _), (_, b, _)] = admit(&mut app);
    for key in [&a, &b] {
        event(&mut app, key, 1, "session.step.started", "");
    }
    post(&mut app, &a, 1, "NOTE #1.1 ASK #3.1: Trace the config flag");
    let queued_question = |app: &Workspace| {
        app.sessions[0]
            .swarm
            .run
            .as_ref()
            .unwrap()
            .messages()
            .find(|m| m.id == MessageId::Note(1))
            .unwrap()
            .status
    };
    assert_eq!(queued_question(&app), MessageStatus::Posted);
    let question = "NOTE #1.1 ASK #2.1: Verify the loader";
    post(&mut app, &a, 2, question);
    let (receipt, Operation::Notebook { revision, text, .. }) = operation(&mut app) else {
        panic!()
    };
    let restore = |app: &Workspace| {
        let bytes = serde_json::to_vec(&app.sessions[0].swarm.run).unwrap();
        let mut r: Run = serde_json::from_slice(&bytes).unwrap();
        r.restore();
        assert!(
            r.notebook_update(1).is_none(),
            "wait for running identity on reconnect"
        );
        let WorkerState::Child { turn, .. } = &mut r.workers[1].state else {
            panic!()
        };
        *turn = Turn::Running;
        r
    };
    let (ticket, recovered) = restore(&app).notebook_update(1).unwrap();
    assert_eq!((ticket.revision, recovered), (revision, text));
    complete(&mut app, receipt, Outcome::NotebookSent);
    assert!(restore(&app).notebook_update(1).is_none());
    report(&mut app, &a, 3, "ACCEPTED #1.1: loader.rs:3");
    let [(2, c, prompt)] = admit(&mut app) else {
        panic!()
    };
    assert!(prompt.contains("Question for #3.1: Trace the config flag"));
    assert_eq!(queued_question(&app), MessageStatus::InAssignment);
    event(&mut app, &c, 1, "session.step.started", "");
    post(&mut app, &c, 1, "NOTE #3.1 READ");
    assert!(
        app.commands().is_empty(),
        "no duplicate after seeding the assignment"
    );
}

#[test]
fn explorer_only_group_rejects_stale_synthesis_and_revises_one_lead_reply_after_retry() {
    let mut app = planned(&[&[], &[]], 0, 2);
    let [(_, a, _), (_, b, _)] = admit(&mut app);
    event(&mut app, &a, 1, "session.step.started", "");
    post(&mut app, &a, 1, "NOTE #1.1 FINDING: old-hypothesis");
    report(&mut app, &a, 2, "BLOCKED #1.1: could not read config");
    report(&mut app, &b, 1, "ACCEPTED #2.1: cli.rs:31 overrides config");
    let (stale, Operation::GroupReport { child, prompt, .. }) = operation(&mut app) else {
        panic!()
    };
    assert_eq!(child, b);
    assert!(prompt.contains("old-hypothesis") && prompt.contains("could not read config"));
    report(&mut app, &b, 2, "Follow-up: received the handoff.");
    let retry = |app: &mut Workspace, attempt| {
        assert!(app.retry_swarm_worker(0, 0));
        let [(id, Command::SwarmAssignment(_, text, _, _, next))]: [_; 1] =
            app.commands().try_into().unwrap()
        else {
            panic!()
        };
        assert_eq!(attempt, next);
        assert!(!text.contains("old-hypothesis"));
        app.apply(Event::Completed(id, Ok(Reply::Sent(None))));
    };
    retry(&mut app, 2);
    complete(
        &mut app,
        stale,
        Outcome::Confirmation(Role::Explore, "obsolete synthesis".into()),
    );
    assert!(app.sessions[0].conversation.entries.is_empty());
    event(&mut app, &a, 3, "session.step.started", "");
    post(
        &mut app,
        &a,
        3,
        "NOTE #1.1 FINDING: late-hypothesis\nNOTE #1.2 FINDING: check config.rs:17",
    );
    report(&mut app, &a, 4, "BLOCKED #1.2: missing fixture");
    let (id, Operation::GroupReport { prompt, .. }) = operation(&mut app) else {
        panic!()
    };
    assert!(!prompt.contains("hypothesis") && prompt.contains("check config.rs:17"));
    assert!(prompt.contains("ACCEPTED #2.1: cli.rs:31 overrides config"));
    complete(
        &mut app,
        id,
        Outcome::Confirmation(Role::Explore, "CLI confirmed; config unresolved.".into()),
    );
    let original = &app.sessions[0].conversation.entries[0];
    let anchor = (original.id.clone(), original.started_at);
    assert!(original.text.contains("#1 Task 0: Blocked"));
    retry(&mut app, 3);
    report(&mut app, &a, 5, "ACCEPTED #1.3: config.rs:17 is overridden");
    let (id, Operation::GroupReport { child, .. }) = operation(&mut app) else {
        panic!()
    };
    assert_eq!(child, a);
    complete(
        &mut app,
        id,
        Outcome::Confirmation(Role::Explore, "Both paths confirmed.".into()),
    );
    let [updated] = app.sessions[0].conversation.entries.as_slice() else {
        panic!("duplicate group report")
    };
    assert_eq!((updated.id.clone(), updated.started_at), anchor);
    assert!(updated.text.contains("Both paths confirmed.") && !updated.text.contains("Blocked"));
    assert!(app.sessions[0]
        .swarm
        .run
        .as_ref()
        .unwrap()
        .orchestrator_context()
        .contains("Both paths confirmed."));
    app.reconnect_swarm(0);
    assert!(app.commands().is_empty());
}

use super::{
    scheduling::{admit, event, planned, report},
    *,
};

fn run(app: &Workspace) -> &Run {
    app.sessions[0].swarm.run.as_ref().unwrap()
}

#[test]
fn a_page_receipt_only_covers_addressed_notes_actually_in_that_page() {
    let mut app = planned(&[&[], &[], &[], &[], &[]], 0, 5);
    let children = admit::<5>(&mut app);
    for (_, key, _) in children {
        event(&mut app, &key, 1, "session.step.started", "");
    }
    let r = Arc::make_mut(app.sessions[0].swarm.run.as_mut().unwrap());
    r.observe_notes(0, "NOTE #1.1 FINDING: Public evidence");
    for from in 0..4 {
        for n in 0..11 {
            r.observe_notes(
                from,
                &format!(
                    "NOTE #{}.1 ASK #5.1: Question {from}-{n}: {}",
                    from + 1,
                    "x".repeat(455)
                ),
            );
        }
    }
    let (page, text) = r.notebook_update(4).unwrap();
    assert!(text.contains("notes omitted"));
    r.notebook
        .as_mut()
        .unwrap()
        .finish_page(page.clone(), false);
    assert!(r.messages().any(|m| m.status == MessageStatus::Unconfirmed));
    r.observe_notes(1, "NOTE #2.1 CLAIM: unrelated to the outstanding request");
    assert_eq!(r.notebook_update(4), Some((page.clone(), text.clone())));
    r.observe_notes(2, "NOTE #3.1 ASK #5.1: Posted after dispatch");
    r.notebook.as_mut().unwrap().finish_page(page, true);
    let mut accepted = 0;
    for m in r.messages() {
        if m.to.is_some() && text.contains(m.text.as_ref()) {
            assert_eq!(m.status, MessageStatus::ServiceAccepted);
            accepted += 1;
        } else {
            assert_eq!(m.status, MessageStatus::Posted);
        }
    }
    assert!(accepted > 0 && accepted < 44);
    assert!(
        r.notebook_update(4).is_some(),
        "newer question still needs delivery"
    );
}

#[test]
fn reply_ids_disambiguate_concurrent_questions_and_survive_an_attempt_change() {
    let mut app = planned(&[&[], &[], &[]], 0, 3);
    let children = admit::<3>(&mut app);
    for (_, key, _) in &children {
        event(&mut app, key, 1, "session.step.started", "");
    }
    let r = Arc::make_mut(app.sessions[0].swarm.run.as_mut().unwrap());
    r.observe_notes(0, "NOTE #1.1 ASK #2.1: First?\nNOTE #1.1 ASK #2.1: Second?");
    r.observe_notes(2, "NOTE #3.1 ANSWER #1.1 @1: not addressed to me");
    r.observe_notes(
        1,
        "NOTE #2.1 ANSWER #3.1 @1: wrong author\nNOTE #2.1 ANSWER #1.1 @99: missing",
    );
    r.observe_notes(1, "NOTE #2.1 ANSWER #1.1 @2: Yes\nNOTE #2.1 ANSWER #1.1 @1: Yes\nNOTE #2.1 ANSWER #1.1: Unthreaded");
    r.observe_notes(1, "NOTE #2.1 ANSWER #1.1 @2: Yes");
    assert_eq!(r.message_count(), 5);
    let before: Vec<_> = r.messages().map(|m| (m.id, m.reply_to, m.at)).collect();
    assert_eq!(
        (before[2].1, before[3].1, before[4].1),
        (Some(2), Some(1), None)
    );
    report(&mut app, &children[0].1, 2, "BLOCKED #1.1: no fixture");
    assert!(app.retry_swarm_worker(0, 0));
    let mut restored: Run =
        serde_json::from_slice(&serde_json::to_vec(run(&app)).unwrap()).unwrap();
    restored.restore();
    assert!(restored.messages().all(|m| m.earlier_attempt));
    assert_eq!(
        before,
        restored
            .messages()
            .map(|m| (m.id, m.reply_to, m.at))
            .collect::<Vec<_>>()
    );
    assert!(!restored.assignment(2).text.contains("First?"));
}

#[test]
fn assignment_evidence_requires_a_matching_successful_admission() {
    let mut app = planned(&[&[], &[], &[1]], 1, 2);
    let [(0, reader, _), _] = admit(&mut app) else {
        panic!("expected both explorers")
    };
    report(
        &mut app,
        &reader,
        1,
        "ACCEPTED #1.1: cli.rs:31 has priority",
    );
    assert_eq!(run(&app).message_count(), 0);
    let [(_, writer, prompt)] = admit(&mut app);
    assert!(prompt.contains("cli.rs:31 has priority"));
    let [original]: [_; 1] = run(&app).messages().collect::<Vec<_>>().try_into().unwrap();
    assert_eq!(original.kind, MessageKind::Prerequisite);
    assert_eq!(original.status, MessageStatus::InAssignment);
    assert_eq!(original.text.as_ref(), "cli.rs:31 has priority");
    report(&mut app, &writer, 1, "BLOCKED #3.1: need a fixture");
    assert!(app.retry_swarm_worker(0, 2));
    let (id, _) = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::SwarmAssignment(_, _, _, _, 2)))
        .unwrap();
    app.apply(Event::Completed(id, Err("lost connection".into())));
    assert_eq!(run(&app).message_count(), 1);
    let first = run(&app).messages().next().unwrap();
    assert_eq!(first.id, original.id);
    assert!(first.earlier_attempt);
}

#[test]
fn old_snapshot_data_does_not_invent_post_times_or_recipients_receipts() {
    let app = planned(&[&[], &[]], 0, 2);
    let mut saved = serde_json::to_value(run(&app)).unwrap();
    saved["notebook"] = serde_json::json!({"round":0,"revision":1,"readers":{"1":{"requested":1,"sent":1}},
        "notes":[{"revision":1,"from":0,"attempt":1,"kind":{"Ask":[1,1]},"text":"Legacy question"}]});
    saved["handoffs"] =
        serde_json::json!([{"from":1,"to":0,"text":"Legacy finding","delivery":"Sending"}]);
    let mut restored: Run = serde_json::from_value(saved).unwrap();
    restored.restore();
    let [note, handoff]: [_; 2] = restored.messages().collect::<Vec<_>>().try_into().unwrap();
    assert_eq!((note.at, note.status), (None, MessageStatus::Posted));
    assert_eq!(
        (handoff.at, handoff.from.attempt, handoff.status),
        (None, None, MessageStatus::Unconfirmed)
    );
}

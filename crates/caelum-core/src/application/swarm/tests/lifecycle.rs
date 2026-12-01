use super::*;
use crate::application::{FeedSession, SessionBucket};
use crate::remote::{self, native::checkout_id};

fn running(remote_lead: bool) -> Workspace {
    let (mut app, _) = lead();
    let setup = pool::setup(&mut app);
    if remote_lead {
        app.sessions[0].scope.project = setup.pool[0].project.clone();
    }
    app.start_remote_swarm(0, "Review settings".into(), setup.clone())
        .unwrap();
    let plan = app.commands().pop().unwrap().0;
    let workers = pool::workers(&setup);
    app.apply(Event::Completed(
        plan,
        Ok(Reply::Swarm(Box::new(Outcome::Plan {
            title: None,
            base: "a".repeat(40),
            reader: None,
            workers,
        }))),
    ));
    for (id, _) in app.commands() {
        app.apply(Event::Completed(
            id,
            Ok(Reply::Swarm(Box::new(Outcome::Verified {
                reader: Model::default(),
                writer: Model::default(),
            }))),
        ));
    }
    let creates = app.commands();
    assert_eq!(creates.len(), 2);
    for (req, cmd) in creates {
        let Command::Swarm(op) = cmd else {
            panic!("expected provisioning")
        };
        let Operation::Create { lead, id, slot, .. } = *op else {
            panic!("expected a worker")
        };
        let project = format!("{}/{id}/explore", lead.scope.project);
        let key = SessionKey {
            scope: Scope {
                project: project.clone(),
                provider: Provider::OpenCode,
            },
            id: format!("ses_swarm{id}w{slot}"),
        };
        app.apply(Event::Completed(
            req,
            Ok(Reply::Swarm(Box::new(Outcome::Created {
                fresh: true,
                key,
                project: ProjectInfo {
                    name: "explore".into(),
                    path: project,
                },
                options: Default::default(),
            }))),
        ));
    }
    for (id, cmd) in app.commands() {
        assert!(matches!(cmd, Command::SwarmAssignment(..)));
        app.apply(Event::Completed(id, Ok(Reply::Done)));
    }
    for slot in 0..2 {
        let child = app.swarm_child(0, slot).unwrap();
        app.swarm_turn(child, Turn::Running);
    }
    app
}

fn run(app: &Workspace) -> &Run {
    app.sessions[0].swarm.run.as_ref().unwrap()
}

fn inventory(app: &mut Workspace, account: &str, machines: Vec<remote::Machine>) {
    app.list_machines();
    let (req, cmd) = app.commands().pop().unwrap();
    assert!(matches!(cmd, Command::Remote(remote::Operation::Inventory)));
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(remote::Outcome::Inventory(
            remote::Inventory {
                account: account.into(),
                machines,
            },
        ))),
    ));
}

#[test]
fn stopping_with_a_disconnected_worker_allows_archive_and_delete_without_its_ack() {
    let mut app = running(false);
    let alpha = run(&app).setup.pool[0].project.clone();
    let child = app.swarm_child(0, 0).unwrap();
    for event in app.native_connection_lost(&alpha) {
        app.apply(event);
    }
    assert!(app.sessions[0].swarm_active());
    app.archive(0, true);
    assert!(!app.sessions[0].archiving());
    app.reconnect_swarm(0);
    let (reconnect, cmd) = app.commands().pop().unwrap();
    assert!(matches!(cmd, Command::Swarm(o) if matches!(*o, Operation::Reconnect { .. })));

    app.stop_swarm(0);
    let cancels = app.commands();
    assert_eq!(cancels.len(), 1);
    assert!(
        matches!(&cancels[0].1, Command::Cancel(k) if checkout_id(&k.scope.project) == Some("beta"))
    );
    app.apply(Event::Completed(cancels[0].0, Err("VM link closed".into())));
    let key = app.sessions[child].key().unwrap();
    app.apply(Event::Completed(
        reconnect,
        Ok(Reply::Swarm(Box::new(Outcome::Reconnected {
            key,
            turn: Turn::Running,
            report: String::new(),
        }))),
    ));
    app.swarm_turn(child, Turn::Running);
    app.reconnect_swarm(0);
    assert!(matches!(
        run(&app).workers[0].state,
        WorkerState::Child {
            turn: Turn::Unconfirmed,
            ..
        }
    ));
    assert!(app.commands().is_empty());
    assert_eq!(
        app.session_bucket(&FeedSession::Local(0)),
        SessionBucket::Settled
    );

    app.archive(0, true);
    let (req, cmd) = app.commands().pop().unwrap();
    assert!(matches!(cmd, Command::Archive(key, true) if key.id == "ses_lead"));
    app.apply(Event::Completed(req, Ok(Reply::Done)));
    assert!(app.delete_archived_session(0));
    let (req, cmd) = app
        .commands()
        .into_iter()
        .find(|(_, cmd)| matches!(cmd, Command::DeleteSession(_)))
        .unwrap();
    assert!(matches!(cmd, Command::DeleteSession(key) if key.id == "ses_lead"));
    app.apply(Event::Completed(req, Ok(Reply::Done)));
    assert!(app.sessions[child].forgotten());
    assert!(app
        .snapshot()
        .sessions
        .iter()
        .all(|s| s.swarm.is_none() && s.origin.is_none()));
}

#[test]
fn confirmed_runner_loss_retires_only_its_work_until_the_last_vm_disappears() {
    let mut app = running(false);
    let alpha = app.remote.saved.checkouts["alpha"]
        .machine()
        .unwrap()
        .clone();
    let beta = app.remote.saved.checkouts["beta"]
        .machine()
        .unwrap()
        .clone();
    let r = Arc::make_mut(app.sessions[0].swarm.run.as_mut().unwrap());
    r.handoffs.push(Handoff {
        from: 1,
        to: 2,
        text: "Check the settings caller".into(),
        delivery: Delivery::Pending,
    });
    inventory(&mut app, "another-account", Vec::new());
    assert!(app.commands().is_empty());
    inventory(&mut app, "example", vec![beta.clone()]);
    let (read, cmd) = app.commands().pop().unwrap();
    assert!(
        matches!(cmd, Command::Remote(remote::Operation::InspectMachine(key)) if key == alpha.key)
    );
    app.apply(Event::Completed(read, Err("Network timed out".into())));
    assert!(run(&app).retired_runners.is_empty());
    assert!(app.can_open_vm_session("alpha") && !app.remote.jobs.contains_key("alpha"));
    inventory(&mut app, "example", vec![beta.clone()]);
    let stale = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(
        stale,
        Ok(Reply::Remote(remote::Outcome::Machine(alpha.clone()))),
    ));
    assert!(run(&app).retired_runners.is_empty());
    assert!(app.commands().is_empty());
    inventory(&mut app, "example", vec![beta.clone()]);
    let req = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(
        req,
        Ok(Reply::Remote(remote::Outcome::Missing(alpha.key))),
    ));
    let child = app.swarm_child(0, 0).unwrap();
    app.swarm_turn(child, Turn::Running);
    let r = run(&app);
    assert!(r.active());
    assert_eq!(r.handoffs[0].delivery, Delivery::NotDelivered);
    assert!(matches!(
        r.workers[0].state,
        WorkerState::Child {
            turn: Turn::Interrupted,
            ..
        }
    ));
    assert!(matches!(
        r.workers[1].state,
        WorkerState::Child {
            turn: Turn::Running,
            ..
        }
    ));
    assert_eq!(r.workers[2].state, WorkerState::Stopped);
    assert_eq!(r.workers[3].state, WorkerState::Stopped);
    assert!(!app.retry_swarm_worker(0, 0));

    assert!(app.remove_remote("beta", Some(&beta.key)));
    let delete = app.commands().pop().unwrap().0;
    app.apply(Event::Completed(
        delete,
        Ok(Reply::Remote(remote::Outcome::Deleted(beta.key))),
    ));
    let r = run(&app);
    assert!(matches!(r.phase, Phase::Stopped { base: Some(_) }));
    assert!(r.workers.iter().all(|w| w.state.settled()));
    let report = r.confirmation_text(Role::Explore).unwrap();
    assert!(report.contains("saved findings") && report.contains("runner lost before acceptance"));
    assert_eq!(
        app.session_bucket(&FeedSession::Local(0)),
        SessionBucket::Settled
    );
    assert!(app.commands().is_empty());
}

#[test]
fn surviving_explorer_reports_the_missing_runner_even_if_synthesis_fails() {
    let mut app = running(false);
    let survivor = app.swarm_child(0, 1).unwrap();
    let key = app.sessions[survivor].key().unwrap();
    scheduling::event(
        &mut app,
        &key,
        1,
        "session.text.ended",
        "NOTE #2.1 FINDING: README.md:3 describes the new default",
    );
    let alpha = run(&app).setup.pool[0].project.clone();
    Arc::make_mut(app.sessions[0].swarm.run.as_mut().unwrap()).retire_runner(&alpha);
    scheduling::report(&mut app, &key, 2, "ACCEPTED #2.1: verified README.md:3");
    let (request, op) = notebook::operation(&mut app);
    assert!(
        matches!(op, Operation::GroupReport { child, prompt, .. } if child == key && prompt.contains("#1.1 Read A [runner lost before acceptance]"))
    );
    app.apply(Event::Completed(request, Err("Model unavailable".into())));
    let [group] = app.sessions[0].conversation.entries.as_slice() else {
        panic!()
    };
    assert!(
        group.text.contains("runner lost before acceptance")
            && group.text.contains("README.md:3 describes the new default")
    );
    assert!(!run(&app).active());
}

#[test]
fn a_powered_off_vm_lead_can_be_removed_locally_while_its_other_runner_is_interrupted() {
    let mut app = running(true);
    let mut alpha = app.remote.saved.checkouts["alpha"]
        .machine()
        .unwrap()
        .clone();
    app.power_remote("alpha", false);
    let (power, _) = app.commands().pop().unwrap();
    alpha.state = "archived".into();
    app.apply(Event::Completed(
        power,
        Ok(Reply::Remote(remote::Outcome::Machine(alpha))),
    ));
    assert!(matches!(run(&app).phase, Phase::Stopped { .. }));
    let cancels = app.commands();
    assert_eq!(cancels.len(), 1);
    assert!(
        matches!(&cancels[0].1, Command::Cancel(k) if checkout_id(&k.scope.project) == Some("beta"))
    );
    assert!(app.remove_offline_swarm(0));
    assert!(app.selected.is_none() && app.active_project.is_none());
    assert!(app.sessions[0].forgotten());
    assert!(app
        .snapshot()
        .sessions
        .iter()
        .all(|s| s.swarm.is_none() && s.origin.is_none()));
    assert!(!app.commands().iter().any(|(_, c)| matches!(
        c,
        Command::Archive(..)
            | Command::DeleteSession(_)
            | Command::Remote(remote::Operation::Delete(_))
    )));
    assert_eq!(app.remote.saved.checkouts.len(), 2);
}

#[test]
fn restoring_a_swarm_whose_checkouts_were_already_removed_settles_it_before_reconnect() {
    let mut saved = running(false).snapshot();
    saved.remote.checkouts.clear();
    let mut app = Workspace::default();
    app.enable_store("unused-swarm-test.json".into());
    let load = app.commands()[0].0;
    app.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(saved)))),
    ));
    assert!(matches!(run(&app).phase, Phase::Stopped { .. }));
    assert!(!app.sessions[0].swarm_active());
    app.reconnect_swarm(0);
    assert!(!app.commands().iter().any(|(_, c)| matches!(
        c,
        Command::Swarm(_) | Command::Cancel(_) | Command::SwarmAssignment(..)
    )));
}

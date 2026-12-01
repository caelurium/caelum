use super::*;

pub(super) fn workers(setup: &Setup) -> Vec<Worker> {
    let plan = ["Read A", "Read B", "Write A", "Write B"].into_iter().enumerate().map(|(n,title)| {
        serde_json::json!({"title": title, "brief": title, "acceptance": "Report the verified path",
            "depends_on": if n < 2 { vec![] } else { vec![1, 2] }})
    }).collect::<Vec<_>>();
    backend::assignments(&serde_json::to_string(&plan).unwrap(), setup).unwrap()
}

pub(super) fn setup(app: &mut Workspace) -> Setup {
    for node in ["alpha", "beta"] {
        let c=serde_json::from_value(serde_json::json!({
            "source":{"project":app.sessions[0].scope.project,"account":"example","repository":"example/project","base":"main"},
            "root":"/vm/project","opencode_runner":true,
            "phase":{"Ready":{"machine":{"key":{"host":"Boat","id":node,"account":"example"},"name":node,"state":"idle"},"branch":"main"}}
        })).unwrap();
        app.remote.saved.checkouts.insert(node.into(), c);
    }
    Setup {
        workers: 4,
        writers: 2,
        pool: app.swarm_runners(0),
        ..Default::default()
    }
}

#[test]
fn preflight_barrier_never_dispatches_to_a_partial_pool_or_the_local_lead() {
    let (mut app, lead) = lead();
    let mut setup = setup(&mut app);
    assert!(app
        .start_remote_swarm(0, "Check".into(), Setup::default())
        .is_err());
    setup.pool[0].writers = 0;
    assert!(app
        .start_remote_swarm(0, "Check".into(), setup.clone())
        .unwrap_err()
        .contains("1 more writer"));
    setup.pool[0].writers = 1;
    let stale = setup.pool[1].machine.id.clone();
    setup.pool[1].machine.id = "different".into();
    assert!(app
        .start_remote_swarm(0, "Check".into(), setup.clone())
        .is_err());
    setup.pool[1].machine.id = stale;
    app.start_remote_swarm(0, "Check".into(), setup.clone())
        .unwrap();
    let (req, op) = app.commands().pop().unwrap();
    assert!(
        matches!(op,Command::Swarm(o) if matches!(o.as_ref(),Operation::Plan{lead:k,..} if k==&lead))
    );
    app.apply(Event::Completed(
        req,
        Ok(Reply::Swarm(Box::new(Outcome::Plan {
            title: None,
            base: "a".repeat(40),
            reader: None,
            workers: workers(&setup),
        }))),
    ));
    let checks: Vec<_> = app
        .commands()
        .into_iter()
        .filter_map(|(n, c)| match c {
            Command::Swarm(o) => match *o {
                Operation::Verify { index, project, .. } => {
                    assert_eq!(project, setup.pool[index].project);
                    Some(n)
                }
                _ => panic!("dispatched before checks"),
            },
            _ => None,
        })
        .collect();
    assert_eq!(checks.len(), 2);
    app.apply(Event::Completed(
        checks[1],
        Ok(Reply::Swarm(Box::new(Outcome::Verified {
            reader: Model::default(),
            writer: Model::default(),
        }))),
    ));
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Swarm(_))));
    app.apply(Event::Completed(
        checks[0],
        Err("Runner is on another commit".into()),
    ));
    assert!(
        matches!(&app.sessions[0].swarm.run.as_ref().unwrap().phase,Phase::Failed(e) if e.contains("another commit"))
    );
    assert_eq!(app.sessions.len(), 1);
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Swarm(_) | Command::SwarmAssignment(..))));
}

#[test]
fn placement_survives_restart_and_never_overflows_a_role_onto_the_lead() {
    let (mut app, lead) = lead();
    let mut setup = setup(&mut app);
    setup.workers = 7;
    setup.writers = 3;
    setup.pool[0].readers = 3;
    setup.pool[1].writers = 2;
    app.start_remote_swarm(0, "Check".into(), setup).unwrap();
    let saved = serde_json::to_vec(&app.sessions[0].swarm.run).unwrap();
    let mut r: Run = serde_json::from_slice(&saved).unwrap();
    assert_eq!(
        (0..7)
            .map(|n| r.setup.placement(n).unwrap().name.as_str())
            .collect::<Vec<_>>(),
        ["alpha", "beta", "alpha", "alpha", "alpha", "beta", "beta"]
    );
    assert_ne!(r.owner(4, &lead).unwrap().id, lead.id);
    r.setup.pool[0].readers = 0;
    assert!(r.owner(3, &lead).is_none());
    r.setup.pool[0].readers = 3;
    r.handoffs.push(Handoff {
        from: 0,
        to: 6,
        text: "src/lib.rs:1".into(),
        delivery: Delivery::Sending,
    });
    r.restore();
    assert_eq!(r.handoffs[0].delivery, Delivery::Unconfirmed);
}

#[test]
fn overlapping_runner_edits_keep_both_patches_and_identify_both_writers() {
    let (mut app, _) = lead();
    let setup = setup(&mut app);
    let mut review = PoolReview::default();
    for (n, patch) in [(3, "+beta"), (2, "+alpha")] {
        let c = Changes {
            paths: [("settings".into(), vec![n])].into(),
            contributors: vec![(n, 1)],
            patch: patch.into(),
            ..Default::default()
        };
        review
            .completed
            .insert(setup.placement(n).unwrap().project.clone(), Ok(c));
    }
    let Review::Loaded(c) = review.finish(&setup) else {
        panic!("expected review");
    };
    assert_eq!(c.contributors, [(2, 1), (3, 1)]);
    assert_eq!(c.conflicts.len(), 1);
    assert!(["settings", "alpha #03", "beta #04"]
        .iter()
        .all(|s| c.conflicts[0].contains(s)));
    assert_eq!(c.runners[0].patch, "+alpha");
    assert_eq!(c.runners[1].patch, "+beta");
}

#[test]
fn suggested_vms_and_pool_balancing_match_worker_and_writer_counts() {
    assert_eq!(suggested_vms(1, 0), 1);
    assert_eq!(suggested_vms(4, 2), 1);
    assert_eq!(suggested_vms(5, 0), 2);
    assert_eq!(suggested_vms(4, 3), 2);
    assert_eq!(suggested_vms(12, 4), 3);
    assert_eq!(suggested_vms(64, 32), MAX_PROVISION_VMS);

    let (mut app, _) = lead();
    let mut s = setup(&mut app);
    s.workers = 11;
    s.writers = 3;
    s.balance_pool();
    assert!(s.check_capacity().is_ok());
    assert_eq!(s.pool[0].readers + s.pool[1].readers, 8);
    assert_eq!(s.pool[0].writers + s.pool[1].writers, 3);
}

#[test]
fn provision_swarm_runners_creates_opencode_runners_without_leaving_session() {
    use crate::remote::{Lifetime, Picker, Size, Source, VmProvider};
    let (mut app, _) = lead();
    let project = app.sessions[0].scope.project.clone();
    app.remote.picker = Some(Picker::Ready(Source {
        account: "acct".into(),
        project: project.clone(),
        repository: "example/caelum".into(),
        base: "main".into(),
        published_tip: Some("a".repeat(40)),
        publish: None,
        environment: None,
    }));
    let created = app.provision_swarm_runners(2, Size::Standard, Lifetime::Hour);
    assert_eq!(created.len(), 2);
    assert_eq!(app.selected, Some(0));
    for id in &created {
        let c = &app.remote.saved.checkouts[id];
        assert!(c.opencode_runner);
        assert_eq!(c.thread.provider, VmProvider::OpenCode);
    }
    let pending = app.provisioning_swarm_runners(0);
    assert_eq!(pending.len(), 2);
    assert!(matches!(app.remote.picker, Some(Picker::Ready(_))));
    assert!(!app
        .sidebar_sessions(None, "", false)
        .iter()
        .any(|row| matches!(row, crate::application::FeedSession::Vm { .. })));
}

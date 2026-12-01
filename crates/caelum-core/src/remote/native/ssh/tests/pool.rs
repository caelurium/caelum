use super::*;
use crate::{
    application::{
        swarm::{Delivery, Operation, Outcome, Phase, Review, Setup, Turn, WorkerState},
        Command as Op, Event, Provider, ProviderRuntime, Reply, Runtime, Scope, Store, Workspace,
    },
    opencode::OpenCodeProvider,
    remote::native::{Binding, Client, Notice, Status},
};
use std::{collections::BTreeMap, sync::mpsc, time::Instant};

#[test]
#[ignore = "run scripts/dev/smoke_swarm_pool.py"]
fn two_runner_pool_with_local_lead() {
    let base = PathBuf::from(std::env::var("CAELUM_POOL_FIXTURE").unwrap());
    let project = std::env::var("CAELUM_POOL_LEAD").unwrap();
    let live = std::env::var_os("CAELUM_POOL_BOAT_A").is_some();
    let io = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let boat = live.then(|| {
        io.block_on(async {
            let key = credentials::read().await.unwrap();
            Boat::authenticate(boat_sdk::Client::new(key.0.trim()).unwrap())
                .await
                .unwrap()
        })
    });
    let model = std::env::var("CAELUM_POOL_MODEL").unwrap_or_else(|_| "fixture/worker".into());
    let (wake, rx) = mpsc::channel();
    let wake_local = wake.clone();
    let mut providers = ProviderRuntime::default();
    providers.opencode = OpenCodeProvider::with_executable(
        providers.processes.clone(),
        providers.approvals.clone(),
        providers.questions.clone(),
        base.join("lead/opencode"),
    );
    let mut local = Runtime::with_providers(providers, move || {
        let _ = wake_local.send(());
    });
    let mut app = Workspace::default();
    let lead = app.new_session(Scope {
        provider: Provider::OpenCode,
        project: project.clone(),
    });
    app.sessions[lead].options.model = Some("fixture/planner".into());
    let mut lanes = BTreeMap::new();
    let (pids, control) = mpsc::channel();
    for node in ["A", "B"] {
        let dir = base.join(node);
        let machine = MachineId {
            host: Host::Boat,
            account: boat
                .as_ref()
                .map_or("fixture", |b| b.account.as_str())
                .into(),
            id: std::env::var(format!("CAELUM_POOL_BOAT_{node}")).unwrap_or_else(|_| node.into()),
        };
        let target = NativeTarget {
            machine: machine.clone(),
            repository: if live {
                "caelurium/caelum"
            } else {
                "example/project"
            }
            .into(),
            checkout_root: std::env::var("CAELUM_POOL_REMOTE_ROOT")
                .unwrap_or_else(|_| dir.join("project").to_str().unwrap().into()),
        };
        let binding = Binding::new(&format!("{node}/opencode"), &target).unwrap();
        let c=serde_json::from_value(serde_json::json!({
            "source":{"project":project,"account":machine.account,"base":"main","repository":target.repository},
            "opencode_runner":true,"root":target.checkout_root,"phase":{"Ready":{"branch":"main","machine":{"key":machine,"name":node,"state":"ready","auto_stop_unix":null}}}
        })).unwrap();
        app.remote.saved.checkouts.insert(node.into(), c);
        if let Some(b) = &boat {
            io.block_on(crate::remote::native::runner::prepare_runner(
                b,
                target.clone(),
            ))
            .unwrap();
        }
        let wake = wake.clone();
        let pids = pids.clone();
        let client = Client::with_tunnel(
            target.checkout_root.clone(),
            true,
            move || {
                let _ = wake.send(());
            },
            async move || {
                let tunnel = if live {
                    open(&target, &Store::default_path()).await?
                } else {
                    let endpoint = serde_json::from_slice(
                        &fs::read(dir.join("endpoint.json")).map_err(|e| e.to_string())?,
                    )
                    .map_err(|e| e.to_string())?;
                    connect(
                        dir.join("client"),
                        Endpoint::new(endpoint)?,
                        &target.repository,
                        &target.checkout_root,
                    )
                    .await?
                };
                if node == "B" {
                    let _ = pids.send(tunnel.child.id().unwrap());
                }
                Ok(tunnel)
            },
        )
        .unwrap();
        lanes.insert(node, (binding, client, false));
    }
    let (mut started, mut sent, mut cut, mut detached, mut restored, mut reviewed) =
        (false, None, false, false, false, false);
    let (mut retries, mut auditing, mut audited) = (0, false, false);
    let before = std::process::Command::new("git")
        .args(["-C", &project, "worktree", "list", "--porcelain"])
        .output()
        .unwrap()
        .stdout;
    let deadline = Instant::now() + Duration::from_secs(if live { 700 } else { 100 });
    loop {
        for (node, (binding, client, connected)) in &mut lanes {
            for notice in client.drain() {
                match notice {
                    Notice::Status(Status::Connected) => {
                        *connected = true;
                        if detached && *node == "B" {
                            restored = true;
                            app.native_connected(&binding.project);
                        }
                    }
                    Notice::Status(Status::Disconnected(e)) => {
                        assert!(
                            cut && *node == "B" && !restored,
                            "unexpected disconnect from {node}: {e}"
                        );
                        if detached {
                            if e.contains("timed out") && retries < 2 {
                                retries += 1;
                                client.reconnect();
                                continue;
                            }
                            panic!("Reauthorization failed: {e}");
                        }
                        detached = true;
                        *connected = false;
                        for e in app.native_connection_lost(&binding.project) {
                            app.apply(e);
                        }
                        let run = app.sessions[lead].swarm.run.as_ref().unwrap();
                        assert!(run
                            .workers
                            .iter()
                            .enumerate()
                            .filter(|(n, _)| run.setup.placement(*n).unwrap().name == "A")
                            .all(|(_, w)| !matches!(
                                w.state,
                                WorkerState::Child {
                                    turn: Turn::Unconfirmed,
                                    ..
                                }
                            )));
                    }
                    Notice::Event(e) => {
                        if let Event::Completed(u64::MAX, result) = &*e {
                            let Ok(Reply::History(page)) = result else {
                                panic!("Could not read the destination history");
                            };
                            let run = app.sessions[lead].swarm.run.as_ref().unwrap();
                            let users: Vec<_> =
                                page.data.iter().filter(|m| m["type"] == "user").collect();
                            assert_eq!(users.len(),2,"Expected one assignment and one handoff in the writer’s durable history");
                            assert!(users
                                .iter()
                                .any(|m| m["id"] == format!("msg_swarm{}h0w3", run.id)));
                            audited = true;
                            continue;
                        }
                        if *node == "B"
                            && !cut
                            && matches!(&*e,Event::Completed(n,Ok(Reply::Swarm(o))) if sent==Some(*n)&&matches!(**o,Outcome::Handoff(true)))
                        {
                            cut = true;
                            rustix::process::kill_process(
                                rustix::process::Pid::from_raw(
                                    control.recv_timeout(Duration::from_secs(2)).unwrap() as i32,
                                )
                                .unwrap(),
                                rustix::process::Signal::KILL,
                            )
                            .unwrap();
                            continue;
                        }
                        if let Some(mut e) = binding.incoming(*e) {
                            app.merge_broker_event(Some(&binding.project), &mut e);
                            app.apply(e);
                        }
                    }
                    _ => {}
                }
            }
        }
        for mut e in local.drain() {
            app.merge_broker_event(None, &mut e);
            app.apply(e);
        }
        if !started && lanes.values().all(|(_, _, connected)| *connected) {
            let mut setup = Setup {
                workers: 4,
                writers: 2,
                pool: app.swarm_runners(lead),
                ..Default::default()
            };
            setup.default_model.id = Some(model.clone());
            app.start_remote_swarm(lead,"Read README.md on both runners. Each writer creates and verifies only its own marker file. Use the task numbers supplied for handoffs.".into(),setup).unwrap();
            started = true;
        }
        for (id, mut cmd) in app.commands() {
            if !matches!(
                cmd,
                Op::Start(..)
                    | Op::Swarm(_)
                    | Op::SwarmAssignment(..)
                    | Op::Choices(_)
                    | Op::Resume(_)
                    | Op::Inbox(_)
                    | Op::List(_)
                    | Op::Details(_)
                    | Op::History(..)
                    | Op::Shells(_)
            ) {
                continue;
            }
            let p = Binding::owner(&mut cmd).unwrap().clone();
            if p == project {
                assert!(
                    !matches!(cmd,Op::Swarm(ref op) if !matches!(**op,Operation::Plan{..} | Operation::Confirm{..}))
                );
                assert!(!matches!(cmd, Op::SwarmAssignment(..)));
                local.submit(id, cmd).unwrap();
            } else {
                let node = crate::remote::native::checkout_id(&p).unwrap();
                let (binding, client, _) = lanes.get(node).unwrap();
                if matches!(&cmd,Op::Swarm(o) if matches!(**o,Operation::Handoff{lookup:false,..}))
                {
                    assert!(sent.replace(id).is_none(), "duplicate handoff");
                }
                if let Err(e) = client.submit(id, binding.outgoing(cmd).unwrap()) {
                    app.apply(Event::Completed(id, Err(e)));
                }
            }
        }
        if let Some(run) = &app.sessions[lead].swarm.run {
            assert!(!matches!(run.phase, Phase::Failed(_)), "{:?}", run.phase);
            for w in &run.workers {
                assert!(
                    !matches!(
                        &w.state,
                        WorkerState::Failed(_)
                            | WorkerState::Child {
                                turn: Turn::Failed(_),
                                ..
                            }
                    ),
                    "{:?}",
                    w.state
                );
            }
            if restored
                && !reviewed
                && run
                    .handoffs
                    .iter()
                    .any(|h| h.from == 0 && h.to == 3 && h.delivery == Delivery::Delivered)
                && run.workers.iter().all(|w| {
                    matches!(
                        w.state,
                        WorkerState::Child {
                            turn: Turn::Complete,
                            ..
                        }
                    )
                })
                && run.handoffs.iter().any(|h| {
                    h.followup
                        .as_ref()
                        .is_some_and(|(_, s)| s.contains("POOL-RECEIVED"))
                })
            {
                reviewed = true;
                app.review_swarm(lead);
                continue;
            }
            match &app.sessions[lead].swarm.review {
                Review::Loaded(c) => {
                    assert_eq!(c.contributors, [(2, 1), (3, 1)]);
                    assert!(c.patch.contains("+CHECKED-A") && c.patch.contains("+CHECKED-B"));
                    assert!(c.conflicts.is_empty());
                    if audited
                        && run.explorer_confirmation.is_some()
                        && (live
                            || run.workers[2].evidence_detail()
                                == Some("read pool-A.txt and verified CHECKED-A"))
                    {
                        if !live {
                            assert!(run.workers[1].report.starts_with("ACCEPTED #2.1"));
                            assert!(run.workers[3].report.starts_with("ACCEPTED #4.1"));
                            let reports: Vec<_> = app.sessions[lead]
                                .conversation
                                .entries
                                .iter()
                                .filter(|entry| entry.text.contains("**Explorer group report**"))
                                .collect();
                            assert_eq!(reports.len(), 1);
                            assert!(reports[0].text.contains("Both explorers verified"));
                            use crate::application::swarm::{
                                MessageId, MessageKind, MessageStatus,
                            };
                            let messages: Vec<_> = run.messages().collect();
                            let question = messages
                                .iter()
                                .find(|m| m.kind == MessageKind::Question)
                                .unwrap();
                            assert_eq!(question.status, MessageStatus::ServiceAccepted);
                            assert!(messages.iter().any(|m| m.kind == MessageKind::Answer
                                && m.reply_to.map(MessageId::Note) == Some(question.id)));
                            assert!(messages.iter().any(|m| m.kind == MessageKind::Prerequisite
                                && m.from.slot == 1
                                && m.to.is_some_and(|p| p.slot == 2)));
                            let handoffs: Vec<_> = messages
                                .iter()
                                .filter(|m| m.kind == MessageKind::Handoff)
                                .collect();
                            assert_eq!(handoffs.len(), 1);
                            assert_eq!(handoffs[0].status, MessageStatus::ServiceAccepted);
                        }
                        break;
                    }
                    if !auditing {
                        let (binding, client, _) = &lanes["B"];
                        let key = run.workers[3].state.key().unwrap().clone();
                        client
                            .submit(u64::MAX, binding.outgoing(Op::History(key, None)).unwrap())
                            .unwrap();
                        auditing = true;
                    }
                }
                Review::Failed(e) => panic!("{e}"),
                _ => {}
            }
            assert!(
                Instant::now() < deadline,
                "cut={cut} restored={restored} activity={:?} handoffs={:?}",
                run.activity,
                run.handoffs
            );
        } else {
            assert!(Instant::now() < deadline);
        }
        let _ = rx.recv_timeout(Duration::from_millis(25));
    }
    assert_eq!(
        before,
        std::process::Command::new("git")
            .args(["-C", &project, "worktree", "list", "--porcelain"])
            .output()
            .unwrap()
            .stdout
    );
    assert!(app
        .sessions
        .iter()
        .filter(|s| s.swarm_worker())
        .all(|s| crate::remote::native::runner_project(&s.scope.project)));
}

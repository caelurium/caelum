use super::*;
use crate::{
    application::{
        swarm::{Phase, Review, Role, Setup, Turn, WorkerState},
        Command as Op, Event, Provider, Scope, Workspace,
    },
    remote::native::{Binding, Client, Notice, Status},
};
use std::sync::mpsc;
use std::time::Instant;

#[test]
#[ignore = "run scripts/dev/smoke_runner_swarm.py"]
fn runner_swarm_over_ssh() {
    let fixture = PathBuf::from(std::env::var_os("CAELUM_NATIVE_SSH_FIXTURE").unwrap());
    let root = std::env::var("CAELUM_NATIVE_SSH_ROOT").unwrap();
    let target = NativeTarget {
        machine: MachineId {
            host: Host::Boat,
            account: "fixture".into(),
            id: "vm".into(),
        },
        repository: "example/project".into(),
        checkout_root: root.clone(),
    };
    drive(target, "fixture/smoke".into(), Some(fixture))
}

#[test]
#[ignore = "requires a running Boat VM, verified checkout and configured VM model"]
fn live_boat_runner_swarm() {
    let arg = |key| std::env::var(key).expect(key);
    let target = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let key = credentials::read().await.unwrap();
            let boat = Boat::authenticate(boat_sdk::Client::new(key.0.trim()).unwrap())
                .await
                .unwrap();
            let target = NativeTarget {
                machine: MachineId {
                    host: Host::Boat,
                    account: boat.account.clone(),
                    id: arg("CAELUM_TEST_BOAT_VM"),
                },
                repository: arg("CAELUM_TEST_BOAT_REPO"),
                checkout_root: arg("CAELUM_TEST_BOAT_ROOT"),
            };
            crate::remote::native::runner::prepare_runner(&boat, target.clone())
                .await
                .unwrap();
            target
        });
    drive(target, arg("CAELUM_TEST_BOAT_MODEL"), None)
}

fn drive(target: NativeTarget, model: String, fixture: Option<PathBuf>) {
    let binding = Binding::new("machine/opencode", &target).unwrap();
    let (wake, rx) = mpsc::channel();
    let (pids, pid) = mpsc::channel();
    let dir = fixture.clone();
    let mut client = Client::with_tunnel(
        target.checkout_root.clone(),
        true,
        move || {
            let _ = wake.send(());
        },
        async move || {
            let tunnel = if let Some(dir) = &dir {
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
            } else {
                open(&target, &crate::application::Store::default_path()).await?
            };
            let _ = pids.send(tunnel.child.id().unwrap());
            Ok(tunnel)
        },
    )
    .unwrap();
    let mut app = Workspace::default();
    let lead = app.new_session(Scope {
        project: binding.project.clone(),
        provider: Provider::OpenCode,
    });
    app.sessions[lead].options.model = Some(model.clone());
    let (mut started, mut cut, mut resumed, mut reviewed) = (false, false, false, false);
    let deadline = Instant::now() + Duration::from_secs(if fixture.is_some() { 100 } else { 420 });
    let goal = if fixture.is_some() {
        "Inspect and edit the example."
    } else {
        "A two-worker transport check. Reader: inspect the first heading of README.md and report it. Writer: create only checked.txt, containing exactly the line 'Remote edit verified' and a newline. Verify the contents with grep -Fx 'Remote edit verified' checked.txt and report the result. No commits."
    };
    let mut approved = false;
    let mut disconnected = false;
    let mut retried = false;
    loop {
        for notice in client.drain() {
            match notice {
                Notice::Status(Status::Connected) if !started => {
                    app.start_swarm(
                        lead,
                        goal.into(),
                        Setup {
                            workers: 2,
                            writers: 1,
                            default_model: crate::application::swarm::Model {
                                id: Some(model.clone()),
                                effort: None,
                            },
                            ..Default::default()
                        },
                    )
                    .unwrap();
                    started = true;
                }
                Notice::Status(Status::Connected) => {
                    resumed = true;
                    app.native_connected(&binding.project);
                    if let Some(fixture) = &fixture {
                        fs::write(fixture.join("reconnected"), "ready").unwrap();
                    }
                }
                Notice::Status(Status::Disconnected(e)) => {
                    if cut && disconnected && !resumed && !retried && e.contains("timed out") {
                        retried = true;
                        client.reconnect();
                        continue;
                    }
                    assert!(cut && !disconnected, "SSH reconnect failed: {e}");
                    disconnected = true;
                    for e in app.native_connection_lost(&binding.project) {
                        app.apply(e);
                    }
                }
                Notice::Event(e) => {
                    if let Some(mut e) = binding.incoming(*e) {
                        app.merge_broker_event(Some(&binding.project), &mut e);
                        let recovered = resumed
                            && matches!(&e,Event::Approvals(prompts) if !prompts.is_empty());
                        app.apply(e);
                        if fixture.is_some() && recovered && !approved {
                            let p = app.approvals[0].clone();
                            assert!(p.project_path.ends_with("/worker-02"));
                            app.approve(p, caelum_protocol::ApprovalDecision::AllowOnce);
                            approved = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if started {
            for (id, op) in app.commands() {
                if matches!(
                    op,
                    Op::Start(..)
                        | Op::Approve(..)
                        | Op::Swarm(_)
                        | Op::SwarmAssignment(..)
                        | Op::Resume(_)
                        | Op::Choices(_)
                        | Op::History(..)
                        | Op::Inbox(_)
                        | Op::Shells(_)
                        | Op::List(_)
                        | Op::Details(_)
                ) {
                    if let Op::SwarmAssignment(..) = op {
                        assert!(!cut, "assignment replay");
                    }
                    let cmd = binding.outgoing(op).unwrap();
                    if let Err(e) = client.submit(id, cmd) {
                        app.apply(Event::Completed(id, Err(e)));
                    }
                }
            }
            let run = app.sessions[lead].swarm.run.as_ref().unwrap();
            assert!(!matches!(run.phase, Phase::Failed(_)), "{:?}", run.phase);
            for w in &run.workers {
                assert!(
                    !matches!(
                        w.state,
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
            assert!(
                cut || run.workers.is_empty() || !run.workers.iter().all(|w| w.state.settled()),
                "The workers finished before the SSH interruption"
            );
            if !cut
                && (fixture.is_none() || app.swarm_input_count(lead) == 1)
                && run.workers.len() == 2
                && run.workers.iter().all(|w| {
                    matches!(
                        w.state,
                        WorkerState::Child {
                            turn: Turn::Running,
                            ..
                        }
                    )
                })
            {
                cut = true;
                rustix::process::kill_process(
                    rustix::process::Pid::from_raw(pid.recv().unwrap() as i32).unwrap(),
                    rustix::process::Signal::KILL,
                )
                .unwrap();
            }
            if resumed
                && run
                    .activity
                    .last()
                    .is_some_and(|a| a.text.starts_with("Could not reconnect:"))
            {
                panic!("{}", run.activity.last().unwrap().text);
            }
            if resumed
                && !reviewed
                && run.workers.iter().all(|w| {
                    matches!(
                        w.state,
                        WorkerState::Child {
                            turn: Turn::Complete,
                            ..
                        }
                    )
                })
            {
                for w in &run.workers {
                    let key = w.state.key().unwrap();
                    assert!(key
                        .scope
                        .project
                        .starts_with(&format!("{}/{}/", binding.project, run.id)));
                    assert!(!w.report.trim().is_empty());
                    if fixture.is_some() {
                        assert!(w.report.contains(if w.role == Role::Write {
                            "Remote edit verified"
                        } else {
                            "Example workspace"
                        }));
                    }
                }
                app.review_swarm(lead);
                reviewed = true;
                continue;
            }
            match &app.sessions[lead].swarm.review {
                Review::Loaded(c) => {
                    assert_eq!(c.contributors, [(1, 1)]);
                    assert!(c.patch.contains("+Remote edit verified"));
                    break;
                }
                Review::Failed(e) => panic!("{e}"),
                _ => {}
            }
            assert!(
                Instant::now() < deadline,
                "cut={cut}, reconnected={resumed}, review={reviewed}; worker states: {:?}; activity: {:?}",
                run.workers.iter().map(|w|&w.state).collect::<Vec<_>>(),
                run.activity
            );
        } else {
            assert!(Instant::now() < deadline, "no SSH connection");
        }
        let _ = rx.recv_timeout(Duration::from_millis(15));
    }
    if let Some(fixture) = fixture {
        assert!(!fixture.join("Runner's checkout/checked.txt").exists());
        assert!(
            approved,
            "expected the writer's pending permission after reconnect"
        );
    }
}

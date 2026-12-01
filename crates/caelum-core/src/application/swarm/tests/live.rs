use super::super::*;
use crate::{
    application::{Command, Event, Provider, ProviderRuntime, Runtime, Scope, Store, Workspace},
    opencode::OpenCodeProvider,
    worktrees::WorktreeClient,
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

#[test]
#[ignore = "run scripts/dev/smoke_opencode_swarm.py with OpenCode V2 installed"]
fn real_opencode_swarm_with_loopback_models() {
    let executable =
        std::env::var("CAELUM_SWARM_SMOKE_SERVER").expect("use the isolated smoke runner");
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let path = project.to_str().unwrap();
    changes::git(path, &["init", "-q"]).unwrap();
    std::fs::write(project.join("README.md"), "Example workspace\n").unwrap();
    changes::git(path, &["add", "."]).unwrap();
    changes::git(path, &["commit", "-qm", "Example base"]).unwrap();
    let runtime = || {
        let mut providers = ProviderRuntime::default();
        providers.opencode = OpenCodeProvider::with_executable(
            providers.processes.clone(),
            providers.approvals.clone(),
            providers.questions.clone(),
            &executable,
        );
        providers.worktrees = WorktreeClient::new(temp.path().to_owned());
        let (wake, rx) = mpsc::channel();
        let rt = Runtime::with_providers(providers, move || {
            let _ = wake.send(());
        });
        (rt, rx)
    };
    let (mut rt, rx) = runtime();
    let mut app = Workspace::default();
    app.enable_store(temp.path().join("live-workspace.json"));
    let lead = app.new_session(Scope {
        project: path.into(),
        provider: Provider::OpenCode,
    });
    app.sessions[lead].options.model = Some("fixture/planner".into());
    let setup = Setup {
        workers: 50,
        concurrency: 50,
        writers: 2,
        writer_model: Model {
            id: Some("fixture/writer".into()),
            effort: None,
        },
        ..Default::default()
    };
    app.start_swarm(
        lead,
        "Review the example repository and update the two guides.".into(),
        setup,
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(110);
    let mut peak = 0;
    let mut snapshot = None;
    loop {
        for (id, command) in app.commands() {
            if matches!(
                command,
                Command::Load(_)
                    | Command::Save(..)
                    | Command::Start(..)
                    | Command::Swarm(_)
                    | Command::SwarmAssignment(..)
                    | Command::Send(..)
                    | Command::Resume(_)
                    | Command::Shells(_)
                    | Command::Inbox(_)
            ) {
                if let Err(e) = rt.submit(id, command) {
                    app.apply(Event::Completed(id, Err(e)));
                }
            }
        }
        for event in rt.drain() {
            app.apply(event);
        }
        let run = app.sessions[lead].swarm.run.as_ref().unwrap();
        if let Phase::Failed(e) = &run.phase {
            panic!("planning: {e}")
        }
        let mut running = 0;
        let mut done = 0;
        for w in &run.workers {
            match &w.state {
                WorkerState::Child {
                    turn: Turn::Running,
                    ..
                } => running += 1,
                WorkerState::Child {
                    turn: Turn::Complete,
                    ..
                } => done += 1,
                WorkerState::Failed(e)
                | WorkerState::Child {
                    turn: Turn::Failed(e),
                    ..
                } => panic!("worker {}: {e}", w.title),
                _ => {}
            }
        }
        peak = peak.max(running);
        if running == 50 && snapshot.is_none() {
            snapshot = Some(app.snapshot());
        }
        if done == 50 {
            for w in &run.workers {
                assert!(
                    w.report.contains("Fixture report"),
                    "{}: {}",
                    w.title,
                    w.report
                );
            }
            assert_eq!(peak, 50, "expected simultaneous OpenCode executions");
            let reader_models: std::collections::HashSet<_> = run
                .workers
                .iter()
                .filter(|w| w.role == Role::Explore)
                .map(|w| w.model.id.as_deref())
                .collect();
            assert_eq!(
                reader_models,
                std::collections::HashSet::from([Some("fixture/reader")])
            );
            let paths: std::collections::HashSet<_> = run
                .workers
                .iter()
                .map(|w| &w.state.key().unwrap().scope.project)
                .collect();
            assert_eq!(paths.len(), 3);
            let writers: Vec<_> = run
                .workers
                .iter()
                .enumerate()
                .filter(|(_, w)| w.role == Role::Write)
                .map(|(n, w)| {
                    let dir = &w.state.key().unwrap().scope.project;
                    assert_eq!(w.model.id.as_deref(), Some("fixture/writer"));
                    assert!(
                        std::path::Path::new(dir)
                            .join(format!("guide-{n}.md"))
                            .is_file(),
                        "worker {n} did not write its guide"
                    );
                    (n, dir.clone(), branch(&run.id, Some(n)))
                })
                .collect();
            let changes = changes::review(path, run.base().unwrap(), &writers).unwrap();
            assert_eq!(changes.contributors, [(48, 1), (49, 1)]);
            assert!(changes.conflicts.is_empty());
            assert_eq!(changes::git(path, &["status", "--porcelain"]).unwrap(), "");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out, peak {peak}, running {running}, complete {done}"
        );
        let _ = rx.recv_timeout(Duration::from_millis(10));
    }
    drop(rt);
    let store = Store(temp.path().join("workspace.json"));
    store
        .save(&snapshot.expect("captured a live swarm"))
        .unwrap();
    let (mut rt, rx) = runtime();
    let mut restored = Workspace::default();
    restored.enable_store(store.0);
    let mut recovering = false;
    let mut confirmations = std::collections::HashSet::new();
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        for (id, command) in restored.commands() {
            match command {
                Command::Load(_) | Command::Save(..) | Command::Resume(_) => {
                    rt.submit(id, command).unwrap()
                }
                Command::Swarm(ref op) => {
                    match **op {
                        Operation::Reconnect { .. } => {}
                        Operation::GroupReport { .. } => {
                            assert!(
                                confirmations.insert(Role::Explore),
                                "duplicate group report on recovery"
                            );
                        }
                        Operation::Confirm { stage, .. } => {
                            assert!(
                                confirmations.insert(stage),
                                "duplicate lead report on recovery"
                            );
                        }
                        _ => panic!("Recovery replayed work: {op:?}"),
                    }
                    rt.submit(id, command).unwrap()
                }
                Command::SwarmAssignment(..) | Command::Start(..) | Command::Send(..) => {
                    panic!("Recovery replayed work: {command:?}")
                }
                _ => {}
            }
        }
        for event in rt.drain() {
            restored.apply(event);
        }
        if restored.restored() && !recovering {
            restored.reconnect_swarm(lead);
            recovering = true;
        }
        if let Some(run) = restored
            .sessions
            .get(lead)
            .and_then(|s| s.swarm.run.as_ref())
        {
            if run.workers.iter().all(|w| {
                matches!(
                    w.state,
                    WorkerState::Child {
                        turn: Turn::Complete,
                        ..
                    }
                ) && w.accepted()
                    && w.report.contains("Fixture report")
            }) && run.writer_confirmation.is_some()
            {
                assert_eq!(confirmations.len(), 2);
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "Could not reconcile completed workers after restart"
        );
        let _ = rx.recv_timeout(Duration::from_millis(10));
    }
}

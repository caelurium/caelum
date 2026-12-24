use super::*;

#[test]
#[ignore = "opt-in cost of a provider discovery burst on a busy command lane"]
fn discovery_backpressure_profile() {
    let mut app = Workspace::default();
    for _ in 0..48 {
        app.new_background_session(scope(Provider::OpenCode, "/project"));
    }
    for i in 0..220 {
        for provider in Provider::ALL {
            let s = scope(provider, &format!("/worktrees/task-{i}"));
            app.refresh_choices_for(s.clone());
            app.discover_sessions(s);
        }
    }
    let requests = app.commands();
    let blocked = Gate::default();
    let (tx, rx) = mpsc::channel();
    let mut runtime = Runtime::with_executor(
        {
            let gate = blocked.clone();
            Arc::new(move |_| {
                let _ = tx.send(());
                gate.wait();
                Ok(Reply::Done)
            })
        },
        Arc::new(|| {}),
    );
    let _release = Release(blocked, Gate::default());
    for i in 0..8 {
        runtime
            .submit(
                u64::MAX - i,
                Command::List(scope(Provider::Codex, "/project")),
            )
            .unwrap();
    }
    for _ in 0..8 {
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
    }
    let mut failed = 0;
    let start = std::time::Instant::now();
    for (id, command) in requests {
        if let Err(e) = runtime.submit(id, command) {
            failed += 1;
            app.apply(Event::Completed(id, Err(e)));
        }
    }
    eprintln!("rejected {failed} {:?}", start.elapsed());
    assert!(
        failed > 0,
        "the discovery burst must fill the normal mailbox"
    );
}

#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<bool>, std::sync::Condvar)>);

impl Gate {
    fn wait(&self) {
        let (lock, ready) = &*self.0;
        drop(
            ready
                .wait_while(lock.lock().unwrap(), |open| !*open)
                .unwrap(),
        );
    }

    fn release(&self) {
        let (lock, ready) = &*self.0;
        *lock.lock().unwrap() = true;
        ready.notify_all();
    }
}

struct Release(Gate, Gate);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.release();
        self.1.release();
    }
}

#[test]
fn history_and_controls_progress_while_background_workers_are_occupied() {
    let background = Gate::default();
    let history = Gate::default();
    let (entered, started) = mpsc::channel();
    let (wake, wakes) = mpsc::channel();
    let mut runtime = Runtime::with_executor(
        {
            let background = background.clone();
            let history = history.clone();
            Arc::new(move |command| {
                match command {
                    Command::Details(_) => {
                        entered.send(()).unwrap();
                        background.wait();
                    }
                    Command::History(key, _) if key.id == "blocked" => {
                        entered.send(()).unwrap();
                        history.wait();
                    }
                    _ => {}
                }
                Ok(Reply::Done)
            })
        },
        Arc::new(move || {
            let _ = wake.send(());
        }),
    );
    let release = Release(background, history);
    let key = SessionKey {
        scope: scope(Provider::OpenCode, "/project"),
        id: "selected".into(),
    };
    for id in 0..8 {
        runtime.submit(id, Command::Details(key.clone())).unwrap();
    }
    for _ in 0..8 {
        started.recv_timeout(Duration::from_secs(2)).unwrap();
    }
    let check = (|| {
        for (id, command) in [
            (10, Command::Resume(key.clone())),
            (11, Command::History(key.clone(), None)),
            (12, Command::Inbox(key.clone())),
        ] {
            runtime.submit(id, command).unwrap();
            wakes.recv_timeout(Duration::from_secs(2))?;
            assert!(
                matches!(runtime.drain().as_slice(), [Event::Completed(found, Ok(Reply::Done))] if *found == id)
            );
        }
        for id in 13..15 {
            runtime
                .submit(
                    id,
                    Command::History(
                        SessionKey {
                            id: "blocked".into(),
                            ..key.clone()
                        },
                        None,
                    ),
                )
                .unwrap();
        }
        for _ in 0..2 {
            started.recv_timeout(Duration::from_secs(2))?;
        }
        runtime.submit(15, Command::Cancel(key)).unwrap();
        wakes.recv_timeout(Duration::from_secs(2))?;
        Ok::<_, mpsc::RecvTimeoutError>(runtime.drain())
    })();
    drop(release);
    assert!(matches!(
        check.unwrap().as_slice(),
        [Event::Completed(15, Ok(Reply::Done))]
    ));
}

#[test]
fn saturated_command_lane_applies_backpressure_without_blocking_controls() {
    let background = Gate::default();
    let (entered, started) = mpsc::channel();
    let (wake, wakes) = mpsc::channel();
    let mut runtime = Runtime::with_executor(
        {
            let background = background.clone();
            Arc::new(move |command| {
                if matches!(command, Command::List(_)) {
                    let _ = entered.send(());
                    background.wait();
                }
                Ok(Reply::Done)
            })
        },
        Arc::new(move || {
            let _ = wake.send(());
        }),
    );
    let _release = Release(background, Gate::default());
    let list = || Command::List(scope(Provider::OpenCode, "/project"));
    for id in 0..8 {
        runtime.submit(id, list()).unwrap();
    }
    for _ in 0..8 {
        started.recv_timeout(Duration::from_secs(2)).unwrap();
    }
    for id in 8..1032 {
        runtime.submit(id, list()).unwrap();
    }
    assert!(runtime.submit(1032, list()).is_err());
    runtime
        .submit(
            1033,
            Command::Cancel(SessionKey {
                scope: scope(Provider::OpenCode, "/project"),
                id: "session".into(),
            }),
        )
        .unwrap();
    wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(matches!(
        runtime.drain().as_slice(),
        [Event::Completed(1033, Ok(Reply::Done))]
    ));
    runtime
        .submit(1034, Command::Open("/project".into()))
        .unwrap();
    wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(matches!(
        runtime.drain().as_slice(),
        [Event::Completed(1034, Ok(Reply::Done))]
    ));
}

#[test]
fn blocking_requests_run_independently_and_wake_the_consumer() {
    let (release, gate) = mpsc::channel();
    let gate = Mutex::new(gate);
    let (entered, started) = mpsc::channel();
    let (waker, wakes) = mpsc::channel();
    let mut runtime = Runtime::with_executor(
        Arc::new(move |command| {
            if matches!(command, Command::Open(path) if path == "slow") {
                entered.send(()).unwrap();
                gate.lock().unwrap().recv().unwrap();
            }
            Ok(Reply::Done)
        }),
        Arc::new(move || {
            let _ = waker.send(());
        }),
    );
    runtime.submit(1, Command::Open("slow".into())).unwrap();
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    runtime.submit(2, Command::Open("fast".into())).unwrap();
    wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(matches!(
        runtime.drain().as_slice(),
        [Event::Completed(2, Ok(Reply::Done))]
    ));
    release.send(()).unwrap();
    wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(matches!(
        runtime.drain().as_slice(),
        [Event::Completed(1, Ok(Reply::Done))]
    ));
}

#[cfg(unix)]
#[test]
fn shared_shutdown_denies_approvals_and_reaps_children_even_with_cloned_adapters() {
    use crate::processes::ProcessError;
    use caelum_protocol::{ApprovalDecision, PermissionRequest};
    let providers = ProviderRuntime::default();
    let clone = providers.clone();
    let waiter = providers
        .approvals
        .request(PermissionRequest {
            provider: "codex".into(),
            project_path: "/a".into(),
            session_id: Some("one".into()),
            request_id: "approval".into(),
            summary: "Run".into(),
            description: "test".into(),
            provider_details: json!({}),
        })
        .unwrap();
    providers
        .processes
        .register(
            std::process::Command::new("/bin/sleep")
                .arg("30")
                .spawn()
                .unwrap(),
        )
        .unwrap();
    providers.shutdown();
    assert_eq!(waiter.wait(Duration::from_secs(1)), ApprovalDecision::Deny);
    assert_eq!(
        clone
            .processes
            .register(
                std::process::Command::new("/bin/sleep")
                    .arg("30")
                    .spawn()
                    .unwrap()
            )
            .err(),
        Some(ProcessError::Closed)
    );
    clone.shutdown();
}

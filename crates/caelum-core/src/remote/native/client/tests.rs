use super::*;
use crate::application::{ExportFormat, ForkBoundary, Options, Provider, Scope, SessionKey, Task};
use crate::remote::native::{Binding, NativeTarget};
use crate::remote::{Host, MachineId, SshMachine};
use std::{
    path::Path,
    sync::{atomic::AtomicBool, mpsc as blocking},
};

#[test]
fn only_the_owning_personal_connection_accepts_git_changes() {
    use crate::application::Task;

    for (host, id) in [(Host::Boat, "vm"), (Host::Ssh, "ssh-personal")] {
        let target = NativeTarget {
            machine: MachineId {
                host,
                account: "owner".into(),
                id: "machine".into(),
            },
            repository: if host == Host::Boat {
                "owner/repo"
            } else {
                "/srv/repo"
            }
            .into(),
            checkout_root: "/srv/repo".into(),
        };
        for key in [id.to_owned(), format!("{id}/opencode")] {
            let binding = Binding::new(&key, &target).unwrap();
            let create = |project| {
                Command::Task(Task::CreateWorktree {
                    project,
                    directory: "/local/worktrees".into(),
                    base: "main".into(),
                    branch: "topic".into(),
                })
            };
            assert!(binding
                .outgoing(create("ssh://checkout/ssh-other".into()))
                .is_err());
            let switch = binding.outgoing(Command::Task(Task::SwitchBranch {
                project: binding.project.clone(),
                branch: "topic".into(),
            }));
            let add = binding.outgoing(create(binding.project.clone()));
            if host == Host::Ssh {
                assert!(
                    matches!(switch, Ok(Command::Task(Task::SwitchBranch { project, .. })) if project == "/srv/repo")
                );
                assert!(
                    matches!(add, Ok(Command::Task(Task::CreateWorktree { project, directory, .. })) if project == "/srv/repo" && directory.is_empty())
                );
            } else {
                assert!(switch.is_err());
                assert!(add.is_err());
            }
        }
    }
}

#[test]
fn shell_reads_and_stops_require_the_exact_opencode_runner_lane() {
    let target = NativeTarget {
        machine: MachineId {
            host: Host::Boat,
            account: "account".into(),
            id: "vm".into(),
        },
        repository: "example/project".into(),
        checkout_root: "/vm/project".into(),
    };
    let runner = Binding::new("one/opencode", &target).unwrap();
    let other = Binding::new("two/opencode", &target).unwrap();
    let codex = Binding::new("one", &target).unwrap();
    for stop in [false, true] {
        let command = |binding: &Binding| {
            Command::Task(crate::application::Task::Shell {
                project: binding.project.clone(),
                session: "ses_remote".into(),
                id: "sh_remote".into(),
                stop,
            })
        };
        let mut forwarded = runner.outgoing(command(&runner)).unwrap();
        assert_eq!(
            Binding::owner(&mut forwarded).unwrap(),
            &target.checkout_root
        );
        assert!(runner.outgoing(command(&other)).is_err());
        assert!(codex.outgoing(command(&codex)).is_err());
        assert!(codex.outgoing(command(&runner)).is_err());
    }
}

#[test]
fn runner_dispatch_requires_the_owning_opencode_checkout() {
    let target = NativeTarget {
        machine: MachineId {
            host: Host::Boat,
            account: "account".into(),
            id: "vm".into(),
        },
        repository: "example/project".into(),
        checkout_root: "/vm/project".into(),
    };
    let runner = Binding::new("one/opencode", &target).unwrap();
    let other = Binding::new("two/opencode", &target).unwrap();
    for (project, provider, allowed) in [
        (&runner.project, Provider::OpenCode, true),
        (&runner.project, Provider::Codex, false),
        (&other.project, Provider::OpenCode, false),
    ] {
        let key = SessionKey {
            scope: Scope {
                project: project.clone(),
                provider,
            },
            id: "ses_remote".into(),
        };
        for command in [
            Command::BranchDetails(key.clone()),
            Command::Details(key.clone()),
            Command::Archive(key.clone(), true),
            Command::Archive(key.clone(), false),
            Command::RunOpenCodeCommand(key.clone(), "/review".into(), Options::default(), None),
            Command::Generate(key.clone(), "Summarize".into()),
            Command::CheckpointFiles(key.clone(), "msg_a".into(), "msg_b".into()),
            Command::Export(
                key.clone(),
                "Review".into(),
                ExportFormat::Markdown,
                "review.md".into(),
            ),
            Command::Rewind {
                key: key.clone(),
                before: "msg_a".into(),
                tip: "msg_b".into(),
                files: true,
            },
            Command::Fork(key.clone(), ForkBoundary::OpenCodeTip("msg_b".into())),
            Command::EditBranch(
                key.clone(),
                ForkBoundary::OpenCodeBefore("msg_a".into()),
                "Review".into(),
                vec![],
            ),
            Command::DeleteSession(key),
        ] {
            let result = runner.outgoing(command);
            if allowed {
                let mut forwarded = result.unwrap();
                assert_eq!(
                    Binding::owner(&mut forwarded).unwrap(),
                    &target.checkout_root
                );
            } else {
                assert!(result.is_err());
            }
        }
    }
    assert!(runner
        .outgoing(Command::Start(
            Scope {
                project: runner.project.clone(),
                provider: Provider::Codex
            },
            Options::default()
        ))
        .is_err());
    assert!(runner
        .outgoing(Command::Start(
            Scope {
                project: runner.project.clone(),
                provider: Provider::OpenCode
            },
            Options::default()
        ))
        .is_ok());
    assert!(runner
        .outgoing(Command::SetSubagentModel {
            scope: Scope {
                project: runner.project.clone(),
                provider: Provider::OpenCode,
            },
            agent: "explore".into(),
            model: Some("deepseek/deepseek-chat".into()),
            effort: None,
        })
        .is_ok());
    assert!(runner
        .outgoing(Command::SetSubagentModel {
            scope: Scope {
                project: runner.project.clone(),
                provider: Provider::Codex,
            },
            agent: "explore".into(),
            model: Some("deepseek/deepseek-chat".into()),
            effort: None,
        })
        .is_err());
}

#[test]
fn vm_chatgpt_login_is_scoped_to_the_opencode_runner() {
    let target = NativeTarget {
        machine: MachineId {
            host: Host::Boat,
            account: "account".into(),
            id: "vm".into(),
        },
        repository: "example/project".into(),
        checkout_root: "/vm/project".into(),
    };
    let runner = Binding::new("one/opencode", &target).unwrap();
    let start = runner
        .outgoing(Command::Task(Task::VmChatGptLoginStart {
            project: runner.project.clone(),
        }))
        .unwrap();
    assert!(matches!(
        start,
        Command::Task(Task::VmChatGptLoginStart { project })
            if project == target.checkout_root
    ));
    let poll = runner
        .outgoing(Command::Task(Task::VmChatGptLoginPoll {
            project: runner.project.clone(),
            attempt_id: "con_0123456789ABCDEFGHIJKLMNOP".into(),
        }))
        .unwrap();
    assert!(matches!(
        poll,
        Command::Task(Task::VmChatGptLoginPoll { project, attempt_id })
            if project == target.checkout_root
                && attempt_id == "con_0123456789ABCDEFGHIJKLMNOP"
    ));

    let codex = Binding::new("one", &target).unwrap();
    assert!(codex
        .outgoing(Command::Task(Task::VmChatGptLoginStart {
            project: codex.project.clone(),
        }))
        .is_err());
    let mut personal = target;
    personal.machine.host = Host::Ssh;
    let ssh = Binding::new("ssh-one/opencode", &personal).unwrap();
    assert!(ssh
        .outgoing(Command::Task(Task::VmChatGptLoginStart {
            project: ssh.project.clone(),
        }))
        .is_err());
}

#[test]
fn connections_reject_the_wrong_transport_and_invalid_ssh_settings() {
    let machine = SshMachine {
        name: "Fixture".into(),
        destination: "fixture".into(),
        port: None,
    };
    let boat = NativeTarget {
        machine: MachineId {
            host: Host::Boat,
            account: "account".into(),
            id: "vm".into(),
        },
        repository: "example/project".into(),
        checkout_root: "/vm/project".into(),
    };
    assert!(
        Client::start_ssh(boat, false, PathBuf::new(), machine.clone(), None, || {})
            .err()
            .unwrap()
            .contains("Use Boat")
    );

    let ssh = NativeTarget {
        machine: MachineId {
            host: Host::Ssh,
            account: String::new(),
            id: "fixture".into(),
        },
        repository: "remote-only".into(),
        checkout_root: "/home/me/remote-only".into(),
    };
    assert!(Client::start(ssh.clone(), false, PathBuf::new(), || {})
        .err()
        .unwrap()
        .contains("personal SSH"));
    let invalid = SshMachine {
        port: Some(0),
        ..machine
    };
    let validation = invalid.validate().unwrap_err();
    assert_eq!(
        Client::start_ssh(ssh, false, PathBuf::new(), invalid, None, || {}).err(),
        Some(validation),
    );
}

#[test]
fn losing_a_link_retires_the_send_and_only_admits_new_work_after_its_connected_notice() {
    let (attempt, rx) = blocking::channel();
    let (wake, notices) = blocking::channel();
    let mut client = Client::with_connection(
        "/vm".into(),
        move || {
            let _ = wake.send(());
        },
        async move |attempt_state, out| {
            let (lost, signal) = tokio::sync::oneshot::channel::<()>();
            let (active, writer) = attempt_state.activate();
            let (sent, observed) = blocking::channel();
            if attempt.send((lost, observed)).is_err() {
                return "test receiver dropped".into();
            }
            out.publish(Message::Connected(writer, None)).await;
            tokio::pin!(signal);
            loop {
                tokio::select! {
                    _=&mut signal=>return "tunnel closed".into(),
                    cmd=active.requests.recv()=>if let Some(cmd)=cmd {
                        active.pending.insert(cmd.0);
                        if sent.send(cmd).is_err() {
                            return "test command receiver dropped".into();
                        }
                    }
                }
            }
        },
    )
    .unwrap();
    let wait = |client: &mut Client, accept: fn(&Notice) -> bool| loop {
        if client.drain().iter().any(accept) {
            return;
        }
        notices.recv_timeout(Duration::from_secs(5)).unwrap();
    };
    let connected = |n: &Notice| matches!(n, Notice::Status(Status::Connected));
    let (lost, first) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    wait(&mut client, connected);
    let key = SessionKey {
        scope: Scope {
            project: "/vm".into(),
            provider: Provider::Codex,
        },
        id: "thread".into(),
    };
    client
        .submit(
            1,
            Command::Send(
                key.clone(),
                "Once".into(),
                Options::default(),
                Vec::new(),
                None,
                None,
            ),
        )
        .unwrap();
    assert!(matches!(first.recv().unwrap(), (1, Command::Send(..))));
    lost.send(()).unwrap();
    wait(
        &mut client,
        |n| matches!(n,Notice::Event(e) if matches!(e.as_ref(),Event::Completed(1,Err(e)) if e.contains("unconfirmed"))),
    );
    let (_lost, second) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(client.submit(2, Command::Resume(key.clone())).is_err());
    wait(&mut client, connected);
    client.submit(2, Command::Resume(key)).unwrap();
    assert!(matches!(second.recv().unwrap(), (2, Command::Resume(_))));
}

#[test]
fn a_terminal_launch_is_available_only_while_the_verified_link_is_active() {
    let (wake, notices) = blocking::channel();
    let (close, closed) = tokio::sync::watch::channel(false);
    let launch = std::sync::Arc::new(
        crate::remote::native::terminal::Launch::for_access(
            Path::new("/tmp/caelum-control"),
            "vm.example.test",
            "/vm/project",
            &AtomicBool::new(true),
        )
        .unwrap(),
    );
    let expected = (*launch).clone();
    let mut client = Client::with_connection(
        "/vm/project".into(),
        move || {
            let _ = wake.send(());
        },
        async move |attempt_state, out| {
            let (_active, writer) = attempt_state.activate();
            out.publish(Message::Connected(writer, Some((*launch).clone())))
                .await;
            let mut closed = closed.clone();
            while !*closed.borrow_and_update() {
                let _ = closed.changed().await;
            }
            "tunnel closed".into()
        },
    )
    .unwrap();
    loop {
        if client
            .drain()
            .iter()
            .any(|n| matches!(n, Notice::Status(Status::Connected)))
        {
            break;
        }
        notices.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    assert_eq!(client.terminal().unwrap(), expected);
    close.send(true).unwrap();
    loop {
        if client
            .drain()
            .iter()
            .any(|n| matches!(n, Notice::Status(Status::Disconnected(_))))
        {
            break;
        }
        notices.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    let error = client.terminal().unwrap_err();
    assert!(error.contains("disconnected"), "{error}");
}

#[test]
fn dropping_client_cancels_and_joins_its_ssh_supervisor() {
    struct Cancelled(Arc<std::sync::atomic::AtomicBool>);

    impl Drop for Cancelled {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    let (started, wait) = blocking::channel();
    let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let observed = cancelled.clone();
    let client = Client::with_connection(
        "/vm".into(),
        || {},
        async move |_, _| {
            let _cancelled = Cancelled(observed.clone());
            if started.send(()).is_err() {
                return "test receiver dropped".into();
            }
            std::future::pending::<String>().await
        },
    )
    .unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    let before = std::time::Instant::now();
    drop(client);
    assert!(cancelled.load(std::sync::atomic::Ordering::Acquire));
    assert!(before.elapsed() < Duration::from_secs(2));
}

#[test]
fn native_codex_export_is_routed_to_its_vm_without_opencode_fallback() {
    let target = NativeTarget {
        machine: MachineId {
            host: Host::Boat,
            account: "account".into(),
            id: "machine".into(),
        },
        repository: "example/project".into(),
        checkout_root: "/vm/project".into(),
    };
    let binding = Binding::new("checkout", &target).unwrap();
    let key = SessionKey {
        scope: Scope {
            project: binding.project.clone(),
            provider: Provider::Codex,
        },
        id: "thread".into(),
    };
    let command = Command::Export(
        key,
        "VM conversation".into(),
        ExportFormat::Markdown,
        "/tmp/vm-conversation.md".into(),
    );
    assert!(matches!(
        binding.outgoing(command).unwrap(),
        Command::Export(key, _, _, _) if key.scope.project == target.checkout_root
    ));

    let key = SessionKey {
        scope: Scope {
            project: binding.project.clone(),
            provider: Provider::OpenCode,
        },
        id: "legacy".into(),
    };
    assert!(binding
        .outgoing(Command::Export(
            key,
            "Legacy conversation".into(),
            ExportFormat::Markdown,
            "/tmp/legacy.md".into(),
        ))
        .is_err());
}

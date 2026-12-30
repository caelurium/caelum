use super::{parity, Desktop};
use crate::{
    application::{Command, Event, Options, Provider, Reply, Scope, Task, TaskReply},
    remote::{
        native::{
            browse_ssh_directory, monitor_ssh_machine, Binding, Client, NativeTarget, Notice,
            SshCheckoutSource, SshDirectory, Status,
        },
        Host, MachineId, SshMachine,
    },
};
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

mod create;

fn fixture() -> PathBuf {
    PathBuf::from(env::var_os("CAELUM_NATIVE_SSH_FIXTURE").expect("SSH fixture"))
}

fn environment(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("missing {name}"))
}

fn target(root: &str) -> NativeTarget {
    NativeTarget {
        machine: MachineId {
            host: Host::Ssh,
            account: String::new(),
            id: "ssh-fixture".into(),
        },
        repository: "remote-only".into(),
        checkout_root: root.into(),
    }
}

fn attach_with(
    destination: &str,
    root: &str,
    port: Option<u16>,
    runner: bool,
    checkout: &str,
    source: Option<SshCheckoutSource>,
) -> Desktop {
    let target = target(root);
    let binding = Binding::new(checkout, &target).unwrap();
    let (wake, events) = mpsc::channel();
    let (_children, pids) = mpsc::channel();
    let store = fixture().join("stores").join(
        destination
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() {
                    b as char
                } else {
                    '-'
                }
            })
            .collect::<String>(),
    );
    let client = Client::start_ssh(
        target,
        runner,
        store,
        SshMachine {
            name: "Fixture SSH".into(),
            destination: destination.into(),
            port,
        },
        source,
        move || {
            let _ = wake.send(());
        },
    )
    .unwrap();
    Desktop::new(binding, client, events, pids)
}

fn attach(destination: &str, root: &str, port: Option<u16>) -> Desktop {
    attach_with(destination, root, port, false, "ssh-fixture", None)
}

fn turn_starts() -> usize {
    fs::read_to_string(fixture().join("codex-events.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == "turn/start")
        .count()
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_ssh_alias_over_openssh() {
    let root = environment("CAELUM_NATIVE_SSH_ROOT");
    let mut desktop = attach("caelum-fixture", &root, None);
    desktop.connected();
    parity::checkout(&mut desktop);
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_ssh_stats_without_a_checkout_over_openssh() {
    let watch = |destination: &str| {
        let (wake, woken) = mpsc::channel();
        let monitor = monitor_ssh_machine(
            SshMachine {
                name: "Build server".into(),
                destination: destination.into(),
                port: None,
            },
            move || {
                let _ = wake.send(());
            },
        )
        .unwrap();
        move || {
            woken.recv_timeout(Duration::from_secs(30)).unwrap();
            monitor.try_recv().expect("monitor woke without a result")
        }
    };
    let read = watch("caelum-fixture");
    for _ in 0..2 {
        let sample = read().unwrap();
        assert_eq!(sample.name, "Build server");
        assert!(sample.total_gb > 0.0);
        assert!((0.0..=sample.total_gb).contains(&sample.used_gb));
        assert!((0.0..=100.0).contains(&sample.cpu_percent));
    }
    drop(read);
    for host in ["caelum-untrusted", "caelum-changed"] {
        let error = watch(host)().unwrap_err();
        assert!(
            error.contains(host) && error.contains("host key"),
            "{error}"
        );
    }
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_ssh_remote_only_over_openssh() {
    let root = environment("CAELUM_NATIVE_SSH_REMOTE_ROOT");
    let port = environment("CAELUM_NATIVE_SSH_PORT").parse().unwrap();
    let mut desktop = attach("127.0.0.1", &root, Some(port));
    desktop.connected();
    let project = desktop.binding.project.clone();
    let Reply::Task(TaskReply::Git(status, _)) =
        desktop.request(Command::Task(Task::Git { project }))
    else {
        panic!("expected Git status from the remote-only checkout");
    };
    assert_eq!(status.project_path, desktop.binding.project);
    assert_eq!(
        status.repository_root.as_deref(),
        Some(desktop.binding.project.as_str())
    );
    assert_eq!(status.branch.as_deref(), Some("main"));
    assert!(status.changes.is_empty(), "{:?}", status.changes);
    let Reply::Task(TaskReply::File(file)) = desktop.request(Command::Task(Task::File {
        project: desktop.binding.project.clone(),
        path: "note.txt".into(),
    })) else {
        panic!("expected the remote-only file");
    };
    assert_eq!(file.content, "remote only\n");
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the fake Codex fixture"]
fn native_personal_provider_turn() {
    let root = create::checkout("caelum-fixture", None).unwrap();
    let port = environment("CAELUM_NATIVE_SSH_PORT").parse().unwrap();
    let log = fixture().join("codex-events.log");
    let _ = fs::remove_file(&log);
    let known = fixture().join(".ssh/known_hosts");
    let pinned = fs::read_to_string(&known).unwrap();
    let pid_file = fixture().join("ssh-master.pid");
    let _ = fs::remove_file(&pid_file);

    let mut desktop = attach("127.0.0.1", &root, Some(port));
    desktop.connected();
    let scope = Scope {
        project: desktop.binding.project.clone(),
        provider: Provider::Codex,
    };
    assert!(matches!(
        desktop.request(Command::Choices(scope.clone())),
        Reply::Choices(_)
    ));
    assert_eq!(turn_starts(), 0, "listing choices must not send a prompt");
    let Reply::Session(session) =
        desktop.request(Command::Start(scope.clone(), Options::default()))
    else {
        panic!("could not create a personal Codex session")
    };
    assert_eq!(
        turn_starts(),
        0,
        "starting a session must not send a prompt"
    );

    desktop.id += 1;
    let send = desktop.id;
    desktop
        .submit(
            send,
            Command::Send(
                session.key.clone(),
                "Run over the personal SSH transport.".into(),
                Options::default(),
                Vec::new(),
                None,
                None,
            ),
        )
        .unwrap();
    let mut streamed = String::new();
    let mut completed = false;
    let mut turn_completed = false;
    desktop.until(|notice| match notice {
        Notice::Event(event) => match *event {
            Event::Codex(event) if event.method == "item/agentMessage/delta" => {
                streamed.push_str(event.params["delta"].as_str().unwrap());
                None
            }
            Event::Codex(event) if event.method == "turn/completed" => {
                turn_completed = true;
                completed.then_some(())
            }
            Event::Completed(id, result) if id == send => {
                if let Err(error) = result {
                    panic!("personal Codex request failed: {error}");
                }
                completed = true;
                turn_completed.then_some(())
            }
            Event::Completed(_, Err(error)) => panic!("personal Codex request failed: {error}"),
            _ => None,
        },
        _ => None,
    });
    assert!(streamed.contains("Codex ran over the VM WebSocket."));
    assert_eq!(turn_starts(), 1, "one send must start exactly one turn");

    let pid: i32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(pid).unwrap(),
        rustix::process::Signal::KILL,
    )
    .unwrap();
    desktop.until(|notice| matches!(notice, Notice::Status(Status::Disconnected(_))).then_some(()));
    assert_eq!(turn_starts(), 1, "a disconnect must not replay the prompt");
    desktop.client.reconnect();
    desktop.connected();
    assert!(matches!(
        desktop.request(Command::List(scope)),
        Reply::Sessions(_)
    ));
    assert_eq!(turn_starts(), 1, "reconnecting must not replay the prompt");
    assert_eq!(
        fs::read_to_string(&known).unwrap(),
        pinned,
        "the verified host key must stay pinned across reconnects"
    );
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the OpenCode fixture"]
fn native_ssh_opencode_archive_restore_and_delete() {
    let root = environment("CAELUM_NATIVE_SSH_REMOTE_ROOT");
    let port = environment("CAELUM_NATIVE_SSH_PORT").parse().unwrap();
    let mut desktop = attach_with(
        "127.0.0.1",
        &root,
        Some(port),
        true,
        "ssh-fixture/opencode",
        None,
    );
    desktop.connected();
    let scope = Scope {
        project: desktop.binding.project.clone(),
        provider: Provider::OpenCode,
    };
    let Reply::Session(session) =
        desktop.request(Command::Start(scope.clone(), Options::default()))
    else {
        panic!("expected a new remote OpenCode session");
    };
    let key = session.key;
    assert_eq!(key.scope, scope);
    let listed = |desktop: &mut Desktop, command| {
        let Reply::Sessions(sessions) = desktop.request(command) else {
            panic!("expected a remote session list");
        };
        sessions.iter().any(|s| s.key == key)
    };
    assert!(listed(&mut desktop, Command::List(scope.clone())));
    desktop.request(Command::Archive(key.clone(), true));
    assert!(!listed(&mut desktop, Command::List(scope.clone())));
    assert!(listed(&mut desktop, Command::ListArchived(scope.clone())));
    desktop.request(Command::Archive(key.clone(), false));
    assert!(listed(&mut desktop, Command::List(scope.clone())));
    assert!(!listed(&mut desktop, Command::ListArchived(scope.clone())));
    let error = desktop
        .try_request(Command::DeleteSession(key.clone()))
        .unwrap_err();
    assert!(error.contains("only archived"), "{error}");

    desktop.request(Command::Archive(key.clone(), true));
    desktop.request(Command::DeleteSession(key.clone()));
    assert!(!listed(&mut desktop, Command::ListArchived(scope.clone())));
    assert!(!listed(&mut desktop, Command::List(scope)));
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the OpenCode fixture"]
fn native_personal_opencode_over_openssh() {
    let root = environment("CAELUM_NATIVE_SSH_REMOTE_ROOT");
    let port = environment("CAELUM_NATIVE_SSH_PORT").parse().unwrap();
    let connect = || {
        let mut desktop = attach_with(
            "127.0.0.1",
            &root,
            Some(port),
            true,
            "ssh-fixture/opencode",
            None,
        );
        desktop.connected();
        desktop
    };
    let home = fixture();
    let registration = home.join("state/opencode/service.json");
    let starts = home.join("opencode-starts");
    // The HTTP fixture stays alive. Only `service start` can publish its registration.
    fs::rename(&registration, home.join("ready.json")).unwrap();
    crate::test_support::write_executable(
        &home.join(".local/bin/opencode"),
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 1.18.21; else touch \"$HOME/ran-v1\"; fi\n",
    );
    fs::create_dir_all(home.join(".opencode/bin")).unwrap();
    crate::test_support::write_executable(
        &home.join(".opencode/bin/opencode"),
        r#"#!/bin/sh
set -eu
case "$*" in
    --version) echo 'opencode v2.5.1' ;;
    'service start')
        [ ! -e "$HOME/fail-start" ] || exit 1
        echo start >> "$HOME/opencode-starts"
        cp "$HOME/ready.json" "$XDG_STATE_HOME/opencode/service.json"
        echo 'http://127.0.0.1:1' ;;
    *) exit 1 ;;
esac
"#,
    );
    let mut desktop = connect();
    assert_eq!(desktop.client.terminal().unwrap().root(), root);
    let project = desktop.binding.project.clone();
    let Reply::Task(TaskReply::SshBranches {
        listing,
        checked_out,
    }) = desktop.request(Command::Task(Task::Worktrees {
        project: project.clone(),
        directory: String::new(),
    }))
    else {
        panic!("expected Git branches on the OpenCode connection");
    };
    assert_eq!(listing.project.path, project);
    assert_eq!(checked_out["main"], root);
    let Reply::Task(TaskReply::SshWorktree(child)) =
        desktop.request(Command::Task(Task::CreateWorktree {
            project: project.clone(),
            base: "main".into(),
            branch: "work/opencode".into(),
            directory: String::new(),
        }))
    else {
        panic!("expected a worktree on the OpenCode connection");
    };
    assert_eq!(
        PathBuf::from(&child),
        crate::worktrees::destination_preview(&listing, "work/opencode")
    );
    let scope = Scope {
        project,
        provider: Provider::OpenCode,
    };
    assert!(!starts.exists(), "Git access must not start a provider");
    let failure = home.join("fail-start");
    fs::write(&failure, "").unwrap();
    let error = desktop
        .try_request(Command::Choices(scope.clone()))
        .unwrap_err();
    assert!(
        error.starts_with("Could not start OpenCode on 127.0.0.1."),
        "{error}"
    );
    assert!(error.contains("opencode service start"), "{error}");
    // Retrying on the existing SSH link must rediscover the provider.
    fs::remove_file(failure).unwrap();
    let Reply::Choices(choices) = desktop.request(Command::Choices(scope.clone())) else {
        panic!("could not attach to the host-owned OpenCode service");
    };
    assert!(
        choices
            .models
            .iter()
            .any(|model| model.id == "local/fixture"),
        "{:?}",
        choices.models
    );
    assert!(matches!(
        desktop.request(Command::Task(Task::Image {
            project: scope.project.clone(),
            source: format!("opencode-media:{}", "a".repeat(64)),
        })),
        Reply::Task(TaskReply::Image(data)) if data.starts_with("data:image/gif;base64,")
    ));
    // A symlink loop makes both SFTP read and stat fail without a missing-file status.
    let config_dir = home.join("runner-config");
    fs::create_dir(&config_dir).unwrap();
    let config = config_dir.join("opencode.json");
    let preset = |enabled| Command::SetOrchestratorPreset {
        scope: scope.clone(),
        enabled,
    };
    std::os::unix::fs::symlink("opencode.json", &config).unwrap();
    let error = desktop.try_request(preset(true)).unwrap_err();
    fs::remove_file(&config).unwrap();
    assert!(
        error.contains("Could not read") && error.contains("opencode.json"),
        "{error}"
    );
    let set_preset = |desktop: &mut Desktop, enabled| {
        let Reply::Choices(choices) = desktop.request(preset(enabled)) else {
            panic!("expected agent choices after reloading the remote config");
        };
        assert!(choices.agents.iter().any(|a| a.id == "build"));
        assert_eq!(
            choices.agents.iter().any(|a| a.id == "orchestrator"),
            enabled
        );
        assert_eq!(
            choices.subagents.iter().any(|a| a.id == "orchestrator"),
            enabled
        );
    };
    set_preset(&mut desktop, true);
    let mode = || fs::metadata(&config).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(), 0o600);
    let read_config =
        || serde_json::from_slice::<serde_json::Value>(&fs::read(&config).unwrap()).unwrap();
    let created = read_config();
    assert!(created["agents"]["orchestrator"].is_object());
    fs::set_permissions(&config, fs::Permissions::from_mode(0o640)).unwrap();
    set_preset(&mut desktop, false);
    let shortened = read_config();
    assert!(shortened.get("agents").is_none());
    assert_eq!(shortened["$schema"], created["$schema"]);
    assert_eq!(mode(), 0o640);
    fs::remove_file(&config).unwrap();
    fs::remove_dir(config_dir).unwrap();
    let key = scope.external_session("ses_external").unwrap();
    let attach = |desktop: &mut Desktop| {
        let Reply::Attached {
            summary,
            history,
            interactive,
        } = desktop.request(Command::Attach(key.clone()))
        else {
            panic!("expected attachment through the host service");
        };
        assert_eq!(summary.key, key);
        assert!(summary.working && interactive);
        assert_eq!(history.data[0]["id"], "msg_external");
    };
    attach(&mut desktop);
    let Reply::Session(session) =
        desktop.request(Command::Start(scope.clone(), Options::default()))
    else {
        panic!("expected a new remote OpenCode session");
    };
    fs::write(home.join("move-session"), &child).unwrap();
    desktop.until(|n| match n {
        Notice::Event(e)
            if matches!(*e, Event::OpenCode(ref event)
            if event.event_type == "session.moved" && event.project_path == scope.project) =>
        {
            Some(())
        }
        _ => None,
    });
    let Reply::SessionMoved(change) = desktop.request(Command::Resume(session.key.clone())) else {
        panic!("expected a verified move on the remote host");
    };
    assert_eq!(change.from, session.key);
    assert!(change.linked_worktree);
    assert_eq!(change.project.path, child);
    // The old connection must not fetch history for the new location.
    assert!(desktop
        .try_request(Command::History(session.key.clone(), None))
        .is_err());
    drop(desktop);
    let mut desktop = connect();
    let Reply::SessionMoved(reopened) = desktop.request(Command::Resume(session.key.clone()))
    else {
        panic!("the move should also be discoverable after reconnecting");
    };
    assert!(reopened.linked_worktree);
    assert_eq!(reopened.project.path, child);
    let mut destination = attach_with(
        "127.0.0.1",
        &child,
        Some(port),
        true,
        "ssh-child/opencode",
        None,
    );
    destination.connected();
    let mut key = session.key;
    key.scope.project.clone_from(&destination.binding.project);
    let Reply::SessionMoved(verified) = destination.request(Command::VerifyOpenCodeMove {
        from: key.clone(),
        destination: key.scope.project.clone(),
    }) else {
        panic!("expected fresh ownership metadata on the destination");
    };
    assert_eq!(verified.project.path, key.scope.project);
    let Reply::Resumed(resumed, page) = destination.request(Command::Resume(key.clone())) else {
        panic!("expected history through the worktree's own connection");
    };
    assert_eq!(resumed.key, key);
    assert_eq!(page.data[0]["text"], "before move");
    drop(destination);
    // Git still lists a removed worktree until it is pruned.
    fs::rename(&child, home.join("removed-worktree")).unwrap();
    let Reply::SessionMoved(stale) = desktop.request(Command::Resume(change.from)) else {
        panic!("expected the unverified destination to remain a hint");
    };
    assert!(!stale.linked_worktree);
    drop(desktop);
    assert_eq!(fs::read_to_string(&starts).unwrap(), "start\n");
    attach(&mut connect());
    assert_eq!(
        fs::read_to_string(&starts).unwrap(),
        "start\n",
        "reuse the live service"
    );

    let mut reg: serde_json::Value =
        serde_json::from_slice(&fs::read(&registration).unwrap()).unwrap();
    reg["pid"] = i32::MAX.into();
    fs::write(&registration, reg.to_string()).unwrap();
    assert!(matches!(
        connect().request(Command::Choices(scope.clone())),
        Reply::Choices(_)
    ));
    assert_eq!(fs::read_to_string(&starts).unwrap(), "start\nstart\n");

    fs::write(&registration, "broken").unwrap();
    let error = connect().try_request(Command::Choices(scope)).unwrap_err();
    assert!(
        error.contains("registration") && error.contains("127.0.0.1"),
        "{error}"
    );
    assert_eq!(
        fs::read_to_string(&starts).unwrap(),
        "start\nstart\n",
        "never replace an unverified service"
    );
    assert!(!home.join("ran-v1").exists());
    assert!(
        !home.join("local-credential-read").exists(),
        "personal OpenCode must not read laptop provider credentials"
    );
}

fn browse(machine: SshMachine, directory: Option<String>) -> Result<SshDirectory, String> {
    let (wake, woken) = mpsc::channel();
    let request = browse_ssh_directory(machine, directory, move || {
        let _ = wake.send(());
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(result) = request.try_recv() {
            return result;
        }
        assert!(Instant::now() < deadline, "folder browsing timed out");
        let _ = woken.recv_timeout(Duration::from_millis(100));
    }
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_ssh_directory_over_openssh() {
    let home = fs::canonicalize(fixture()).unwrap();
    let port = environment("CAELUM_NATIVE_SSH_PORT").parse().unwrap();
    let machine = |destination: &str| SshMachine {
        name: "Fixture SSH".into(),
        destination: destination.into(),
        port: Some(port),
    };

    let top = browse(machine("127.0.0.1"), None).unwrap();
    assert_eq!(PathBuf::from(&top.path), home);
    assert!(!top.truncated);
    assert!(top.folders.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!(top.folders.iter().any(|name| name == "Boat's checkout"));
    assert!(top.folders.iter().any(|name| name == "Remote only"));

    let checkout = format!("{}/Boat's checkout", top.path);
    let listing = browse(machine("127.0.0.1"), Some(checkout.clone())).unwrap();
    assert_eq!(listing.path, checkout);
    assert!(listing.folders.iter().any(|name| name == ".git"));
    assert!(listing.folders.iter().any(|name| name == ".caelum"));
    assert!(!listing.folders.iter().any(|name| name == "note.txt"));
    assert!(!listing.folders.iter().any(|name| name == "outside"));
    assert!(!listing.truncated);

    let spaced = browse(
        machine("127.0.0.1"),
        Some(format!("{}/Remote only", top.path)),
    )
    .unwrap();
    assert_eq!(spaced.path, format!("{}/Remote only", top.path));

    let bounded = home.join("Bounded entries");
    fs::create_dir_all(&bounded).unwrap();
    for index in 0..600 {
        fs::create_dir_all(bounded.join(format!("dir-{index:04}"))).unwrap();
    }
    for index in 0..4200 {
        fs::write(bounded.join(format!("tiny-{index:05}")), []).unwrap();
    }
    let bound = browse(
        machine("127.0.0.1"),
        Some(bounded.to_string_lossy().into_owned()),
    )
    .unwrap();
    assert_eq!(bound.path, bounded.to_string_lossy());
    assert!(bound.truncated);
    assert!(bound.folders.len() <= 500);
    assert!(bound.folders.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!(bound.folders.iter().all(|name| name.starts_with("dir-")));

    let known = fixture().join(".ssh/known_hosts");
    let before = fs::read(&known).unwrap();
    for (destination, changed) in [("caelum-untrusted", false), ("caelum-changed", true)] {
        let error = browse(machine(destination), None).unwrap_err();
        assert!(error.contains(destination), "{error}");
        if changed {
            assert!(error.contains("changed"), "{error}");
            assert!(error.contains("will not accept a changed key"), "{error}");
        } else {
            assert!(error.contains("does not trust"), "{error}");
            assert!(
                error.contains("will not accept an unknown host key"),
                "{error}"
            );
        }
    }
    assert_eq!(
        fs::read(&known).unwrap(),
        before,
        "browsing must not add or replace a host key"
    );
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_ssh_untrusted_over_openssh() {
    let root = environment("CAELUM_NATIVE_SSH_ROOT");
    let known_hosts = fixture().join(".ssh/known_hosts");
    let before = fs::read(&known_hosts).unwrap();
    for (destination, changed) in [("caelum-untrusted", false), ("caelum-changed", true)] {
        let mut desktop = attach(destination, &root, None);
        let error = desktop.until(|notice| match notice {
            Notice::Status(Status::Disconnected(error)) => Some(error),
            _ => None,
        });
        assert!(error.contains(destination), "{error}");
        if changed {
            assert!(error.contains("changed"), "{error}");
            assert!(error.contains("will not accept a changed key"), "{error}");
        } else {
            assert!(error.contains("does not trust"), "{error}");
            assert!(
                error.contains("will not accept an unknown host key"),
                "{error}"
            );
        }
        drop(desktop);
    }
    assert_eq!(
        fs::read(&known_hosts).unwrap(),
        before,
        "strict checking must not add or replace a host key"
    );
}

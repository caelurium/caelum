use super::super::{connect, Endpoint};
use crate::{
    application::{Command, Event, Options, Provider, Reply, Scope, SessionKey},
    remote::{
        native::{Binding, Client, NativeTarget, Notice, Status},
        Host, MachineId,
    },
};
use caelum_protocol::ApprovalPrompt;
use std::{
    collections::VecDeque,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, ExitStatus, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

struct Desktop {
    binding: Binding,
    client: Client,
    wake: Receiver<()>,
    notices: VecDeque<Notice>,
    approvals: Vec<ApprovalPrompt>,
    id: u64,
    tunnels: Receiver<u32>,
}

impl Desktop {
    fn new(binding: Binding, client: Client, wake: Receiver<()>, tunnels: Receiver<u32>) -> Self {
        Self {
            binding,
            client,
            wake,
            notices: VecDeque::new(),
            approvals: vec![],
            id: 0,
            tunnels,
        }
    }
    fn submit(&self, id: u64, cmd: Command) -> Result<(), String> {
        self.client.submit(id, self.binding.outgoing(cmd)?)
    }
    fn interrupt_link(&mut self) {
        let tunnel = self.tunnels.recv_timeout(Duration::from_secs(5)).unwrap();
        rustix::process::kill_process(
            rustix::process::Pid::from_raw(tunnel as i32).unwrap(),
            rustix::process::Signal::KILL,
        )
        .unwrap();
        self.until(|n| matches!(n, Notice::Status(Status::Disconnected(_))).then_some(()));
        self.connected();
    }
    #[track_caller]
    fn until<T>(&mut self, mut accept: impl FnMut(Notice) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            self.notices.extend(self.client.drain());
            while let Some(n) = self.notices.pop_front() {
                let n = match n {
                    Notice::Event(e) => match self.binding.incoming(*e) {
                        Some(e) => Notice::Event(Box::new(e)),
                        None => continue,
                    },
                    other => other,
                };
                if let Notice::Event(e) = &n {
                    if let Event::Approvals(a) = e.as_ref() {
                        self.approvals.clone_from(a);
                    }
                }
                if let Some(value) = accept(n) {
                    return value;
                }
            }
            self.wake
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("timed out waiting for the SSH fixture");
        }
    }
    #[track_caller]
    fn connected(&mut self) {
        self.until(|n| match n {
            Notice::Status(Status::Connected) => Some(()),
            Notice::Status(Status::Disconnected(e)) => panic!("SSH connection failed: {e}"),
            _ => None,
        })
    }
    #[track_caller]
    fn request(&mut self, cmd: Command) -> Reply {
        self.try_request(cmd).unwrap()
    }
    fn try_request(&mut self, cmd: Command) -> Result<Reply, String> {
        self.id += 1;
        let id = self.id;
        self.submit(id, cmd).unwrap();
        self.until(|n| {
            if let Notice::Event(e) = n {
                if let Event::Completed(i, r) = *e {
                    assert_eq!(i, id);
                    return Some(r);
                }
                None
            } else {
                None
            }
        })
    }
}

fn attach() -> (Desktop, PathBuf) {
    let fixture =
        PathBuf::from(std::env::var_os("CAELUM_NATIVE_SSH_FIXTURE").expect("SSH fixture"));
    let root = std::env::var("CAELUM_NATIVE_SSH_ROOT").unwrap();
    let repo = "example/project";
    let binding = Binding::new(
        "fixture",
        &NativeTarget {
            machine: MachineId {
                host: Host::Boat,
                account: "example".into(),
                id: "vm-fixture".into(),
            },
            repository: repo.into(),
            checkout_root: root.clone(),
        },
    )
    .unwrap();
    let (wake, events) = mpsc::channel();
    let (children, pids) = mpsc::channel();
    let project = PathBuf::from(&root);
    let mut attempts = 0;
    let client = Client::with_tunnel(
        root.clone(),
        false,
        move || {
            let _ = wake.send(());
        },
        async move || {
            attempts += 1;
            let mut endpoint: boat_sdk::access::models::SshKeyResponse =
                serde_json::from_slice(&fs::read(fixture.join("endpoint.json")).unwrap()).unwrap();
            if attempts == 1 {
                endpoint.host_key = Some(
                    fs::read_to_string(fixture.join("client.pub"))
                        .unwrap()
                        .trim()
                        .into(),
                );
            }
            let tunnel = connect(
                fixture.join("client"),
                Endpoint::new(endpoint)?,
                repo,
                &root,
            )
            .await?;
            let _ = children.send(tunnel.child.id().unwrap());
            Ok(tunnel)
        },
    )
    .unwrap();
    let mut desktop = Desktop::new(binding, client, events, pids);
    desktop.until(|n| matches!(n, Notice::Status(Status::Disconnected(_))).then_some(()));
    desktop.client.reconnect();
    desktop.connected();
    (desktop, project)
}

fn wait_bounded(mut child: Child, timeout: Duration, name: &str) -> (ExitStatus, String, String) {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let mut stdout = String::new();
            child
                .stdout
                .take()
                .unwrap()
                .read_to_string(&mut stdout)
                .unwrap();
            let mut stderr = String::new();
            child
                .stderr
                .take()
                .unwrap()
                .read_to_string(&mut stderr)
                .unwrap();
            let _ = child.wait();
            return (status, stdout, stderr);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{name} did not exit within {timeout:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// PTY line endings include carriage returns and prompts may add arbitrary escapes.
/// Claims below only use exact, non-empty, standalone lines; echoed input is written
/// as separate shell arguments so it cannot contain the complete claim token.
fn shell_lines(output: &str) -> Vec<String> {
    output
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_terminal_over_openssh() {
    let (desktop, project) = attach();
    let launch = desktop.client.terminal().unwrap();
    let socket = launch
        .args()
        .windows(2)
        .find(|pair| pair[0] == "-S")
        .unwrap()[1]
        .clone();
    let root = project.to_string_lossy();
    let cwd = format!("CAELUM_{}_{}", "CWD", root);
    let second = format!("CAELUM_{}_{}", "SECOND", "COMMAND_OK");
    let pty = format!("CAELUM_{}_{}", "PTY", "YES");
    let live_ready = format!("CAELUM_{}_{}", "LIVE", "READY");
    let fallback = format!("CAELUM_{}_{}", "LOCAL", "FALLBACK");

    let mut child = launch
        .command()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let _ = stdin.write_all(b"PS1= PROMPT= RPS1= RPROMPT= 2>/dev/null\n");
    let _ = stdin.write_all(b"printf '%s%s\\n' 'CAELUM_CWD_' \"$PWD\"\n");
    let _ = stdin.write_all(b"printf '%s%s\\n' 'CAELUM_' 'SECOND_COMMAND_OK'\n");
    let _ = stdin.write_all(
        b"if test -t 0; then printf '%s%s\\n' 'CAELUM_' 'PTY_YES'; else printf '%s%s\\n' 'CAELUM_' 'PTY_NO'; fi\n",
    );
    let _ = stdin.write_all(b"exit\n");
    drop(stdin);
    let (status, stdout, stderr) = wait_bounded(child, Duration::from_secs(10), "terminal");
    assert!(status.success(), "terminal failed: {stderr}");
    let lines = shell_lines(&stdout);
    assert!(
        lines.iter().any(|line| line == &cwd),
        "terminal did not start in the checkout: {lines:?}"
    );
    assert!(
        lines.iter().any(|line| line == &second),
        "terminal did not read the second command: {lines:?}"
    );
    // The asyncssh smoke fixture pipes the child. A real OpenSSH sshd run with
    // CAELUM_NATIVE_SSH_REQUIRE_PTY=1 proves the -tt request reached a PTY too.
    if std::env::var_os("CAELUM_NATIVE_SSH_REQUIRE_PTY").is_some() {
        assert!(
            lines.iter().any(|line| line == &pty),
            "terminal did not receive a PTY: {lines:?}"
        );
    }
    let evidence: Vec<_> = lines
        .iter()
        .filter(|line| line.starts_with("CAELUM_"))
        .collect();
    println!("terminal standalone lines: {evidence:?}");
    assert!(
        Path::new(&socket).exists(),
        "master socket closed too early"
    );

    // Keep a second shell live through master shutdown. The first shell proved
    // interaction; this one proves the terminal channel cannot outlive its Client.
    let mut live = launch
        .command()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut live_stdin = live.stdin.take().unwrap();
    let _ = live_stdin.write_all(
        b"PS1= PROMPT= RPS1= RPROMPT= 2>/dev/null\nprintf '%s%s\\n' 'CAELUM_' 'LIVE_READY'\n",
    );
    let mut live_stdout = live.stdout.take().unwrap();
    let (ready_tx, ready_rx) = mpsc::channel();
    let marker = live_ready.clone();
    std::thread::spawn(move || {
        let mut seen = String::new();
        let mut buf = [0; 1024];
        loop {
            match live_stdout.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    seen.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if seen.contains(&marker) {
                        let _ = ready_tx.send(());
                        break;
                    }
                }
            }
        }
    });
    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("live terminal never answered");

    let started = Instant::now();
    drop(desktop);
    let deadline = started + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        if live.try_wait().unwrap().is_some() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !exited {
        let _ = live.kill();
    }
    let _ = live.wait();
    assert!(exited, "live terminal survived its SSH master");
    println!(
        "live terminal exited after master close in {:?}",
        started.elapsed()
    );

    for _ in 0..40 {
        if !Path::new(&socket).exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        !Path::new(&socket).exists(),
        "master socket survived its owner"
    );

    let mut stale = launch
        .command()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(mut stdin) = stale.stdin.take() {
        // A fast failure closes the pipe while we are writing; that is expected.
        let _ = stdin.write_all(b"printf '%s%s\\n' 'CAELUM_' 'LOCAL_FALLBACK'\nexit\n");
    }
    let (status, stdout, stderr) = wait_bounded(stale, Duration::from_secs(10), "stale launch");
    assert!(
        !status.success(),
        "stale launch fell back to a live connection: {stdout}{stderr}"
    );
    assert!(
        !stdout.contains(&fallback),
        "stale launch started a local fallback shell: {stdout}"
    );
    println!(
        "stale launch exit {:?}: {}",
        status.code(),
        stderr.lines().next().unwrap_or_default()
    );
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_workspace_over_openssh() {
    let (mut desktop, _) = attach();
    parity::checkout(&mut desktop);
    desktop.interrupt_link();
    parity::checkout(&mut desktop);
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the fake Codex fixture"]
fn native_fake_codex_over_openssh() {
    let (mut desktop, _) = attach();
    let scope = Scope {
        project: desktop.binding.project.clone(),
        provider: Provider::Codex,
    };
    assert!(matches!(
        desktop.request(Command::Choices(scope.clone())),
        Reply::Choices(_)
    ));
    let Reply::Session(session) = desktop.request(Command::Start(scope, Options::default())) else {
        panic!("could not create a native Codex session")
    };
    desktop.id += 1;
    let send = desktop.id;
    desktop
        .submit(
            send,
            Command::Send(
                session.key.clone(),
                "Run over the VM WebSocket.".into(),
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
                (completed).then_some(())
            }
            Event::Completed(id, result) if id == send => {
                if let Err(error) = result {
                    panic!("native Codex request failed: {error}");
                }
                completed = true;
                turn_completed.then_some(())
            }
            Event::Completed(_, Err(error)) => panic!("native Codex request failed: {error}"),
            _ => None,
        },
        _ => None,
    });
    assert!(streamed.contains("Codex ran over the VM WebSocket."));
}

mod parity;
mod personal;

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py --real-codex BINARY --approval"]
fn native_pending_approval_over_openssh() {
    let (mut desktop, fixture) = attach();
    let scope = Scope {
        project: desktop.binding.project.clone(),
        provider: Provider::Codex,
    };
    let Reply::Session(s) = desktop.request(Command::Start(scope, Options::default())) else {
        panic!()
    };
    fs::write(fixture.join("first-send"), "").unwrap();
    desktop.id += 1;
    desktop
        .submit(
            desktop.id,
            Command::Send(
                s.key.clone(),
                "Create the fixture directory.".into(),
                Options::default(),
                Vec::new(),
                None,
                None,
            ),
        )
        .unwrap();
    let pending = |n: Notice| match n {
        Notice::Event(e) => match *e {
            Event::Approvals(a) => a.first().cloned(),
            Event::Completed(_, Err(e)) => panic!("Failed to send: {e}"),
            _ => None,
        },
        _ => None,
    };
    let before = desktop.until(pending);
    fs::write(fixture.join("reconnecting"), "").unwrap();
    desktop.interrupt_link();
    desktop.approvals.clear(); // Require the new Codex connection to produce the approval.
    desktop.request(Command::Resume(s.key.clone()));
    let after = desktop
        .approvals
        .iter()
        .find(|a| a.session_id == before.session_id)
        .cloned()
        .unwrap_or_else(|| desktop.until(pending));
    assert_eq!(after.session_id.as_deref(), Some(s.key.id.as_str()));
    assert_eq!(after.summary, before.summary);
    assert!(matches!(
        desktop.request(Command::Cancel(s.key.clone())),
        Reply::Done
    ));
    let Reply::History(history) = desktop.request(Command::History(s.key, None)) else {
        panic!("could not read the interrupted turn");
    };
    assert_eq!(history.data.last().unwrap()["status"], "interrupted");
    assert!(!fixture.join("approval-fixture").exists());
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py --real-codex BINARY"]
fn native_new_session_over_openssh() {
    let (mut desktop, fixture) = attach();
    let scope = Scope {
        project: desktop.binding.project.clone(),
        provider: Provider::Codex,
    };
    parity::checkout(&mut desktop);
    assert!(matches!(
        desktop.request(Command::Choices(scope.clone())),
        Reply::Choices(_)
    ));
    let Reply::Sessions(before) = desktop.request(Command::List(scope.clone())) else {
        panic!("could not list sessions")
    };
    assert!(
        before.is_empty(),
        "isolated VM checkout already contained sessions"
    );
    let Reply::Session(s) = desktop.request(Command::Start(scope, Options::default())) else {
        panic!("could not create a native session")
    };
    {
        fs::write(fixture.join("first-send"), "").unwrap();
        desktop.id += 1;
        desktop
            .submit(
                desktop.id,
                Command::Send(
                    s.key.clone(),
                    "Confirm the checkout.".into(),
                    Options::default(),
                    Vec::new(),
                    None,
                    None,
                ),
            )
            .unwrap();
        let mut text = String::new();
        desktop.until(|n| match n {
            Notice::Event(e) => match *e {
                Event::Codex(e) if e.method == "item/agentMessage/delta" => {
                    text.push_str(e.params["delta"].as_str().unwrap());
                    None
                }
                Event::Codex(e) if e.method == "turn/completed" => {
                    assert_eq!(
                        e.params["turn"]["status"], "completed",
                        "{:?}",
                        e.params["turn"]["error"]
                    );
                    Some(())
                }
                Event::Completed(_, Err(e)) => panic!("Native send failed: {e}"),
                _ => None,
            },
            _ => None,
        });
        assert!(
            text.contains("Confirmed in the VM checkout."),
            "native text was not streamed"
        );
    }
    fs::write(
        fixture.join("native-session.json"),
        serde_json::to_vec(&s.key).unwrap(),
    )
    .unwrap();
    fs::write(fixture.join("reconnecting"), "").unwrap();
    desktop.interrupt_link();
    assert!(
        matches!(desktop.request(Command::List(s.key.scope.clone())),Reply::Sessions(rows) if rows.iter().any(|r|r.key==s.key))
    );
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py --real-codex BINARY"]
fn native_resume_after_vm_stop() {
    let (mut desktop, fixture) = attach();
    let key: SessionKey =
        serde_json::from_slice(&fs::read(fixture.join("native-session.json")).unwrap()).unwrap();
    assert!(
        matches!(desktop.request(Command::List(key.scope.clone())),Reply::Sessions(s) if s.len()==1 && s[0].key==key)
    );
    assert!(
        matches!(desktop.request(Command::Resume(key.clone())), Reply::Session(s) if s.key == key)
    );
    let Reply::History(p) = desktop.request(Command::History(key, None)) else {
        panic!("missing Codex history")
    };
    assert!(p
        .data
        .iter()
        .any(|turn| turn["items"].as_array().is_some_and(|items| items
            .iter()
            .any(|item| item["type"] == "agentMessage"
                && item["text"] == "Confirmed in the VM checkout."))));
}

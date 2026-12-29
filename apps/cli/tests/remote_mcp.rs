//! Drive the real stdio client, loopback API, Desktop workspace and native
//! bindings. Only the OpenSSH transport and provider replies are fixtures.
use caelum_api::Server;
use caelum_core::{
    application::{
        Command, Event, FeedSession, Provider, Reply, SessionKey, Summary, Task, TaskReply,
        Workspace,
    },
    remote::native::{lane, Binding},
};
use caelum_protocol::{GitRepositoryStatus, OpenCodeEvent, QuestionPrompt};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, ChildStdin, Command as Process, Stdio},
    sync::mpsc,
    time::Duration,
};

const MODEL: &str = "openai/gpt-6.3-astra";

// Run the fixture in a child so no other test can inherit its PATH or HOME.
#[test]
fn five_ssh_workers_share_one_desktop_and_stdio_client() {
    if std::env::var_os("CAELUM_TEST_MCP_CHILD").is_some() {
        exercise();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let ssh = home.join("ssh");
    fs::write(
        &ssh,
        r#"#!/bin/sh
set -eu
case "$*" in
    *offline.fixture*) echo 'Connection refused' >&2; exit 1 ;;
    *aegis.fixture*|*other.fixture*) ;;
    *) exit 2 ;;
esac
case "$*" in
    *'BatchMode=yes'*'StrictHostKeyChecking=yes'*'ForwardAgent=no'*' -M '*) exec cat ;;
    *'ProxyCommand=false'*'BatchMode=yes'*) for arg do :; done; exec sh -c "$arg" ;;
    *) exit 3 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(ssh, fs::Permissions::from_mode(0o700)).unwrap();
    let result = Process::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "five_ssh_workers_share_one_desktop_and_stdio_client",
            "--nocapture",
        ])
        .env("CAELUM_TEST_MCP_CHILD", "1")
        .env("HOME", &home)
        .env(
            "PATH",
            format!("{}:{}", home.display(), std::env::var("PATH").unwrap()),
        )
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .current_dir(&home)
        .status()
        .unwrap();
    assert!(result.success());
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Process::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

enum Wake {
    Desktop,
    Response(Value),
}

struct Client {
    child: Child,
    input: ChildStdin,
    rx: mpsc::Receiver<Wake>,
    server: Server,
    app: Workspace,
    sent: BTreeMap<String, Vec<String>>,
    next_git_branch: Option<String>,
}

impl Client {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let wake = tx.clone();
        let state = std::env::current_dir().unwrap().join("fixture.json");
        let server = Server::start(state.with_extension("api.json"), move || {
            let _ = wake.send(Wake::Desktop);
        })
        .unwrap();
        let mut child = Process::new(env!("CARGO_BIN_EXE_caelum"))
            .env("CAELUM_STATE", state)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let _ = tx.send(Wake::Response(
                    serde_json::from_str(&line.unwrap()).unwrap(),
                ));
            }
        });
        let input = child.stdin.take().unwrap();
        Self {
            child,
            input,
            rx,
            server,
            app: Workspace::default(),
            sent: BTreeMap::new(),
            next_git_branch: None,
        }
    }

    fn send(&mut self, id: usize, name: &str, args: Value) {
        let msg = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}});
        writeln!(self.input, "{msg}").unwrap();
    }

    fn call(&mut self, name: &str, args: Value) -> Value {
        self.send(0, name, args);
        self.receive(1, false).remove(&0).unwrap()
    }

    fn reject(&mut self, name: &str, args: Value, reason: &str) {
        self.send(0, name, args);
        let out = self.receive(1, true);
        assert!(out[&0].as_str().unwrap().contains(reason), "{out:?}");
    }

    fn receive(&mut self, count: usize, error: bool) -> BTreeMap<usize, Value> {
        let mut replies = BTreeMap::new();
        let mut commands = vec![];
        let mut waiting_for_probes = count > 1;
        while replies.len() < count {
            match self
                .rx
                .recv_timeout(Duration::from_secs(15))
                .expect("MCP stalled")
            {
                Wake::Desktop => {
                    self.server.poll(&mut self.app, false);
                    commands.extend(self.app.commands());
                    // Hold the catalogue replies until every concurrent launch
                    // reaches Desktop. A serial stdio adapter would deadlock.
                    if waiting_for_probes {
                        if commands
                            .iter()
                            .filter(|(_, c)| matches!(c, Command::Choices(_)))
                            .count()
                            < count
                        {
                            continue;
                        }
                        waiting_for_probes = false;
                    }
                    while let Some((id, command)) = commands.pop() {
                        self.drive(id, command);
                        commands.extend(self.app.commands());
                    }
                }
                Wake::Response(reply) => {
                    assert_eq!(reply["result"]["isError"], error, "{reply}");
                    let text = &reply["result"]["content"][0]["text"];
                    let value = if error {
                        text.clone()
                    } else {
                        serde_json::from_str(text.as_str().unwrap()).unwrap()
                    };
                    assert!(replies
                        .insert(reply["id"].as_u64().unwrap() as usize, value)
                        .is_none());
                }
            }
        }
        replies
    }

    fn drive(&mut self, id: u64, mut cmd: Command) {
        let Some(project) = Binding::owner(&mut cmd) else {
            return;
        };
        let checkout = self
            .app
            .native_checkout(project)
            .expect("must never run locally");
        let binding =
            Binding::new(lane(project).unwrap(), &checkout.native_target().unwrap()).unwrap();
        let cmd = binding.outgoing(cmd).unwrap();
        let reply = match cmd {
            Command::Choices(_) => Reply::Choices(
                serde_json::from_value(json!({
                    "models":[{"id":MODEL,"name":"Astra","efforts":[{"id":"high","name":"High"}]}],
                    "agents":[],"defaultModel":MODEL
                }))
                .unwrap(),
            ),
            Command::Task(Task::Git { project }) => Reply::Task(TaskReply::Git(
                GitRepositoryStatus {
                    branch: Some(self.next_git_branch.take().unwrap_or_else(|| {
                        git(Path::new(&project), &["branch", "--show-current"])
                    })),
                    repository_root: Some(project.clone()),
                    project_path: project,
                    changes: vec![],
                },
                vec![],
            )),
            Command::Start(scope, options) => {
                assert_eq!(scope.provider, Provider::OpenCode);
                assert_eq!(options.model.as_deref(), Some(MODEL));
                assert_eq!(options.effort.as_deref(), Some("high"));
                // Deliberately reuse the provider ID in every independent lane.
                Reply::Session(Summary {
                    key: SessionKey {
                        scope,
                        id: "ses_shared".into(),
                    },
                    updated_at: None,
                    parent_id: None,
                    title: "Provider title".into(),
                    working: false,
                    options,
                })
            }
            Command::Send(key, prompt, options, ..) => {
                assert_eq!(options.effort.as_deref(), Some("high"));
                self.sent.entry(key.scope.project).or_default().push(prompt);
                Reply::Done
            }
            Command::Resume(key) => {
                assert_eq!(key.id, "ses_shared");
                Reply::Resumed(
                    Summary {
                        key,
                        title: "Provider title".into(),
                        working: true,
                        updated_at: None,
                        parent_id: None,
                        options: Default::default(),
                    },
                    serde_json::from_value(json!({"data":[],"isWorking":true})).unwrap(),
                )
            }
            Command::List(_) | Command::ListArchived(_) => Reply::Sessions(vec![]),
            Command::Commands(_) => Reply::Commands(vec![]),
            Command::Shells(_) => Reply::Shells(vec![]),
            Command::Inbox(_) => Reply::Inbox(vec![]),
            // Desktop also refreshes the file browser and session metadata.
            Command::Details(_) | Command::Task(Task::Directory { .. } | Task::Discover { .. }) => {
                return
            }
            other => panic!("Unexpected command: {other:?}"),
        };
        self.app
            .apply(binding.incoming(Event::Completed(id, Ok(reply))).unwrap());
    }

    fn event(&mut self, i: usize, method: &str, mut data: Value) {
        data["sessionID"] = json!("ses_shared");
        let project = &self.app.sessions[i].scope.project;
        let target = self
            .app
            .native_checkout(project)
            .unwrap()
            .native_target()
            .unwrap();
        let binding = Binding::new(lane(project).unwrap(), &target).unwrap();
        let event = Event::OpenCode(OpenCodeEvent {
            project_path: target.checkout_root,
            event_type: method.into(),
            data,
            id: None,
            created: None,
            location: None,
        });
        self.app.apply(binding.incoming(event).unwrap());
    }
}

fn exercise() {
    let home = std::env::current_dir().unwrap();
    let repo = home.join("repo 'with spaces'");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(
        &repo,
        &[
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "user.name=Fixture",
            "commit",
            "--allow-empty",
            "-m",
            "base",
        ],
    );
    let mut client = Client::new();
    let host = client
        .app
        .save_ssh_machine(None, "boat:prod", "aegis.fixture", None)
        .unwrap();
    let other = client
        .app
        .save_ssh_machine(None, "Other", "other.fixture", None)
        .unwrap();
    client
        .app
        .save_ssh_machine(None, "Offline", "offline.fixture", None)
        .unwrap();
    client
        .app
        .register_ssh_checkout(&host, repo.to_str().unwrap(), Provider::OpenCode)
        .unwrap();
    let machines = client.call("machines_list", json!({}));
    assert!(machines
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["id"] == host && m["name"] == "boat:prod"));
    let mut tasks = Vec::new();
    for number in [728, 729, 734] {
        let branch = format!("bug-{number}");
        let path = home.join(format!(".caelum/checkouts/caelum-{branch}"));
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-b",
                &branch,
                path.to_str().unwrap(),
                "main",
            ],
        );
        fs::write(path.join("unsaved"), "untouched").unwrap();
        tasks.push((path, branch));
    }
    let available = client.call("worktrees_list", json!({"machine":"boat:prod"}));
    assert_eq!(available.as_array().unwrap().len(), 4);
    let alias = home.join("alias");
    std::os::unix::fs::symlink(&repo, &alias).unwrap();
    let canonical = client.call("worktrees_list", json!({"machine":host,"worktree":alias}));
    assert_eq!(canonical[0]["path"], json!(repo));
    let missing = home.join(".caelum/checkouts/missing");
    let unavailable = client.call("worktrees_list", json!({"machine":host,"worktree":missing}));
    assert_eq!(unavailable[0]["available"], false);
    assert!(!missing.exists());
    for (path, branch) in &tasks {
        assert!(available
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["machine"] == host
                && t["path"] == json!(path)
                && t["branch"] == *branch
                && t["available"] == true));
    }
    client.reject(
        "worktrees_list",
        json!({"machine":"Offline"}),
        "Connection refused",
    );
    client.reject(
        "sessions_create",
        json!({"machine":"Offline","worktree":repo,"provider":"antigravity"}),
        "Choose opencode or codex",
    );
    client.reject(
        "sessions_create",
        json!({"machine":"Offline","worktree":repo,"provider":"codex","effort":"high","variant":"low"}),
        "Use either effort or variant",
    );
    client.reject(
        "sessions_create",
        json!({"machine":"missing","worktree":repo,"provider":"opencode"}),
        "Unknown SSH machine",
    );
    client.reject(
        "sessions_create",
        json!({"machine":host,"worktree":home,"provider":"opencode"}),
        "top-level",
    );
    client.reject(
        "sessions_create",
        json!({"machine":host,"worktree":repo,"provider":"opencode","expected_branch":"other"}),
        "found main",
    );
    // Simulate the user changing branches during provider startup.
    client.next_git_branch = Some("changed".into());
    client.reject("sessions_create",
        json!({"machine":host,"worktree":repo,"provider":"opencode","expected_branch":"main","prompt":"Do not send"}),
        "found changed");
    client.reject(
        "sessions_create",
        json!({"machine":host,"worktree":repo,"provider":"opencode","model":"missing"}),
        "unavailable",
    );
    client.reject(
        "sessions_create",
        json!({"machine":host,"worktree":repo,"provider":"opencode","variant":"impossible"}),
        "Unsupported reasoning",
    );
    assert!(client.app.sessions.is_empty());
    let launch = |path: &Path, branch: &str| {
        json!({"machine":host,"worktree":path,"provider":"opencode",
        "expected_branch":branch,"model":MODEL,"effort":"high","title":branch,"prompt":format!("Start {branch}")})
    };
    let members =
        json!([{"worktree":tasks[1].0,"access":"write"},{"worktree":tasks[2].0,"access":"write"}]);
    let group = json!({"worktree":tasks[0].0,"projects":members});
    client.call(
        "groups_save",
        json!({"name":"Aegis group","machine":"boat:prod","group":group}),
    );
    assert_eq!(
        client.call("groups_list", json!({}))["Aegis group"]["projects"],
        members
    );
    let mut args = launch(&tasks[0].0, &tasks[0].1);
    args["projects"] = json!([{"worktree":tasks[1].0,"access":"read"}]);
    client.reject("sessions_create", args, "read-only");
    for (i, (path, branch)) in tasks.iter().enumerate() {
        let mut args = launch(path, branch);
        if i == 0 {
            args["group"] = json!("Aegis group");
        }
        client.send(i, "sessions_create", args);
    }
    let mut replies = client.receive(3, false);
    assert_eq!(replies[&0]["projects"], members);
    client.call("groups_delete", json!({"name":"Aegis group"}));
    for number in [1, 2] {
        let branch = format!("feature-{number}");
        let args = json!({"machine":"boat:prod","worktree":repo,"base":"main","branch":branch});
        let created = client.call("worktrees_create", args.clone());
        assert_eq!(created["branch"], branch);
        let path = Path::new(created["path"].as_str().unwrap()).to_owned();
        assert_eq!(
            git(&path, &["rev-parse", "HEAD"]),
            git(&repo, &["rev-parse", "main"])
        );
        client.reject("worktrees_create", args, "already exists");
        replies.insert(
            tasks.len(),
            client.call("sessions_create", launch(&path, &branch)),
        );
        tasks.push((path, branch));
    }
    assert_eq!(client.app.selected, None);
    assert_eq!(client.app.sidebar_sessions(None, "", false).len(), 5);
    assert_eq!(client.sent.len(), 5);
    let mut ids = HashSet::new();
    for (n, (path, branch)) in tasks.iter().enumerate() {
        let result = &replies[&n];
        let id = &result["id"];
        assert!(ids.insert(id.clone()));
        assert_eq!(result["title"], *branch);
        assert_eq!(result["branch"], *branch);
        assert_eq!(result["machine"], host);
        assert_eq!(result["worktree"], json!(path));
        assert_eq!(result["model"], MODEL);
        assert_eq!(result["effort"], "high");
        assert_eq!(
            client.sent[path.to_str().unwrap()],
            [format!("Start {branch}")]
        );
        let i = client
            .app
            .sessions
            .iter()
            .position(|s| s.local_id.to_string() == *id)
            .unwrap();
        let matches = client.app.sidebar_sessions(None, branch, false);
        assert!(matches.contains(&FeedSession::Local(i)));
        if matches!(n, 1 | 2) {
            let primary = client
                .app
                .sessions
                .iter()
                .position(|s| s.local_id.to_string() == replies[&0]["id"])
                .unwrap();
            assert!(matches.contains(&FeedSession::Local(primary)));
            assert_eq!(matches.len(), 2);
        } else {
            assert_eq!(matches.len(), 1);
        }
        assert_eq!(
            client.app.session_branch(&client.app.sessions[i]),
            Some(branch.as_str())
        );
        client.event(i, "session.renamed", json!({"title":"Provider title"}));
        client.event(i, "session.execution.started", json!({}));
        client.event(
            i,
            "session.text.delta",
            json!({"assistantMessageID":"answer","delta":branch}),
        );
        client.event(
            i,
            "session.tool.called",
            json!({"id":"tool","name":"read","input":{"path":"README"}}),
        );
        let history = client.call("sessions_read", json!({"id":id}));
        let messages = history["messages"].as_array().unwrap();
        assert!(
            messages
                .iter()
                .any(|m| m["kind"] == "assistant" && m["text"] == *branch),
            "{history}"
        );
        assert!(messages.iter().any(|m| m["kind"] == "tool"), "{history}");
        if n >= 3 {
            client.call("sessions_send", json!({"id":id,"prompt":"Follow up"}));
        } else {
            assert_eq!(
                fs::read_to_string(path.join("unsaved")).unwrap(),
                "untouched"
            );
        }
        let status = client.call("sessions_status", json!({"id":id}));
        assert_eq!(status["title"], *branch);
        assert_eq!(status["queued"], usize::from(n >= 3));
        assert_eq!(status["status"], "working");
    }
    let list = client.call("sessions_list", json!({}));
    assert_eq!(list.as_array().unwrap().len(), 5);
    client.event(
        0,
        "session.execution.failed",
        json!({"error":{"message":"fixture failure"}}),
    );
    let first = client.app.sessions[0].local_id.to_string();
    let failed = client.call("sessions_status", json!({"id":first}));
    assert_eq!(failed["status"], "error");
    assert_eq!(failed["error"], "fixture failure");
    let second = &client.app.sessions[1];
    let id = second.local_id.to_string();
    client.app.apply(Event::Questions(vec![QuestionPrompt {
        project_path: second.scope.project.clone(),
        provider: "opencode".into(),
        session_id: "ses_shared".into(),
        request_id: "q1".into(),
        title: "Decision".into(),
        fields: vec![],
    }]));
    assert_eq!(
        client.call("sessions_status", json!({"id":id}))["status"],
        "needs_input"
    );
    let project = client.app.sessions[4].scope.project.clone();
    let id = client.app.sessions[4].local_id.to_string();
    for event in client.app.native_connection_lost(&project) {
        client.app.apply(event);
    }
    assert_eq!(
        client.call("sessions_status", json!({"id":id}))["status"],
        "disconnected"
    );
    client.app.native_connected(&project);
    client.call("sessions_list", json!({}));
    let reconnected = client.call("sessions_status", json!({"id":id}));
    assert_eq!(reconnected["status"], "working", "{reconnected}");
    assert_eq!(reconnected["queued"], 1);
    assert_eq!(reconnected["title"], "feature-2");
    assert_eq!(client.app.sidebar_sessions(None, "", false).len(), 5);
    let mut args = launch(&tasks[0].0, &tasks[0].1);
    args["machine"] = json!(other);
    args.as_object_mut().unwrap().remove("prompt");
    let separate = client.call("sessions_create", args);
    assert_eq!(separate["machine"], other);
    let updated = client.call(
        "sessions_projects",
        json!({"id":separate["id"],"projects":members}),
    );
    assert_eq!(updated["projects"], members);
    client.reject(
        "sessions_projects",
        json!({"id":separate["id"],"projects":[{"worktree":missing,"access":"write"}]}),
        "Missing",
    );
    assert_eq!(
        client.call("sessions_status", json!({"id":separate["id"]}))["projects"],
        members
    );
    assert_ne!(
        client.app.sessions[5].scope,
        client
            .app
            .sessions
            .iter()
            .find(|s| s.local_id.to_string() == replies[&0]["id"])
            .unwrap()
            .scope
    );
    assert!(client.sent.values().all(|prompts| prompts.len() == 1));
    let snapshot = client.app.snapshot();
    client.app = Workspace::default();
    client.app.enable_store(home.join("restore.json"));
    let (load, _) = client.app.commands().pop().unwrap();
    client.app.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(snapshot)))),
    ));
    assert!(!client
        .app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Start(..) | Command::Send(..))));
    let restored = client.call("sessions_list", json!({}));
    assert_eq!(restored.as_array().unwrap().len(), 6);
    assert_eq!(
        client.call("sessions_status", json!({"id":replies[&0]["id"]}))["projects"],
        members
    );
    for id in ids {
        assert_eq!(
            restored
                .as_array()
                .unwrap()
                .iter()
                .filter(|s| s["id"] == id)
                .count(),
            1
        );
    }
    drop(client.input);
    assert!(client.child.wait().unwrap().success());
}

use super::*;
use crate::application::{
    commands::CodexCommand, CodexPermissions, Command, Event, Options, Provider, ProviderRuntime,
    Reply, Runtime, Scope, SessionKey, Steering,
};

struct Fixture {
    runtime: Runtime,
    wake: Receiver<()>,
    scope: Scope,
    _directory: TestDirectory,
}

impl Fixture {
    fn new() -> Self {
        let directory = TestDirectory::new();
        let root = directory.project().canonicalize().unwrap();
        fs::write(root.join("record-start"), "").unwrap();
        let mut providers = ProviderRuntime::default();
        providers.codex = CodexProvider::with_executable(
            providers.processes.clone(),
            providers.approvals.clone(),
            providers.questions.clone(),
            directory.fake_codex(true),
        );
        let (tx, wake) = std::sync::mpsc::channel();
        let runtime = Runtime::with_providers(providers, move || {
            let _ = tx.send(());
        });
        Self {
            runtime,
            wake,
            scope: Scope {
                project: root.display().to_string(),
                provider: Provider::Codex,
            },
            _directory: directory,
        }
    }

    fn key(&self) -> SessionKey {
        SessionKey {
            scope: self.scope.clone(),
            id: "thread-existing".into(),
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        Path::new(&self.scope.project).join(name)
    }

    fn recorded(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.file(name)).unwrap()).unwrap()
    }

    fn execute(&mut self, command: Command) -> Result<Reply, String> {
        self.runtime.submit(1, command).unwrap();
        loop {
            self.wake.recv_timeout(Duration::from_secs(5)).unwrap();
            for event in self.runtime.drain() {
                if let Event::Completed(1, reply) = event {
                    return reply;
                }
            }
        }
    }

    fn run(&mut self, command: Command) -> Reply {
        self.execute(command).unwrap()
    }
}

#[test]
fn runtime_details_keep_line_counts_after_branch_discovery() {
    let mut f = Fixture::new();
    let Reply::Details(branch) = f.run(Command::BranchDetails(f.key())) else {
        panic!("expected branch details");
    };
    assert_eq!(branch.branch.as_deref(), Some("feature/sidebar"));
    assert_eq!(branch.changes, None);
    let Reply::Details(full) = f.run(Command::Details(f.key())) else {
        panic!("expected full details");
    };
    assert_eq!(full.branch, branch.branch);
    assert_eq!(
        full.changes,
        Some(LineChanges {
            additions: 4,
            deletions: 1,
        })
    );
}

#[test]
fn models_keep_their_own_tiers_and_resolve_the_configured_fast_alias() {
    let mut f = Fixture::new();
    let Reply::Choices(choices) = f.run(Command::Choices(f.scope.clone())) else {
        panic!()
    };
    let model = &choices.models[0];
    assert_eq!(model.service_tiers[0].id, "priority");
    assert_eq!(model.service_tiers[0].name, "Fast");
    assert_eq!(
        model.service_tiers[0].description,
        "2x speed, increased usage"
    );
    assert_eq!(model.default_service_tier.as_deref(), Some("priority"));
    assert!(choices
        .models
        .last()
        .unwrap()
        .default_service_tier
        .is_none());
    fs::write(f.file("fast-config"), "").unwrap();
    let Reply::Choices(choices) = f.run(Command::Choices(f.scope.clone())) else {
        panic!()
    };
    let configured = choices
        .models
        .iter()
        .find(|m| Some(&m.id) == choices.default_model.as_ref())
        .unwrap();
    assert_eq!(configured.default_service_tier.as_deref(), Some("priority"));
    assert!(choices.models[1].service_tiers.is_empty());
    assert!(choices.models[1].default_service_tier.is_none());
}

#[test]
fn fast_and_guardian_round_trip_and_can_be_explicitly_disabled() {
    let mut f = Fixture::new();
    let Reply::Session(saved) = f.run(Command::Resume(f.key())) else {
        panic!()
    };
    assert_eq!(
        saved.options.permissions,
        Some(CodexPermissions::AutoReview)
    );
    assert_eq!(saved.options.service_tier.as_deref(), Some("priority"));
    let Reply::Session(session) = f.run(Command::Start(f.scope.clone(), saved.options.clone()))
    else {
        panic!()
    };
    let start = f.recorded("start-request.json");
    assert_eq!(start["serviceTier"], "priority");
    assert_eq!(start["approvalsReviewer"], "auto_review");
    assert_eq!(start["approvalPolicy"], "on-request");
    assert_eq!(start["sandbox"], "workspace-write");
    for (tier, permissions, reviewer, policy) in [
        (
            "priority",
            CodexPermissions::AutoReview,
            "auto_review",
            "on-request",
        ),
        ("default", CodexPermissions::Ask, "user", "untrusted"),
        ("default", CodexPermissions::FullAccess, "user", "never"),
        ("default", CodexPermissions::AutoWorkspace, "user", "never"),
    ] {
        let options = Options {
            service_tier: Some(tier.into()),
            permissions: Some(permissions),
            ..Default::default()
        };
        assert!(matches!(
            f.run(Command::Send(
                session.key.clone(),
                "go".into(),
                options,
                vec![],
                None,
                None
            )),
            Reply::Sent(_)
        ));
        let turn = f.recorded("turn-request.json");
        assert_eq!(turn["serviceTier"], tier);
        assert_eq!(turn["approvalsReviewer"], reviewer);
        assert_eq!(turn["approvalPolicy"], policy);
        if permissions == CodexPermissions::AutoReview {
            assert_eq!(
                turn["sandboxPolicy"],
                json!({"type":"workspaceWrite","networkAccess":false})
            );
        }
        let Reply::Session(resumed) = f.run(Command::Resume(session.key.clone())) else {
            panic!()
        };
        assert_eq!(resumed.options.permissions, Some(permissions));
        assert_eq!(resumed.options.service_tier.as_deref(), Some(tier));
    }
}

#[test]
fn commands_are_owned_native_requests_even_when_compaction_has_no_turn_reply() {
    let mut f = Fixture::new();
    let Reply::Commands(commands) = f.run(Command::Commands(f.scope.clone())) else {
        panic!()
    };
    assert_eq!(
        commands.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["compact", "review"]
    );
    let foreign = SessionKey {
        id: "foreign-thread".into(),
        ..f.key()
    };
    assert!(f
        .execute(Command::RunCodexCommand(foreign, CodexCommand::Compact))
        .is_err());
    for (command, method, params) in [
        (
            CodexCommand::Compact,
            "thread/compact/start",
            json!({"threadId":"thread-existing"}),
        ),
        (
            CodexCommand::Review(String::new()),
            "review/start",
            json!({"threadId":"thread-existing","target":{"type":"uncommittedChanges"}}),
        ),
        (
            CodexCommand::Review("check tests".into()),
            "review/start",
            json!({"threadId":"thread-existing","target":{"type":"custom","instructions":"check tests"}}),
        ),
    ] {
        assert!(matches!(
            f.run(Command::RunCodexCommand(f.key(), command)),
            Reply::Done
        ));
        let request = f.recorded("command-request.json");
        assert_eq!(request["method"], method);
        assert_eq!(request["params"], params);
    }
    fs::write(f.file("command-error"), "").unwrap();
    let error = f
        .execute(Command::RunCodexCommand(f.key(), CodexCommand::Compact))
        .unwrap_err();
    assert!(error.contains("command failed"));
    assert!(!f.file("turn-request.json").exists());
}

#[test]
fn enabled_checkout_skills_resolve_to_native_inputs_for_turns_and_steering() {
    let mut f = Fixture::new();
    let Reply::Skills(skills) = f.run(Command::Skills(f.scope.clone())) else {
        panic!()
    };
    assert_eq!(skills.len(), 2);
    assert_eq!(skills[0].id, "ship");
    assert_eq!(skills[0].name, "Ship changes");
    assert_eq!(skills[0].description, "Check the release");
    assert_eq!(skills[1].description, "Full description");
    let send = |key, id: &str| {
        Command::Send(
            key,
            "stay-active".into(),
            Options::default(),
            vec![id.into()],
            None,
            None,
        )
    };
    assert!(f.execute(send(f.key(), "hidden")).is_err());
    assert!(!f.file("turn-request.json").exists());
    f.run(send(f.key(), "ship"));
    let input = json!({"type":"skill", "name":"ship", "path": f.file("ship/SKILL.md")});
    let turn = f.recorded("turn-request.json");
    assert_eq!(turn["input"][1], input);
    assert!(turn.get("serviceTier").is_none());
    f.run(Command::Steer(
        f.key(),
        "use $ship".into(),
        Steering::Codex {
            expected_turn_id: "turn-active".into(),
            skills: vec!["ship".into()],
        },
    ));
    assert_eq!(f.recorded("steer-request.json")["input"][1], input);
}

use super::*;
use crate::{
    antigravity::AntigravityProvider,
    application::{Command, Provider},
};
use std::{fs, time::Duration};

#[test]
fn antigravity_runtime_discovers_skills_and_reviews_the_pre_prompt_git_tree() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("repo");
    fs::create_dir(&project).unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.name", "Test"],
        vec!["config", "user.email", "test@example.com"],
    ] {
        assert!(std::process::Command::new("git")
            .current_dir(&project)
            .args(args)
            .status()
            .unwrap()
            .success());
    }
    let file = project.join("a.txt");
    fs::write(&file, "before\n").unwrap();
    let scope = Scope {
        project: project
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        provider: Provider::Antigravity,
    };
    let server = dir.path().join("fake-agy");
    crate::test_support::write_executable(
        &server,
        include_str!("../../../antigravity/tests/fixtures/server.py"),
    );
    let mut runtime = ProviderRuntime::default();
    runtime.antigravity = AntigravityProvider::with_executable(
        Some(server),
        runtime.processes.clone(),
        runtime.approvals.clone(),
        runtime.questions.clone(),
    );
    let skills = runtime
        .execute(&mut Command::Skills(scope.clone()))
        .unwrap();
    assert!(
        matches!(skills, Reply::Skills(items) if items.len() == 1 && items[0].id == "review-repo")
    );
    let options = Options::default();
    let key = runtime.start_antigravity(&scope, &options).unwrap().key;
    let events = runtime.antigravity.subscribe();
    runtime
        .antigravity
        .send_prompt_with_options(
            &scope.project,
            &key.id,
            "/review-repo Inspect a.txt",
            None,
            None,
            None,
        )
        .unwrap();
    while events.recv_timeout(Duration::from_secs(5)).unwrap().method != "antigravity/turnCompleted"
    {
    }
    let sent = runtime
        .execute(&mut Command::Send(
            key.clone(),
            "/compact".into(),
            options,
            vec![],
            None,
            None,
        ))
        .unwrap();
    let Reply::Sent(Some(checkpoint)) = sent else {
        panic!("missing pre-turn checkpoint")
    };
    assert_eq!(checkpoint.prompt_excerpt, "/compact");
    loop {
        let event = events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_ne!(
            event.method, "agent_message_chunk",
            "compact should not send a chat reply"
        );
        if event.method == "antigravity/turnCompleted" {
            assert_eq!(event.params["stopReason"], "end_turn");
            break;
        }
    }
    fs::write(&file, "after\n").unwrap();
    let reviewed = runtime
        .execute(&mut Command::CheckpointFiles(
            key,
            checkpoint.tree_oid.clone(),
            String::new(),
        ))
        .unwrap();
    let Reply::ReviewedCheckpointFiles {
        paths,
        working_tree,
    } = reviewed
    else {
        panic!("missing review tree")
    };
    assert_eq!(paths, ["a.txt"]);
    assert_ne!(working_tree, checkpoint.tree_oid);
    fs::write(&file, "unreviewed\n").unwrap();
    assert!(crate::checkpoints::restore_reviewed(
        &scope.project,
        &checkpoint.tree_oid,
        Some(&working_tree),
        None
    )
    .is_err());
    assert_eq!(fs::read_to_string(file).unwrap(), "unreviewed\n");
    runtime.shutdown();
}

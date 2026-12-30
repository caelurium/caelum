use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
use caelum_core::checkpoints::CheckpointDiff;

#[test]
fn checkpoint_restore_requires_the_reviewed_selection_and_an_idle_checkout() {
    let mut rt = design_runtime("checkpoints", (800., 620.));
    click(&mut rt, "checkpoint-restore");
    click(&mut rt, "cancel-checkpoint-restore");
    assert!(rt.find("checkpoint-diff-body").is_some());
    click(&mut rt, "checkpoint-restore");
    rt.update(|s, _| live_mut(s).app.sessions[0].conversation.set_working(true));
    advance(&mut rt, 0.2);
    assert!(!element(&rt, "confirm-checkpoint-restore").focusable);
    assert!(
        !live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Task(Task::RestoreCheckpoint { .. })))
    );
    rt.update(|s, _| live_mut(s).app.sessions[0].conversation.set_working(false));
    advance(&mut rt, 0.2);
    click(&mut rt, "confirm-checkpoint-restore");
    let expected = live(&rt.state).app.sessions[0].checkpoints[1]
        .tree_oid
        .clone();
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, c)| matches!(c, Command::Task(Task::RestoreCheckpoint { tree_oid, expected_worktree: Some(tree), edits: None, .. }) if tree_oid == &expected && tree == "reviewed")));
}

#[test]
fn antigravity_checkpoints_review_local_files_before_restore() {
    let mut rt = design_runtime("checkpoints", (800., 620.));
    key(&mut rt, Key::Escape, Mods::default());
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.sessions[0].scope.provider = caelum_core::application::Provider::Antigravity;
        app.commands();
    });
    fill(&mut rt, "live-draft-0", "/checkpoints");
    key(&mut rt, Key::Enter, Mods::default());
    let session = &live(&rt.state).app.sessions[0];
    let checkpoint = session.checkpoints.last().unwrap().tree_oid.clone();
    let project = session.scope.project.clone();
    rt.update(|s, _| {
        let l = live_mut(s);
        let request = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, cmd)| match cmd {
                Command::Task(Task::CheckpointDiff {
                    project: path,
                    tree_oid,
                }) if path == project && tree_oid == checkpoint => Some(id),
                _ => None,
            })
            .unwrap();
        l.apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::CheckpointDiff(CheckpointDiff {
                paths: vec!["src/main.rs".into()],
                diff: "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1 +1 @@\n--- old\n+++ new\n"
                    .into(),
                working_tree: "review-tree".into(),
                truncated: false,
            }))),
        ));
    });
    advance(&mut rt, 0.2);
    let rows = rt.elements();
    assert!(rows.iter().any(|e| e.text.as_deref() == Some("--- old")));
    assert!(rows.iter().any(|e| e.text.as_deref() == Some("+++ new")));
    assert!(
        !rows
            .iter()
            .any(|e| e.text.as_deref() == Some("--- a/src/main.rs"))
    );
    click(&mut rt, "checkpoint-restore");
    click(&mut rt, "confirm-checkpoint-restore");
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, command)| matches!(
                command, Command::Task(Task::RestoreCheckpoint {
                    tree_oid, expected_worktree: Some(tree), paths: Some(paths), ..
                }) if tree_oid == &checkpoint && tree == "review-tree" && paths == &["src/main.rs"]
            ))
    );
}

#[test]
fn late_checkpoint_diff_cannot_replace_the_new_selection() {
    let mut rt = design_runtime("checkpoints", (1280., 900.));
    click(&mut rt, "checkpoint-item-snapshot-0");
    click(&mut rt, "checkpoint-item-snapshot-1");
    rt.update(|s, _| {
        let l = live_mut(s);
        let requests: Vec<_> = l
            .app
            .commands()
            .into_iter()
            .filter_map(|(id, c)| {
                matches!(c, Command::Task(Task::CheckpointDiff { .. })).then_some(id)
            })
            .collect();
        assert_eq!(requests.len(), 2);
        for (&id, name) in requests.iter().rev().zip(["selected", "stale"]) {
            l.apply(Event::Completed(
                id,
                Ok(Reply::Task(TaskReply::CheckpointDiff(CheckpointDiff {
                    paths: vec![name.into()],
                    diff: name.into(),
                    working_tree: name.into(),
                    truncated: false,
                }))),
            ));
        }
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "checkpoint-restore");
    click(&mut rt, "confirm-checkpoint-restore");
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, c)| matches!(c, Command::Task(Task::RestoreCheckpoint { expected_worktree: Some(tree), .. }) if tree == "selected")));
}

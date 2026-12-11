use super::*;

#[test]
fn recorded_turn_summary_expands_files_and_diffs_without_navigating_live_changes() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));

    assert!(rt.find("turn-summary-0-reply").is_some());
    assert!(rt.find("turn-summary-toggle-0-reply").is_some());
    assert!(rt.find("turn-summary-file-0-reply-0").is_none());

    reveal(&mut rt, "turn-summary-toggle-0-reply");
    click(&mut rt, "turn-summary-toggle-0-reply");
    assert!(rt.find("turn-summary-file-0-reply-0").is_some());
    assert!(rt.find("turn-summary-file-0-reply-1").is_some());
    assert!(rt.find("turn-summary-file-0-reply-2").is_some());

    reveal(&mut rt, "turn-summary-file-0-reply-0");
    click(&mut rt, "turn-summary-file-0-reply-0");
    assert!(rt.find("turn-summary-diff-0-reply-0").is_some());
    assert_eq!(
        crate::live::live(&rt.state).panels.screen,
        crate::panels::Screen::Conversation
    );
    assert!(rt.find("changes-diff").is_none());

    reveal(&mut rt, "turn-summary-file-0-reply-0");
    click(&mut rt, "turn-summary-file-0-reply-0");
    assert!(rt.find("turn-summary-diff-0-reply-0").is_none());
    assert!(rt.find("turn-summary-file-0-reply-0").is_some());
}

#[test]
fn only_the_last_response_of_a_turn_owns_the_summary_strip() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    rt.update(|s, _| {
        crate::live::live_mut(s).app.sessions[0]
            .conversation
            .entries
            .push(caelum_core::application::Entry::new(
                "extra".into(),
                caelum_core::application::EntryKind::Assistant,
                "One more response.".into(),
                true,
            ));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-summary-0-extra").is_some());
    assert!(rt.find("turn-summary-0-reply").is_none());
}

#[test]
fn one_file_stays_as_a_direct_row_without_a_redundant_header() {
    let rt = design_runtime("turn-summary-compact", (1280.0, 900.0));
    assert!(rt.find("turn-summary-0-reply").is_some());
    assert!(rt.find("turn-summary-toggle-0-reply").is_none());
    assert!(rt.find("turn-summary-file-0-reply-0").is_some());
    assert!(rt.find("turn-summary-file-0-reply-1").is_none());
}

#[test]
fn turn_summary_is_absent_without_recorded_edits_or_checks() {
    let rt = design_runtime("messages", (1280.0, 900.0));
    assert!(rt.elements().into_iter().all(|element| {
        element
            .key
            .as_deref()
            .is_none_or(|key| !key.starts_with("turn-summary-"))
    }));
}

#[test]
fn review_opens_every_recorded_diff_without_leaving_the_turn() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));

    assert!(rt.find("turn-summary-review-0-reply").is_some());
    click(&mut rt, "turn-summary-review-0-reply");
    for ordinal in 0..3 {
        assert!(
            rt.find(&format!("turn-summary-diff-0-reply-{ordinal}"))
                .is_some()
        );
    }
    assert_eq!(
        crate::live::live(&rt.state).panels.screen,
        crate::panels::Screen::Conversation
    );
    assert!(rt.find("changes-diff").is_none());
}

#[test]
fn undo_opens_the_captured_checkpoint_review_and_only_restores_turn_files() {
    use caelum_core::application::{Command, Task};

    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    click(&mut rt, "turn-summary-undo-0-reply");
    assert_eq!(
        crate::live::live(&rt.state).panels.overlay(),
        Some(crate::panels::Screen::Checkpoints)
    );
    assert!(rt.find("checkpoint-item-turn-1").is_some());
    assert!(rt.find("checkpoint-diff-body").is_some());
    assert!(
        !crate::live::live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, command)| matches!(command, Command::Task(Task::RestoreCheckpoint { .. })))
    );

    click(&mut rt, "checkpoint-restore");
    click(&mut rt, "confirm-checkpoint-restore");
    let expected = crate::live::live(&rt.state).app.sessions[0].checkpoints[0]
        .tree_oid
        .clone();
    let command = crate::live::live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find_map(|(_, command)| match command {
            Command::Task(Task::RestoreCheckpoint {
                tree_oid,
                expected_worktree,
                paths,
                edits,
                ..
            }) => Some((tree_oid, expected_worktree, paths, edits)),
            _ => None,
        })
        .expect("turn-scoped restore command");
    assert_eq!(command.0, expected);
    assert_eq!(command.1.as_deref(), Some("reviewed"));
    assert_eq!(
        command.2,
        Some(vec![
            "src/session.rs".into(),
            "src/composer.rs".into(),
            "src/theme.rs".into()
        ])
    );
    assert_eq!(command.3.as_ref().map(Vec::len), Some(3));
}

#[test]
fn historical_turns_keep_their_recorded_review_but_not_an_unsafe_undo() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    rt.update(|s, _| {
        crate::live::live_mut(s).app.sessions[0]
            .conversation
            .entries
            .push(caelum_core::application::Entry::new(
                "next".into(),
                caelum_core::application::EntryKind::User,
                "Next turn.".into(),
                true,
            ));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-summary-review-0-reply").is_some());
    assert!(rt.find("turn-summary-undo-0-reply").is_none());
}

#[test]
fn undo_never_reverts_paths_outside_the_captured_turn() {
    use caelum_core::application::{Command, Task};

    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    rt.update(|s, _| {
        let checkout = crate::live::live_mut(s)
            .app
            .services
            .checkouts
            .entry("/projects/caelum".into())
            .or_default();
        let (_, diff) = checkout
            .checkpoint_diff
            .as_mut()
            .expect("seeded checkpoint diff");
        diff.paths.push("notes/unrelated.md".into());
        diff.diff.push_str(
            "\ndiff --git a/notes/unrelated.md b/notes/unrelated.md\n--- a/notes/unrelated.md\n+++ b/notes/unrelated.md\n@@ -1 +1 @@\n-draft\n+edited\n",
        );
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "turn-summary-undo-0-reply");
    assert!(
        element(&rt, "checkpoint-diff-body").visible[3] > 0.0,
        "review still shows the checkout diff"
    );
    click(&mut rt, "checkpoint-restore");
    click(&mut rt, "confirm-checkpoint-restore");
    let paths = crate::live::live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find_map(|(_, command)| match command {
            Command::Task(Task::RestoreCheckpoint { paths, .. }) => paths,
            _ => None,
        })
        .expect("turn-scoped restore command");
    assert_eq!(
        paths,
        vec![
            "src/session.rs".to_owned(),
            "src/composer.rs".to_owned(),
            "src/theme.rs".to_owned()
        ]
    );
}

#[test]
fn a_turn_with_a_recorded_copy_can_be_reviewed_but_not_undone() {
    use caelum_core::application::{Entry, EntryKind};

    let mut rt = design_runtime("turn-summary-compact", (1280.0, 900.0));
    assert!(rt.find("turn-summary-undo-0-reply").is_some());
    rt.update(|s, _| {
        let entries = &mut crate::live::live_mut(s).app.sessions[0]
            .conversation
            .entries;
        let mut copy = Entry::new("copy".into(), EntryKind::Tool, String::new(), true);
        copy.name = "fileChange".into();
        copy.metadata["changes"] = serde_json::json!([{
            "path": "copy.rs",
            "diff": "similarity index 100%\ncopy from original.rs\ncopy to copy.rs"
        }]);
        entries.insert(entries.len() - 1, copy);
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-summary-review-0-reply").is_some());
    assert!(rt.find("turn-summary-undo-0-reply").is_none());
}

#[test]
fn undo_is_absent_without_a_captured_checkpoint() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    rt.update(|s, _| {
        crate::live::live_mut(s).app.sessions[0].checkpoints.clear();
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-summary-review-0-reply").is_some());
    assert!(rt.find("turn-summary-undo-0-reply").is_none());
}

#[test]
fn captured_turn_id_links_the_checkpoint_without_guessing_from_the_prompt() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        let session = &mut l.app.sessions[0];
        session.conversation.entries.last_mut().unwrap().metadata["turnId"] = "turn-9".into();
        session.checkpoints[0].prompt_excerpt = "An older checkpoint label".into();
        session.checkpoints[0].turn_id = Some("turn-9".into());
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-summary-undo-0-reply").is_some());
}

#[test]
fn turn_scoped_review_cannot_widen_to_another_checkpoint() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    rt.update(|s, _| {
        let session = &mut crate::live::live_mut(s).app.sessions[0];
        let mut other = session.checkpoints[0].clone();
        other.id = "older-turn".into();
        other.prompt_excerpt = "An older turn".into();
        session.checkpoints.insert(0, other);
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "turn-summary-undo-0-reply");
    assert!(rt.find("checkpoint-item-turn-1").is_some());
    assert!(rt.find("checkpoint-item-older-turn").is_none());
}

#[test]
fn handoff_turns_keep_recorded_review_but_not_turn_scoped_undo() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    rt.update(|s, _| {
        crate::live::live_mut(s).app.sessions[0]
            .conversation
            .entries
            .last_mut()
            .unwrap()
            .id = "handoff-reply".into();
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-summary-review-0-handoff-reply").is_some());
    assert!(rt.find("turn-summary-undo-0-handoff-reply").is_none());
}

#[test]
fn failed_turn_undo_reports_the_refusal_without_leaving_the_review() {
    use caelum_core::application::{Command, Event, Task};

    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    click(&mut rt, "turn-summary-undo-0-reply");
    click(&mut rt, "checkpoint-restore");
    click(&mut rt, "confirm-checkpoint-restore");
    let request = crate::live::live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find_map(|(id, command)| {
            matches!(command, Command::Task(Task::RestoreCheckpoint { .. })).then_some(id)
        })
        .expect("turn restore request");
    rt.update(|s, _| {
        crate::live::live_mut(s).app.apply(Event::Completed(
            request,
            Err(
                "Undo stopped: src/session.rs changed outside this turn. No files were restored."
                    .into(),
            ),
        ));
    });
    advance(&mut rt, 0.2);
    assert_eq!(
        crate::live::live(&rt.state).panels.overlay(),
        Some(crate::panels::Screen::Checkpoints)
    );
    assert!(rt.elements().iter().any(|element| {
        element
            .text
            .as_deref()
            .is_some_and(|text| text.contains("changed outside this turn"))
    }));
}

#[test]
fn contradictory_provider_turn_id_never_claims_a_checkpoint_by_excerpt() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    rt.update(|s, _| {
        let session = &mut crate::live::live_mut(s).app.sessions[0];
        session.conversation.entries.last_mut().unwrap().metadata["turnId"] = "turn-9".into();
        session.checkpoints[0].turn_id = Some("turn-other".into());
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-summary-review-0-reply").is_some());
    assert!(rt.find("turn-summary-undo-0-reply").is_none());
}

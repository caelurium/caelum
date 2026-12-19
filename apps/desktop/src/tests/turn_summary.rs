use super::*;

#[test]
fn inspecting_a_recorded_file_borrows_the_dock_and_returns_to_the_trigger() {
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
    advance(&mut rt, 0.4);
    let inspector = element(&rt, "inspector-pane").rect;
    let diff = element(&rt, "recorded-diff");
    assert!(diff.focused);
    assert!(diff.rect[0] >= inspector[0] && diff.visible[3] > 400.);
    assert!(rt.find("live-draft-0").is_some());
    assert!(rt.find("recorded-files").is_none());
    assert!(rt.find("turn-summary-review-0-reply").is_none());
    assert!(rt.find("recorded-next").is_none());
    assert_eq!(
        crate::live::live(&rt.state).panels.screen,
        crate::panels::Screen::Conversation
    );
    assert!(rt.find("changes-diff").is_none());

    click(&mut rt, "recorded-expand");
    advance(&mut rt, 0.4);
    assert!(rt.find("recorded-file-2").is_some());
    assert!(rt.find("live-draft-0").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.5);
    assert!(rt.find("recorded-diff").is_none());
    assert!(rt.find("turn-summary-review-0-reply").is_some());
    assert!(element(&rt, "turn-summary-file-0-reply-0").focused);
    assert!(!rt.state.inspector.is_open());
}

#[test]
fn switching_recorded_files_replaces_the_preview_even_with_identical_line_numbers() {
    let mut rt = design_runtime("turn-summary", (1280., 900.));
    rt.update(|s, _| crate::live::live_mut(s).app.preferences.peaceful_mode = true);
    advance(&mut rt, 0.4);
    click(&mut rt, "turn-summary-toggle-0-reply");
    for (i, expected) in [
        (1, "MAX_HEIGHT"),
        (2, "bg_base"),
        (0, "restore_owned_draft"),
    ] {
        click(&mut rt, &format!("turn-summary-file-0-reply-{i}"));
        advance(&mut rt, 0.4);
        let labels: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting && e.path.contains("/recorded-diff/") && e.path.contains("/df0.n1/")
            })
            .filter_map(|e| e.text)
            .collect();
        assert!(
            labels.iter().any(|l| l.contains(expected)),
            "{i}: {labels:?}"
        );
    }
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
fn review_shows_every_recorded_file_and_preserves_the_closed_disclosure() {
    for size in [(1280., 900.), (800., 620.)] {
        let mut rt = design_runtime("turn-summary", size);
        click(&mut rt, "turn-summary-review-0-reply");
        advance(&mut rt, 0.4);
        for (i, path) in ["src/session.rs", "src/composer.rs", "src/theme.rs"]
            .iter()
            .enumerate()
        {
            assert_eq!(
                element(&rt, &format!("recorded-file-{i}")).label.as_deref(),
                Some(*path)
            );
        }
        assert!(!rt.state.sidebar_visible());
        assert!(rt.find("changes-diff").is_none());
        assert!(element(&rt, "recorded-diff").visible[2] > 500.);
        click(&mut rt, "recorded-file-2");
        assert!(element(&rt, "recorded-diff").focused);
        assert!(element(&rt, "recorded-file-2").item_selected);
        click(&mut rt, "workspace-back");
        advance(&mut rt, 0.5);
        assert!(element(&rt, "turn-summary-review-0-reply").focused);
        assert_eq!(
            element(&rt, "turn-summary-toggle-0-reply").expanded,
            Some(false)
        );
    }
}

#[test]
fn compact_recorded_patch_returns_to_its_draft_as_a_snapshot() {
    let mut rt = design_runtime("turn-summary", (800., 620.));
    let draft = crate::live::live(&rt.state).drafts[0].text.clone();
    click(&mut rt, "turn-summary-toggle-0-reply");
    reveal(&mut rt, "turn-summary-file-0-reply-1");
    click(&mut rt, "turn-summary-file-0-reply-1");
    advance(&mut rt, 0.4);
    assert!(rt.find("live-draft-0").is_none());
    click(&mut rt, "recorded-attach");
    advance(&mut rt, 0.5);
    let l = crate::live::live(&rt.state);
    assert_eq!(l.drafts[0].text, draft);
    let attachment = l.app.sessions[0].attachments.last().unwrap();
    assert_eq!(attachment.path, "src/composer.rs.patch");
    assert!(attachment.content.contains("MAX_HEIGHT"));
    assert!(!attachment.content.contains("restore_owned_draft"));
    assert!(element(&rt, "live-draft-0").focused);
}

#[test]
fn compact_recorded_navigation_keeps_the_origin_and_expands_the_current_file() {
    let mut rt = design_runtime("turn-summary", (800., 620.));
    let origin = "turn-summary-file-0-reply-1";
    click(&mut rt, "turn-summary-toggle-0-reply");
    click(&mut rt, origin);
    advance(&mut rt, 0.4);
    let width = element(&rt, "recorded-diff").rect[2];
    let previous = element(&rt, "recorded-prev").rect;
    click(&mut rt, "df0.n1/gutter");
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, "recorded-prev").rect, previous);
    click(&mut rt, "recorded-prev");
    advance(&mut rt, 0.4);
    assert!(!element(&rt, "recorded-prev").focusable);
    assert_eq!(
        element(&rt, "recorded-attach").label.as_deref(),
        Some("Add patch")
    );
    key(&mut rt, Key::Text("]".into()), Mods::default());
    advance(&mut rt, 0.4);
    click(&mut rt, "recorded-next");
    advance(&mut rt, 0.4);
    assert_eq!(element(&rt, "recorded-diff").rect[2], width);
    assert!(!element(&rt, "recorded-next").focusable);
    click(&mut rt, "df0.n1/gutter");
    click(&mut rt, "recorded-expand");
    advance(&mut rt, 0.4);
    assert!(element(&rt, "recorded-file-2").item_selected);
    assert_eq!(
        element(&rt, "recorded-attach-2").label.as_deref(),
        Some("Add selection")
    );
    click(&mut rt, "workspace-back");
    advance(&mut rt, 0.5);
    assert!(element(&rt, origin).focused);
    assert!(rt.find("recorded-diff").is_none());
}

#[test]
fn review_attaches_only_the_selected_recorded_lines() {
    let mut rt = design_runtime("turn-summary", (800., 620.));
    click(&mut rt, "turn-summary-review-0-reply");
    advance(&mut rt, 0.4);
    click(&mut rt, "df1.n1/gutter");
    assert_eq!(
        element(&rt, "recorded-attach-1").label.as_deref(),
        Some("Add selection")
    );
    click(&mut rt, "recorded-attach-1");
    advance(&mut rt, 0.4);
    let l = crate::live::live(&rt.state);
    let attachment = l.app.sessions[0].attachments.last().unwrap();
    assert_eq!(attachment.path, "src/composer.rs");
    assert_eq!(attachment.start_line, Some(1));
    assert!(attachment.content.contains("MAX_HEIGHT"));
    assert!(!attachment.content.contains("56.0"));
    assert!(element(&rt, "live-draft-0").focused);
}

#[test]
fn expanding_a_narrow_inspector_keeps_the_selected_hunk_and_attachment_owner() {
    let mut rt = design_runtime("turn-summary", (1280., 900.));
    rt.update(|s, _| s.detail_inspector.set_width(280.));
    click(&mut rt, "turn-summary-toggle-0-reply");
    click(&mut rt, "turn-summary-file-0-reply-1");
    advance(&mut rt, 0.5);
    let gutter = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting && e.path.contains("/recorded-diff/") && e.path.ends_with("/df0.o1/gutter")
        })
        .unwrap();
    click(&mut rt, &gutter.path);
    assert_eq!(
        element(&rt, "recorded-attach").label.as_deref(),
        Some("Add selection")
    );
    let pane = element(&rt, "inspector-pane").rect;
    for key in ["recorded-attach", "recorded-expand"] {
        let e = element(&rt, key);
        assert!(e.rect[0] >= pane[0] && e.rect[0] + e.rect[2] <= pane[0] + pane[2] + 1.);
        assert!(e.visible[2] >= e.rect[2] - 1.);
    }
    click(&mut rt, "recorded-expand");
    advance(&mut rt, 0.4);
    assert!(element(&rt, "recorded-file-1").item_selected);
    assert_eq!(
        element(&rt, "recorded-attach-1").label.as_deref(),
        Some("Add selection")
    );
    click(&mut rt, "recorded-attach-1");
    advance(&mut rt, 0.4);
    let l = crate::live::live(&rt.state);
    let attachment = l.app.sessions[0].attachments.last().unwrap();
    assert_eq!(attachment.path, "src/composer.rs");
    assert_eq!(attachment.content, "const HEIGHT: f32 = 56.0;");
}

#[test]
fn a_patch_in_the_other_split_attaches_to_its_own_draft() {
    let mut rt = design_runtime("turn-summary", (1440., 950.));
    rt.update(|s, _| crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical));
    advance(&mut rt, 0.4);
    assert_eq!(
        crate::split::composer_target(crate::live::live(&rt.state)),
        Some(1)
    );
    click(&mut rt, "turn-summary-review-0-reply");
    advance(&mut rt, 0.4);
    click(&mut rt, "recorded-attach-0");
    advance(&mut rt, 0.5);
    let l = crate::live::live(&rt.state);
    assert!(l.app.sessions[1].attachments.is_empty());
    assert_eq!(
        l.app.sessions[0].attachments[0].path,
        "src/session.rs.patch"
    );
    assert!(element(&rt, "live-draft-0").focused);
}

#[test]
fn review_keeps_directives_without_hunks_in_the_navigator_and_draft() {
    use caelum_core::application::{Entry, EntryKind};
    let mut rt = design_runtime("turn-summary-compact", (800., 620.));
    rt.update(|s, _| {
        let entries = &mut crate::live::live_mut(s).app.sessions[0]
            .conversation
            .entries;
        let mut delete = Entry::new("delete".into(), EntryKind::Tool, String::new(), true);
        delete.name = "apply_patch".into();
        delete.input = "*** Begin Patch\n*** Delete File: old.rs\n*** End Patch".into();
        entries.insert(entries.len() - 1, delete);
    });
    advance(&mut rt, 0.3);
    let review = element(&rt, "turn-summary-review-0-reply").rect;
    for file in ["turn-summary-file-0-reply-0", "turn-summary-file-0-reply-1"] {
        let [x, y, w, h] = element(&rt, file).rect;
        assert!(x + w <= review[0] && y < review[1] + review[3] && y + h > review[1]);
    }
    click(&mut rt, "turn-summary-review-0-reply");
    advance(&mut rt, 0.4);
    assert_eq!(
        element(&rt, "recorded-file-1").label.as_deref(),
        Some("old.rs.patch")
    );
    click(&mut rt, "recorded-attach-1");
    advance(&mut rt, 0.4);
    let l = crate::live::live(&rt.state);
    let attachment = l.app.sessions[0].attachments.last().unwrap();
    assert_eq!(attachment.path, "old.rs.patch");
    assert_eq!(attachment.content, "*** Delete File: old.rs\n");
}

#[test]
fn attaching_at_the_limit_returns_to_the_draft_with_the_error() {
    let mut rt = design_runtime("turn-summary", (1280., 900.));
    rt.update(|s, _| {
        let app = &mut crate::live::live_mut(s).app;
        for i in 0..16 {
            app.attach(
                0,
                caelum_core::application::Attachment::new(
                    format!("file-{i}"),
                    "snapshot".into(),
                    None,
                    false,
                ),
            );
        }
    });
    advance(&mut rt, 0.3);
    reveal(&mut rt, "turn-summary-review-0-reply");
    click(&mut rt, "turn-summary-review-0-reply");
    advance(&mut rt, 0.4);
    click(&mut rt, "recorded-attach-1");
    advance(&mut rt, 0.5);
    let session = &crate::live::live(&rt.state).app.sessions[0];
    assert_eq!(session.attachments.len(), 16);
    assert_eq!(session.attachment_errors[0].0, "src/composer.rs.patch");
    assert!(element(&rt, "attachment-error-0-0").visible[3] > 0.);
    assert!(element(&rt, "live-draft-0").focused);
}

#[test]
fn return_from_recorded_review_restores_an_older_turn_as_new_messages_arrive() {
    use caelum_core::application::{Entry, EntryKind};
    let mut rt = design_runtime("turn-summary", (1440., 950.));
    let note = |i| {
        Entry::new(
            format!("note-{i}"),
            EntryKind::User,
            format!("Prompt {i}"),
            true,
        )
    };
    rt.update(|s, _| {
        let sessions = &mut crate::live::live_mut(s).app.sessions;
        sessions[1].conversation.entries = (0..100).map(note).collect();
        let entries = &mut sessions[0].conversation.entries;
        entries.splice(0..0, (0..40).map(note));
        entries.extend((40..80).map(note));
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.4);
    rt.update(|_, tx| {
        tx.scroll_center_in_instant("live-transcript-0", "live-entry-0-reply");
        tx.scroll_center_in_instant("split-transcript-1", "split-entry-1-note-58");
    });
    advance(&mut rt, 0.4);
    let key = "turn-summary-review-0-reply";
    let before = element(&rt, key).rect[1];
    let split_before = element(&rt, "split-entry-1-note-58").rect[1];
    click(&mut rt, key);
    advance(&mut rt, 0.4);
    assert!(rt.find("live-transcript-0").is_none());
    assert!(rt.find("split-transcript-1").is_none());
    rt.update(|s, _| {
        let sessions = &mut crate::live::live_mut(s).app.sessions;
        sessions[0].conversation.entries.extend((80..90).map(note));
        sessions[1]
            .conversation
            .entries
            .splice(0..0, (100..104).map(note));
    });
    click(&mut rt, "workspace-back");
    advance(&mut rt, 0.5);
    let trigger = element(&rt, key);
    assert!(trigger.focused);
    let split_after = element(&rt, "split-entry-1-note-58").rect[1];
    assert!(
        (split_after - split_before).abs() < 2.,
        "{split_before} -> {split_after}"
    );
    assert!(
        (trigger.rect[1] - before).abs() < 2.,
        "{before} -> {:?}",
        trigger.rect
    );
}

#[test]
fn undo_opens_the_captured_checkpoint_review_and_only_restores_turn_files() {
    use caelum_core::application::{Command, Task};

    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    let undo = "turn-summary-undo-0-reply";
    let review = "turn-summary-review-0-reply";
    advance(&mut rt, 0.6);
    assert!(element(&rt, undo).opacity < 0.01);
    let before = element(&rt, review);
    assert!(before.opacity > 0.99);
    let (x, y) = rt.find(review).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.4);
    assert!(element(&rt, undo).opacity > 0.99);
    assert_eq!(element(&rt, review).rect, before.rect);
    rt.pointer_move(0., 0.);
    rt.update(|_, tx| tx.focus(undo, true));
    advance(&mut rt, 0.4);
    assert!(element(&rt, undo).focused && element(&rt, undo).opacity > 0.99);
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

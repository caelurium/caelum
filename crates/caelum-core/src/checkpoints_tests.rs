use super::*;
use std::process::Command;

fn init_git_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "user.name", "Test"]);
    fs::write(dir.path().join("README.md"), "initial\n").unwrap();
    fs::write(dir.path().join(".gitignore"), "ignored.log\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "initial"]);
    dir
}

#[test]
fn captures_diffs_and_restores_modified_deleted_and_untracked_files_without_touching_index() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();

    // Stage an unrelated edit in the real index before capturing.
    fs::write(dir.path().join("staged.txt"), "staged-before\n").unwrap();
    assert!(Command::new("git")
        .current_dir(dir.path())
        .args(["add", "staged.txt"])
        .status()
        .unwrap()
        .success());
    // Also have a pre-existing untracked file and an ignored file.
    fs::write(dir.path().join("draft.txt"), "before-turn\n").unwrap();
    fs::write(dir.path().join("ignored.log"), "keep-me\n").unwrap();

    let cp = capture(root, "Refactor parser\nsecond line")
        .unwrap()
        .expect("checkpoint captured");
    assert_eq!(cp.prompt_excerpt, "Refactor parser");
    assert!(cp.ref_name.starts_with("refs/caelum/checkpoints/"));

    // Simulate agent turn edits: modify tracked, modify untracked, delete tracked, create new file.
    fs::write(dir.path().join("README.md"), "edited-by-agent\n").unwrap();
    fs::write(dir.path().join("draft.txt"), "edited-draft\n").unwrap();
    fs::write(dir.path().join("new_dir_file.txt"), "brand-new\n").unwrap();
    fs::write(dir.path().join("ignored.log"), "still-ignored\n").unwrap();

    let diff = diff_since(root, &cp.tree_oid).unwrap();
    assert_eq!(
        diff.paths,
        vec![
            "README.md".to_owned(),
            "draft.txt".to_owned(),
            "new_dir_file.txt".to_owned(),
        ]
    );
    assert!(diff.diff.contains("edited-by-agent"));
    assert!(!diff.truncated);
    let listed = paths_since(root, &cp.tree_oid).unwrap();
    assert_eq!(listed.paths, diff.paths);
    assert_eq!(listed.working_tree, diff.working_tree);
    assert!(!listed.working_tree.is_empty());
    assert!(listed.diff.is_empty());
    assert!(!listed.truncated);
    fs::write(dir.path().join("draft.txt"), "newer local edit\n").unwrap();
    assert!(restore_reviewed(root, &cp.tree_oid, Some(&diff.working_tree), None).is_err());
    assert!(dir.path().join("new_dir_file.txt").is_file());
    assert_eq!(
        fs::read_to_string(dir.path().join("draft.txt")).unwrap(),
        "newer local edit\n"
    );

    // Restore to the checkpoint.
    let updated = diff_since(root, &cp.tree_oid).unwrap();
    let restored = restore_reviewed(root, &cp.tree_oid, Some(&updated.working_tree), None).unwrap();
    assert_eq!(restored.len(), 3);
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "initial\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("draft.txt")).unwrap(),
        "before-turn\n"
    );
    assert!(!dir.path().join("new_dir_file.txt").exists());
    // Ignored file is untouched.
    assert_eq!(
        fs::read_to_string(dir.path().join("ignored.log")).unwrap(),
        "still-ignored\n"
    );
    // Real Git index still has staged.txt staged.
    let cached = Command::new("git")
        .current_dir(dir.path())
        .args(["diff", "--cached", "--name-only"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&cached.stdout).trim(), "staged.txt");
    // After restore, diff_since is empty.
    assert!(diff_since(root, &cp.tree_oid).unwrap().paths.is_empty());
    assert_eq!(
        paths_since(root, &cp.tree_oid).unwrap(),
        CheckpointDiff::default()
    );

    prune_ref(root, &cp.ref_name);
}

#[test]
fn path_scoped_restore_keeps_unrelated_working_tree_changes() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    let cp = capture(root, "Update the parser")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "agent edit\n").unwrap();
    fs::write(dir.path().join("other.txt"), "unrelated edit\n").unwrap();
    let diff = diff_since(root, &cp.tree_oid).unwrap();
    assert_eq!(
        diff.paths,
        vec!["README.md".to_owned(), "other.txt".to_owned()]
    );

    let restored = restore_reviewed(
        root,
        &cp.tree_oid,
        Some(&diff.working_tree),
        Some(&["README.md".to_owned()]),
    )
    .unwrap();
    assert_eq!(restored, vec!["README.md".to_owned()]);
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "initial\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("other.txt")).unwrap(),
        "unrelated edit\n"
    );
    prune_ref(root, &cp.ref_name);
}

#[test]
fn turn_checkpoint_matches_only_an_exact_unique_prompt_excerpt() {
    use crate::checkpoints::{for_turn, TurnCheckpoint};
    let checkpoint = |id: &str, prompt: &str| TurnCheckpoint {
        id: id.into(),
        tree_oid: "0123456789abcdef0123456789abcdef01234567".into(),
        ref_name: String::new(),
        prompt_excerpt: excerpt(prompt),
        created_at: 1,
        turn_id: None,
    };
    let checkpoints = vec![
        checkpoint("one", "Build the parser"),
        checkpoint("two", "Keep the draft"),
    ];
    assert_eq!(
        for_turn(&checkpoints, "Build the parser\nwith details", None).map(|cp| cp.id.as_str()),
        Some("one")
    );
    assert_eq!(for_turn(&checkpoints, "Unknown prompt", None), None);
    assert_eq!(for_turn(&checkpoints, "   \n", None), None);

    let repeated = vec![
        checkpoint("one", "Try again"),
        checkpoint("two", "Try again"),
    ];
    assert_eq!(for_turn(&repeated, "Try again", None), None);

    let mut identified = repeated.clone();
    identified[1].turn_id = Some("turn-2".into());
    assert_eq!(
        for_turn(&identified, "Try again", Some("turn-2")).map(|cp| cp.id.as_str()),
        Some("two")
    );
    // A unique checkpoint that names another turn cannot be claimed by excerpt.
    assert_eq!(for_turn(&identified, "Try again", Some("turn-9")), None);
    // Without an entry turn ID, only legacy snapshots may fall back to excerpts.
    assert_eq!(for_turn(&identified, "Try again", None), None);

    // The same authoritative ID on two snapshots is ambiguous, never first-wins.
    let mut duplicated = identified.clone();
    duplicated[0].turn_id = Some("turn-2".into());
    assert_eq!(for_turn(&duplicated, "Try again", Some("turn-2")), None);

    // A single explicit checkpoint with a different ID cannot be claimed by excerpt.
    let mut explicit = checkpoint("explicit", "Only prompt");
    explicit.turn_id = Some("turn-2".into());
    assert_eq!(for_turn(&[explicit], "Only prompt", Some("turn-9")), None);
    assert!(for_turn(
        &[checkpoint("explicit", "Only prompt")],
        "Only prompt",
        None
    )
    .is_some());

    // Legacy snapshots still resolve when no explicit label contradicts them.
    let legacy = vec![checkpoint("legacy", "Try again")];
    assert_eq!(
        for_turn(&legacy, "Try again", Some("turn-9")).map(|cp| cp.id.as_str()),
        Some("legacy")
    );
}

#[test]
fn non_git_directory_returns_none() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        capture(dir.path().to_str().unwrap(), "hello").unwrap(),
        None
    );
}

#[test]
fn workspace_records_and_snapshots_turn_checkpoints() {
    use crate::application::{Command, Event, Provider, Reply, Scope, Workspace};
    let mut app = Workspace::default();
    let idx = app.new_session(Scope {
        project: "/projects/demo".into(),
        provider: Provider::Codex,
    });
    app.sessions[idx].remote_id = Some("thread-1".into());
    assert!(app.send(idx, "Update parser".into()));
    let (req_id, _) = app
        .commands()
        .into_iter()
        .find(|(_, cmd)| matches!(cmd, Command::Send(..)))
        .expect("send command");
    let cp = TurnCheckpoint {
        id: "cp-1".into(),
        tree_oid: "0123456789abcdef0123456789abcdef01234567".into(),
        ref_name: "refs/caelum/checkpoints/cp-1".into(),
        prompt_excerpt: "Update parser".into(),
        created_at: 12345,
        turn_id: None,
    };
    app.apply(Event::Completed(req_id, Ok(Reply::Sent(Some(cp.clone())))));
    assert_eq!(
        app.sessions[idx].checkpoints.as_slice(),
        std::slice::from_ref(&cp)
    );
    let snap = app.snapshot();
    assert_eq!(snap.sessions[0].checkpoints.as_slice(), [cp]);
}

fn turn_patch(path: &str, old: &str, new: &str) -> TurnEdit {
    TurnEdit {
        path: path.into(),
        patch: format!(
            "--- a/{path}\n+++ b/{path}\n@@ -1,3 +1,3 @@\n line1\n-{old}\n+{new}\n line3\n"
        ),
    }
}

#[test]
fn turn_undo_distinguishes_changed_text_from_format_markers() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    let notes = dir.path().join("notes");
    let readme = dir.path().join("README.md");
    fs::write(&notes, "a\n-- old\n").unwrap();
    fs::write(&readme, "line1\ncopy from here\nline3\n").unwrap();
    let cp = capture(root, "Edit examples").unwrap().unwrap();
    fs::write(&notes, "A\n++ new\n").unwrap();
    fs::write(&readme, "line1\n*** Update File: x\nline3\n").unwrap();
    let edits = [
        TurnEdit {
            path: "notes".into(),
            patch:
                "--- a/notes\n+++ b/notes\n-a\n+A\n\n--- a/notes\n+++ b/notes\n--- old\n+++ new\n"
                    .into(),
        },
        turn_patch("README.md", "copy from here", "*** Update File: x"),
    ];
    restore_turn(root, &cp.tree_oid, None, &edits).unwrap();
    assert_eq!(fs::read_to_string(notes).unwrap(), "a\n-- old\n");
    assert_eq!(
        fs::read_to_string(readme).unwrap(),
        "line1\ncopy from here\nline3\n"
    );
    prune_ref(root, &cp.ref_name);
}

#[test]
fn merged_records_still_reject_unsupported_changes_after_a_hunk() {
    let patch = turn_patch("x", "old", "old mode example").patch;
    assert!(check_turn_patch_format(&patch).is_ok());
    for marker in [
        "old mode 100644",
        "copy from x",
        "GIT binary patch",
        "*** Move to: y",
    ] {
        assert!(
            check_turn_patch_format(&format!("{patch}diff --git a/x b/y\n{marker}\n")).is_err()
        );
    }
}

#[test]
fn turn_undo_restores_recorded_edits_without_touching_unrelated_files() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    fs::write(dir.path().join("README.md"), "line1\nold\nline3\n").unwrap();
    fs::write(dir.path().join("notes.txt"), "keep\n").unwrap();
    Command::new("git")
        .current_dir(dir.path())
        .args(["add", "."])
        .status()
        .unwrap();
    Command::new("git")
        .current_dir(dir.path())
        .args(["commit", "-m", "fixture"])
        .status()
        .unwrap();
    let cp = capture(root, "Change the middle line")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "line1\nnew\nline3\n").unwrap();
    fs::write(dir.path().join("notes.txt"), "unrelated later edit\n").unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let restored = restore_turn(
        root,
        &cp.tree_oid,
        Some(&reviewed.working_tree),
        &[turn_patch("README.md", "old", "new")],
    )
    .unwrap();
    assert_eq!(restored, vec!["README.md".to_owned()]);
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "line1\nold\nline3\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "unrelated later edit\n"
    );
    prune_ref(root, &cp.ref_name);
}

#[test]
fn turn_undo_refuses_same_file_later_edits_and_leaves_the_checkout_alone() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    fs::write(dir.path().join("README.md"), "line1\nold\nline3\n").unwrap();
    let cp = capture(root, "Change the middle line")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(
        dir.path().join("README.md"),
        "line1\nnew\nline3\nlater manual line\n",
    )
    .unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let error = restore_turn(
        root,
        &cp.tree_oid,
        Some(&reviewed.working_tree),
        &[turn_patch("README.md", "old", "new")],
    )
    .unwrap_err();
    assert!(
        error.contains("README.md changed outside this turn"),
        "{error}"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "line1\nnew\nline3\nlater manual line\n"
    );
    prune_ref(root, &cp.ref_name);
}

#[test]
fn turn_undo_refuses_a_checkout_that_changed_after_review() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    fs::write(dir.path().join("README.md"), "line1\nold\nline3\n").unwrap();
    let cp = capture(root, "Change the middle line")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "line1\nnew\nline3\n").unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    fs::write(dir.path().join("notes.txt"), "changed while reviewing\n").unwrap();
    let error = restore_turn(
        root,
        &cp.tree_oid,
        Some(&reviewed.working_tree),
        &[turn_patch("README.md", "old", "new")],
    )
    .unwrap_err();
    assert!(
        error.contains("changed after the diff was computed"),
        "{error}"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "line1\nnew\nline3\n"
    );
    prune_ref(root, &cp.ref_name);
}

#[test]
fn turn_undo_verifies_codex_begin_patch_records() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    fs::write(dir.path().join("README.md"), "line1\nold\nline3\n").unwrap();
    Command::new("git")
        .current_dir(dir.path())
        .args(["add", "README.md"])
        .status()
        .unwrap();
    Command::new("git")
        .current_dir(dir.path())
        .args(["commit", "-m", "fixture"])
        .status()
        .unwrap();
    let cp = capture(root, "Update the middle line")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "line1\nnew\nline3\n").unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let edit = TurnEdit {
        path: "README.md".into(),
        patch: "*** Begin Patch\n*** Update File: README.md\n@@\n line1\n-old\n+new\n line3\n*** End Patch".into(),
    };
    restore_turn(root, &cp.tree_oid, Some(&reviewed.working_tree), &[edit]).unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "line1\nold\nline3\n"
    );
    prune_ref(root, &cp.ref_name);
}

#[test]
fn turn_undo_refuses_binary_records() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    let cp = capture(root, "Binary")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(
        dir.path().join("README.md"),
        "changed
",
    )
    .unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let error = restore_turn(
        root,
        &cp.tree_oid,
        Some(&reviewed.working_tree),
        &[TurnEdit {
            path: "README.md".into(),
            patch: "GIT binary patch\nliteral 3\n".into(),
        }],
    )
    .unwrap_err();
    assert!(error.contains("binary or renamed"), "{error}");
    prune_ref(root, &cp.ref_name);
}

#[test]
fn turn_undo_handles_added_and_deleted_files() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    let cp = capture(root, "Add a file and remove the readme")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("added.txt"), "new\n").unwrap();
    fs::remove_file(dir.path().join("README.md")).unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let edits = [
        TurnEdit {
            path: "added.txt".into(),
            patch: "*** Begin Patch\n*** Add File: added.txt\n+new\n*** End Patch".into(),
        },
        TurnEdit {
            path: "README.md".into(),
            patch: "*** Begin Patch\n*** Delete File: README.md\n*** End Patch".into(),
        },
    ];
    restore_turn(root, &cp.tree_oid, Some(&reviewed.working_tree), &edits).unwrap();
    assert!(!dir.path().join("added.txt").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "initial\n"
    );
    prune_ref(root, &cp.ref_name);
}

#[test]
fn turn_undo_matches_non_ascii_lines_without_slicing_mid_character() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    fs::write(dir.path().join("README.md"), "π\nold café\n終\n").unwrap();
    let cp = capture(root, "Update the first line")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "π2\nold café\n終\n").unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let edit = TurnEdit {
        path: "README.md".into(),
        patch: "*** Begin Patch\n*** Update File: README.md\n@@\n-π\n+π2\n old café\n 終\n*** End Patch".into(),
    };
    restore_turn(root, &cp.tree_oid, Some(&reviewed.working_tree), &[edit]).unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "π\nold café\n終\n"
    );
    prune_ref(root, &cp.ref_name);
}

#[test]
fn turn_undo_handles_blank_line_records_and_refuses_ambiguous_ones() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    fs::write(dir.path().join("README.md"), "a\n\nb\n").unwrap();
    let cp = capture(root, "Fill the blank line")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "a\nfilled\nb\n").unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let edit = TurnEdit {
        path: "README.md".into(),
        patch: "*** Begin Patch\n*** Update File: README.md\n@@\n-\n+filled\n*** End Patch".into(),
    };
    restore_turn(
        root,
        &cp.tree_oid,
        Some(&reviewed.working_tree),
        std::slice::from_ref(&edit),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "a\n\nb\n"
    );

    fs::write(dir.path().join("README.md"), "a\n\n\nb\n").unwrap();
    let ambiguous = capture(root, "Ambiguous blank lines")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "a\nfilled\nb\n").unwrap();
    let reviewed = diff_since(root, &ambiguous.tree_oid).unwrap();
    let error = restore_turn(
        root,
        &ambiguous.tree_oid,
        Some(&reviewed.working_tree),
        std::slice::from_ref(&edit),
    )
    .unwrap_err();
    assert!(error.contains("ambiguously"), "{error}");
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "a\nfilled\nb\n"
    );
    prune_ref(root, &cp.ref_name);
    prune_ref(root, &ambiguous.ref_name);
}

#[cfg(unix)]
#[test]
fn turn_undo_refuses_later_executable_mode_changes() {
    use std::os::unix::fs::PermissionsExt;

    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    fs::write(dir.path().join("README.md"), "line1\nold\nline3\n").unwrap();
    let cp = capture(root, "Edit the readme")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "line1\nnew\nline3\n").unwrap();
    fs::set_permissions(
        dir.path().join("README.md"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let error = restore_turn(
        root,
        &cp.tree_oid,
        Some(&reviewed.working_tree),
        &[turn_patch("README.md", "old", "new")],
    )
    .unwrap_err();
    assert!(
        error.contains("permissions changed outside this turn"),
        "{error}"
    );
    assert_eq!(
        fs::metadata(dir.path().join("README.md"))
            .unwrap()
            .permissions()
            .mode()
            & 0o111,
        0o111
    );
    prune_ref(root, &cp.ref_name);
}

#[cfg(unix)]
#[test]
fn turn_undo_verifies_added_file_modes_and_refuses_later_chmods() {
    use std::os::unix::fs::PermissionsExt;

    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    let cp = capture(root, "Add a script")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("run.sh"), "#!/bin/sh\n").unwrap();
    fs::set_permissions(dir.path().join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let edit = TurnEdit {
        path: "run.sh".into(),
        patch: "*** Begin Patch\n*** Add File: run.sh\n+#!/bin/sh\n*** End Patch".into(),
    };
    let error =
        restore_turn(root, &cp.tree_oid, Some(&reviewed.working_tree), &[edit]).unwrap_err();
    assert!(
        error.contains("permissions changed outside this turn"),
        "{error}"
    );
    assert!(dir.path().join("run.sh").exists());
    prune_ref(root, &cp.ref_name);
}

#[test]
fn end_of_file_records_anchor_the_hunk_without_stripping_newlines() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    fs::write(dir.path().join("README.md"), "a\nold\n").unwrap();
    let cp = capture(root, "Replace the last line")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "a\nnew\n").unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let edit = TurnEdit {
        path: "README.md".into(),
        patch: "*** Begin Patch\n*** Update File: README.md\n@@\n a\n-old\n+new\n*** End of File\n*** End Patch".into(),
    };
    restore_turn(root, &cp.tree_oid, Some(&reviewed.working_tree), &[edit]).unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "a\nold\n"
    );

    fs::write(dir.path().join("README.md"), "a\nold\nb\n").unwrap();
    let middle = capture(root, "Replace a middle line")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "a\nnew\nb\n").unwrap();
    let reviewed = diff_since(root, &middle.tree_oid).unwrap();
    let error = restore_turn(
        root,
        &middle.tree_oid,
        Some(&reviewed.working_tree),
        &[TurnEdit {
            path: "README.md".into(),
            patch: "*** Begin Patch\n*** Update File: README.md\n@@\n a\n-old\n+new\n*** End of File\n*** End Patch".into(),
        }],
    )
    .unwrap_err();
    assert!(error.contains("ambiguously"), "{error}");
    assert_eq!(
        fs::read_to_string(dir.path().join("README.md")).unwrap(),
        "a\nnew\nb\n"
    );
    prune_ref(root, &cp.ref_name);
    prune_ref(root, &middle.ref_name);
}

#[test]
fn end_of_file_added_records_are_refused_as_ambiguous() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    let cp = capture(root, "Add a file")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("new.txt"), "content\n").unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let error = restore_turn(
        root,
        &cp.tree_oid,
        Some(&reviewed.working_tree),
        &[TurnEdit {
            path: "new.txt".into(),
            patch:
                "*** Begin Patch\n*** Add File: new.txt\n+content\n*** End of File\n*** End Patch"
                    .into(),
        }],
    )
    .unwrap_err();
    assert!(error.contains("ambiguous"), "{error}");
    assert!(dir.path().join("new.txt").exists());
    prune_ref(root, &cp.ref_name);
}

#[cfg(unix)]
#[test]
fn turn_undo_verifies_checkpoint_mode_and_rejects_symlink_targets() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    fs::write(dir.path().join("README.md"), "line1\nold\nline3\n").unwrap();
    fs::set_permissions(
        dir.path().join("README.md"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let cp = capture(root, "Edit an executable")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("README.md"), "line1\nnew\nline3\n").unwrap();
    fs::set_permissions(
        dir.path().join("README.md"),
        fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let error = restore_turn(
        root,
        &cp.tree_oid,
        Some(&reviewed.working_tree),
        &[turn_patch("README.md", "old", "new")],
    )
    .unwrap_err();
    assert!(
        error.contains("permissions changed outside this turn"),
        "{error}"
    );

    fs::remove_file(dir.path().join("README.md")).unwrap();
    fs::write(dir.path().join("target.txt"), "line1\nnew\nline3\n").unwrap();
    symlink(dir.path().join("target.txt"), dir.path().join("README.md")).unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let error = restore_turn(
        root,
        &cp.tree_oid,
        Some(&reviewed.working_tree),
        &[turn_patch("README.md", "old", "new")],
    )
    .unwrap_err();
    assert!(error.contains("symlink"), "{error}");
    prune_ref(root, &cp.ref_name);
}

#[cfg(unix)]
#[test]
fn turn_undo_accepts_an_executable_added_file_recorded_by_git_patch() {
    use std::os::unix::fs::PermissionsExt;

    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    let cp = capture(root, "Add an executable")
        .unwrap()
        .expect("checkpoint captured");
    fs::write(dir.path().join("run.sh"), "#!/bin/sh\necho hi\n").unwrap();
    fs::set_permissions(dir.path().join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    let reviewed = diff_since(root, &cp.tree_oid).unwrap();
    let edit = TurnEdit {
        path: "run.sh".into(),
        patch: "diff --git a/run.sh b/run.sh\nnew file mode 100755\n--- /dev/null\n+++ b/run.sh\n@@ -0,0 +1,2 @@\n+#!/bin/sh\n+echo hi\n".into(),
    };
    restore_turn(root, &cp.tree_oid, Some(&reviewed.working_tree), &[edit]).unwrap();
    assert!(!dir.path().join("run.sh").exists());
    prune_ref(root, &cp.ref_name);
}

#[test]
fn diff_since_bounds_oversized_patch_and_preserves_late_git_failures() {
    let dir = init_git_repo();
    let root = dir.path().to_str().unwrap();
    let cp = capture(root, "Oversized patch").unwrap().unwrap();
    let mut content = String::new();
    for i in 0..6_000 {
        content.push_str(&format!(
            "line {i:05} lorem ipsum dolor sit amet consectetur adipiscing elit\n"
        ));
    }
    fs::write(dir.path().join("big.txt"), content).unwrap();
    let current = write_working_tree(Path::new(root)).unwrap();
    let args = [
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--color=never",
        cp.tree_oid.as_str(),
        current.as_str(),
    ];
    let full = run_git(Path::new(root), &args, None).unwrap();
    assert!(full.status.success());
    assert!(full.stdout.len() > DIFF_LIMIT);
    let diff = diff_since(root, &cp.tree_oid).unwrap();
    assert!(diff.truncated);
    assert_eq!(
        diff.diff,
        String::from_utf8_lossy(&full.stdout[..DIFF_LIMIT]).into_owned()
    );
    assert_eq!(diff.working_tree, current);
    assert_eq!(diff.paths, vec!["big.txt".to_owned()]);

    let mut exit_args = args.to_vec();
    exit_args.insert(4, "--exit-code");
    let expected = run_git(Path::new(root), &exit_args, None).unwrap();
    let failing = run_git_capped(Path::new(root), &exit_args, 1024).unwrap();
    assert_eq!(failing.status, expected.status);
    assert!(!failing.status.success());
    assert_eq!(failing.stdout.len(), 1024);
    assert_eq!(failing.stdout.as_slice(), &expected.stdout[..1024]);
    assert_eq!(failing.stderr, expected.stderr);
    prune_ref(root, &cp.ref_name);
}

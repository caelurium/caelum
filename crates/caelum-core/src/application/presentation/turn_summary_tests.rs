use serde_json::json;

use super::*;
use crate::application::presentation::turn_start;
use crate::application::{Entry, EntryKind};

fn user(text: &str) -> Entry {
    Entry::new("user".into(), EntryKind::User, text.into(), true)
}

fn tool(id: &str, name: &str, input: serde_json::Value) -> Entry {
    let mut entry = Entry::new(id.into(), EntryKind::Tool, String::new(), true);
    entry.name = name.into();
    entry.input = input.to_string();
    entry
}

fn assistant(id: &str, text: &str) -> Entry {
    Entry::new(id.into(), EntryKind::Assistant, text.into(), true)
}

const MULTI: &str = "--- a/src/session.rs
+++ b/src/session.rs
@@ -1 +1 @@
-restore();
+restore_owned_draft();
--- a/src/composer.rs
+++ b/src/composer.rs
@@ -1,2 +1,2 @@
-const HEIGHT: f32 = 56.0;
+const MAX_HEIGHT: f32 = 180.0;
 same();
--- a/src/theme.rs
+++ b/src/theme.rs
@@ -1 +1 @@
-let surface = kit.c.layer_01;
+let surface = kit.c.bg_base;
";

#[test]
fn recorded_patch_headers_provide_paths_and_exact_counts() {
    let entries = vec![
        user("Keep the draft."),
        tool(
            "patch",
            "apply_patch",
            json!({"path": "src/session.rs", "patch": MULTI}),
        ),
        assistant("reply", "Updated all three files."),
    ];
    let summary = turn_summary(&entries, 2).expect("summary");
    let paths: Vec<_> = summary
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(paths, ["src/session.rs", "src/composer.rs", "src/theme.rs"]);
    assert_eq!(summary.files[0].counts(), Some((1, 1)));
    assert_eq!(summary.files[1].counts(), Some((1, 1)));
    assert_eq!(summary.files[2].counts(), Some((1, 1)));
    assert_eq!(summary.additions(), 3);
    assert_eq!(summary.deletions(), 3);
    assert!(summary.checks.is_empty());
}

#[test]
fn nested_tool_paths_are_summary_hints_but_not_confirmed_writes() {
    let edit = tool(
        "edit",
        "edit",
        json!({"arguments": [{"file_path": "z.rs"}, {"path": "a.rs"}, {"path": "z.rs"}]}),
    );
    assert!(written_paths(&edit).is_empty());
    let files = turn_files(&[edit]);
    assert_eq!(
        files,
        [
            TurnFile::path_only("a.rs".into()),
            TurnFile::path_only("z.rs".into())
        ]
    );
}

#[test]
fn fragment_and_native_edits_keep_header_like_content_on_the_recorded_path() {
    let files = turn_files(&[
        tool(
            "edit",
            "edit",
            json!({
                "filePath": "notes", "oldString": "-- old", "newString": "++ new\nmore"
            }),
        ),
        tool(
            "patch",
            "apply_patch",
            json!({
                "patch": "*** Begin Patch\n*** Update File: query\n@@\n--- old\n+++ new\n*** End Patch"
            }),
        ),
        tool(
            "multi",
            "multiedit",
            json!({
                "filePath": "nested", "edits": [{"oldString": "-- a", "newString": "++ b"}]
            }),
        ),
    ]);
    assert_eq!(files.len(), 3);
    assert_eq!(files[0].path, "notes");
    assert_eq!(files[0].counts(), Some((2, 1)));
    assert_eq!(
        files[0].patch,
        "--- a/notes\n+++ b/notes\n--- old\n+++ new\n+more\n"
    );
    assert_eq!(files[1].path, "query");
    assert_eq!(files[1].counts(), Some((1, 1)));
    assert_eq!(files[2].path, "nested");
    assert_eq!(files[2].counts(), Some((1, 1)));
}

#[test]
fn unified_headers_resume_only_after_both_ranges_are_consumed() {
    let patch = "--- a/x\n+++ b/x\n@@ -1,3 +1,4 @@\n same\n\n--- old\n+++ new\n+extra\n--- a/y\n+++ b/y\n@@ -0,0 +1 @@\n+++ added\n";
    let files = turn_files(&[tool("patch", "apply_patch", json!({"patch": patch}))]);
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].path, "x");
    assert_eq!(files[0].counts(), Some((2, 1)));
    assert_eq!(files[1].path, "y");
    assert_eq!(files[1].counts(), Some((1, 0)));
}

#[test]
fn commands_and_prose_never_become_files_or_check_results() {
    let mut run = tool("run", "bash", json!({"command": "cargo test"}));
    run.output = "test result: ok. All checks passed.".into();
    let entries = vec![
        user("Verify the workspace."),
        run,
        assistant("reply", "All checks passed. 3 files changed +12 −4."),
    ];
    assert!(turn_summary(&entries, 2).is_none());
}

#[test]
fn only_the_last_visible_assistant_of_a_turn_gets_the_summary() {
    let mut entries = vec![
        user("Keep the draft."),
        tool(
            "patch",
            "apply_patch",
            json!({"path": "src/session.rs", "patch": MULTI}),
        ),
        assistant("first", "First response."),
        assistant("last", "Final response."),
    ];
    assert!(turn_summary(&entries, 2).is_none());
    assert_eq!(
        turn_summary(&entries, 3)
            .expect("last response")
            .files
            .len(),
        3
    );

    entries.push(user("Next turn."));
    assert_eq!(
        turn_summary(&entries, 3)
            .expect("previous turn")
            .files
            .len(),
        3
    );
    entries.push(assistant("next", "Next response."));
    assert!(turn_summary(&entries, 5).is_none());
    assert_eq!(
        turn_summary(&entries, 3)
            .expect("previous turn remains its own footer")
            .files
            .len(),
        3
    );
}

#[test]
fn running_turns_and_running_edits_do_not_claim_a_summary() {
    let running = Entry::new(
        "reply".into(),
        EntryKind::Assistant,
        "Still writing.".into(),
        false,
    );
    let entries = vec![
        user("Keep the draft."),
        tool(
            "patch",
            "apply_patch",
            json!({"path": "src/session.rs", "patch": MULTI}),
        ),
        running,
    ];
    assert!(turn_summary(&entries, 2).is_none());

    let mut editing = Entry::new("edit".into(), EntryKind::Tool, String::new(), false);
    editing.name = "apply_patch".into();
    editing.input = json!({"path": "src/session.rs", "patch": MULTI}).to_string();
    let entries = vec![
        user("Keep the draft."),
        editing,
        assistant("reply", "Done."),
    ];
    assert!(turn_summary(&entries, 2).is_none());
}

#[test]
fn only_completed_recognized_check_runs_and_statuses_count() {
    let mut reply = assistant("reply", "Ran the checks.");
    reply.metadata = json!({
        "checks": [
            {"__typename": "CheckRun", "name": "Workspace tests", "status": "COMPLETED", "conclusion": "SUCCESS"},
            {"__typename": "CheckRun", "name": "Clippy", "status": "COMPLETED", "conclusion": "FAILURE"},
            {"__typename": "CheckRun", "name": "Queued", "status": "IN_PROGRESS", "conclusion": null},
            {"__typename": "CheckRun", "name": "No conclusion", "status": "COMPLETED", "conclusion": null},
            {"name": "Completed only", "status": "completed"},
            {"__typename": "StatusContext", "context": "Docs", "state": "SUCCESS"},
            {"__typename": "StatusContext", "context": "Deploy", "state": "PENDING"}
        ]
    });
    let entries = vec![user("Run the checks."), reply];
    let summary = turn_summary(&entries, 1).expect("checks");
    let names: Vec<_> = summary
        .checks
        .iter()
        .map(|check| check.name.as_str())
        .collect();
    assert_eq!(names, ["Workspace tests", "Clippy", "Docs"]);
    assert_eq!(summary.passed(), 2);
    assert_eq!(summary.failed(), 1);
    assert_eq!(summary.neutral(), 0);
    assert!(summary.files.is_empty());
}

#[test]
fn mid_turn_follow_up_keeps_the_original_turn_boundary() {
    let mut first = assistant("first", "I will check it");
    first.metadata = json!({"outputStartedAt": 1_000, "outputEndedAt": 119_000});
    let mut answer = assistant("answer", "Checked");
    answer.metadata = json!({"outputStartedAt": 1_000, "outputEndedAt": 130_000});
    let mut steering = user("Also check lint");
    steering.started_at = Some(119_500);
    steering.id = "steering".into();
    let entries = vec![
        user("Build this"),
        first,
        tool(
            "patch",
            "apply_patch",
            json!({"path": "src/session.rs", "patch": MULTI}),
        ),
        steering,
        answer,
    ];
    assert_eq!(turn_start(&entries, 4), Some(0));
    let summary = turn_summary(&entries, 4).expect("summary");
    assert_eq!(summary.files.len(), 3);
}

#[test]
fn nested_change_metadata_is_deduplicated_and_keeps_unknown_counts() {
    let mut patch = tool(
        "patch",
        "fileChange",
        json!({"changes": [
            {"path": "src/session.rs", "diff": "@@ -1 +1 @@\n-restore();\n+restore_owned();\n"},
            {"path": "src/session.rs", "diff": "@@ -8 +8 @@\n-old();\n+new();\n"},
            {"path": "src/theme.rs", "diff": "@@ -1 +1 @@\n-light();\n+dark();\n"}
        ]}),
    );
    patch.metadata = json!({"changes": [
        {"path": "src/session.rs", "diff": "@@ -20 +20 @@\n-a();\n+b();\n"}
    ]});
    let entries = vec![user("Edit."), patch, assistant("reply", "Done.")];
    let summary = turn_summary(&entries, 2).expect("summary");
    assert_eq!(summary.files.len(), 2);
    assert_eq!(summary.files[0].path, "src/session.rs");
    assert_eq!(summary.files[0].counts(), Some((3, 3)));
    assert_eq!(summary.files[1].counts(), Some((1, 1)));
}

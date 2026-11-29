use serde_json::json;

use super::{Conversation, Provider, TaskRail, TaskStepStatus};

#[test]
fn normalizes_codex_plan_updates_and_tracks_elapsed_durations() {
    let mut conv = Conversation::default();
    conv.apply(
        Provider::Codex,
        "turn/plan/updated",
        &json!({
            "_created": 1_000,
            "plan": [
                { "step": "Inspect codebase", "status": "inProgress" },
                { "step": "Implement feature", "status": "pending" },
                { "step": "Run tests", "status": "pending" }
            ]
        }),
    );

    assert_eq!(conv.tasks.total_count(), 3);
    assert_eq!(conv.tasks.done_count(), 0);
    assert_eq!(
        conv.tasks.active_step().map(|s| s.title.as_str()),
        Some("Inspect codebase")
    );
    assert_eq!(conv.tasks.steps[0].started_at, Some(1_000));
    assert_eq!(conv.tasks.steps[0].elapsed_ms(4_500, true), Some(3_500));

    conv.apply(
        Provider::Codex,
        "turn/plan/updated",
        &json!({
            "_created": 6_000,
            "plan": [
                { "step": "Inspect codebase", "status": "completed" },
                { "step": "Implement feature", "status": "in_progress" },
                { "step": "Run tests", "status": "skipped" }
            ]
        }),
    );

    assert_eq!(conv.tasks.done_count(), 1);
    assert_eq!(conv.tasks.steps[0].status, TaskStepStatus::Done);
    assert_eq!(conv.tasks.steps[0].elapsed_ms(9_000, true), Some(5_000));
    assert_eq!(conv.tasks.steps[1].status, TaskStepStatus::InProgress);
    assert_eq!(conv.tasks.steps[1].started_at, Some(6_000));
    assert_eq!(conv.tasks.steps[2].status, TaskStepStatus::Skipped);
}

#[test]
fn normalizes_opencode_todos_and_tool_calls() {
    let mut conv = Conversation::default();
    conv.apply(
        Provider::OpenCode,
        "todo.updated",
        &json!({
            "_created": 2_000,
            "todos": [
                { "id": "t1", "content": "Audit handlers", "status": "completed" },
                { "id": "t2", "content": "Add unit tests", "status": "in_progress" },
                { "id": "t3", "content": "Update docs", "status": "cancelled" }
            ]
        }),
    );

    assert_eq!(conv.tasks.total_count(), 3);
    assert_eq!(conv.tasks.done_count(), 1);
    assert_eq!(conv.tasks.steps[0].status, TaskStepStatus::Done);
    assert_eq!(conv.tasks.steps[1].status, TaskStepStatus::InProgress);
    assert_eq!(conv.tasks.steps[2].status, TaskStepStatus::Skipped);
}

#[test]
fn normalizes_antigravity_live_plan_and_history_replay() {
    let mut conv = Conversation::default();
    conv.apply(
        Provider::Antigravity,
        "plan",
        &json!({
            "_created": 5_000,
            "entries": [
                { "content": "Read architecture", "status": "completed" },
                { "content": "Build task rail", "status": "in_progress" },
                { "content": "Verify previews", "status": "pending" }
            ]
        }),
    );

    assert_eq!(conv.tasks.total_count(), 3);
    assert_eq!(conv.tasks.done_count(), 1);
    assert_eq!(conv.tasks.steps[1].started_at, Some(5_000));

    let mut restored = Conversation::default();
    restored.history(
        Provider::Antigravity,
        &[json!({
            "id": "acp-plan",
            "type": "tool",
            "name": "Plan",
            "status": "completed",
            "input": "{\"description\":\"Execution plan\"}",
            "output": "[x] Read architecture\n[-] Build task rail\n[ ] Verify previews"
        })],
        false,
    );
    assert_eq!(restored.tasks.total_count(), 3);
    assert_eq!(restored.tasks.steps[0].status, TaskStepStatus::Done);
    assert_eq!(restored.tasks.steps[1].status, TaskStepStatus::InProgress);
    assert_eq!(restored.tasks.steps[2].status, TaskStepStatus::Pending);
    assert_eq!(
        restored.tasks.steps[1].elapsed_ms(1_700_000_000_000, true),
        None
    );
    restored.settle_at(1_700_000_001_000);
    assert_eq!(
        restored.tasks.steps[1].elapsed_ms(1_700_000_002_000, false),
        None
    );
}

#[test]
fn undated_refresh_preserves_live_step_timing() {
    let mut conv = Conversation::default();
    let todos = json!([{ "content": "Run tests", "status": "in_progress" }]);
    let history = [json!({
        "id": "message-1", "type": "assistant", "time": { "created": 0 },
        "content": [{ "id": "tool-1", "type": "tool", "name": "todowrite",
            "state": { "status": "completed", "input": { "todos": todos } } }]
    })];
    let at = 1_700_000_000_000_u64;
    conv.history(Provider::OpenCode, &history, false);
    assert_eq!(conv.tasks.active_step().unwrap().elapsed_ms(at, true), None);

    conv.apply(
        Provider::OpenCode,
        "todo.updated",
        &json!({ "_created": at, "todos": todos }),
    );
    conv.history(Provider::OpenCode, &history, false);
    assert_eq!(
        conv.tasks
            .active_step()
            .unwrap()
            .elapsed_ms(at + 2_000, true),
        Some(2_000)
    );
    conv.settle_at(at + 3_000);
    conv.history(Provider::OpenCode, &history, false);
    assert_eq!(
        conv.tasks
            .active_step()
            .unwrap()
            .elapsed_ms(at + 9_000, true),
        Some(3_000)
    );
}

#[test]
fn dismiss_hides_unchanged_plan_until_updated_and_sessions_stay_isolated() {
    let mut workspace = crate::application::Workspace::default();
    let scope = crate::application::Scope {
        project: "/tmp/demo".into(),
        provider: Provider::Codex,
    };
    let a = workspace.new_session(scope.clone());
    let b = workspace.new_session(scope);

    workspace.sessions[a].conversation.apply(
        Provider::Codex,
        "turn/plan/updated",
        &json!({
            "_created": 100,
            "plan": [{ "step": "Step A", "status": "completed" }]
        }),
    );

    assert!(workspace.sessions[a].conversation.tasks.is_visible());
    assert!(workspace.sessions[b].conversation.tasks.is_empty());

    workspace.sessions[a].conversation.tasks.dismiss(200);
    assert!(!workspace.sessions[a].conversation.tasks.is_visible());

    workspace.sessions[a].conversation.apply(
        Provider::Codex,
        "turn/plan/updated",
        &json!({
            "_created": 300,
            "plan": [{ "step": "Step A", "status": "completed" }]
        }),
    );
    assert!(!workspace.sessions[a].conversation.tasks.is_visible());

    workspace.sessions[a].conversation.apply(
        Provider::Codex,
        "turn/plan/updated",
        &json!({
            "_created": 400,
            "plan": [
                { "step": "Step A", "status": "completed" },
                { "step": "Step B", "status": "in_progress" }
            ]
        }),
    );
    assert!(workspace.sessions[a].conversation.tasks.is_visible());

    let skip = TaskRail::steering_skip_prompt(&workspace.sessions[a].conversation.tasks.steps[1]);
    let note = TaskRail::steering_note_prompt(
        &workspace.sessions[a].conversation.tasks.steps[1],
        "Use a smaller test fixture",
    );
    assert!(skip.contains("Step B"));
    assert!(note.contains("Step B") && note.contains("Use a smaller test fixture"));
}

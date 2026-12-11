//! Turn summary, message action and steering fixtures.
use super::scene;
use crate::Workspace;

pub(super) fn show(s: &mut Workspace, name: &str) -> bool {
    match name {
        "turn-summary" => turn_summary(s, "patch-multi", true),
        "turn-summary-compact" => turn_summary(s, "patch-short", false),
        "message-actions" => message_actions(s),
        "steering" => steering(s),
        _ => return false,
    }
    true
}

pub(super) fn timeline_exchange(n: u64) -> (&'static str, &'static str) {
    const TURNS: &[(&str, &str)] = &[
        (
            "Restore the review workspace",
            "The selected file stays in view.",
        ),
        (
            "Keep drafts independent",
            "Each checkout restores its own unsent text.",
        ),
        (
            "continue",
            "Closing Terminal leaves its shell running on this checkout.",
        ),
        (
            "Review the patch",
            "The patch keeps local and remote sessions separate.",
        ),
        ("Run the workspace checks", "The focus regression is fixed."),
        (
            "Polish keyboard focus",
            "Focus returns to the control that opened the pane.",
        ),
    ];
    if n == 42 {
        (
            "continue",
            "The tab strip now restores the selected thread.",
        )
    } else {
        TURNS[n as usize % TURNS.len()]
    }
}

pub(super) const MULTI_PATCH: &str = "--- a/src/session.rs\n+++ b/src/session.rs\n@@ -1 +1 @@\n-restore();\n+restore_owned_draft();\n--- a/src/composer.rs\n+++ b/src/composer.rs\n@@ -1 +1 @@\n-const HEIGHT: f32 = 56.0;\n+const MAX_HEIGHT: f32 = 180.0;\n--- a/src/theme.rs\n+++ b/src/theme.rs\n@@ -1 +1 @@\n-let surface = kit.c.layer_01;\n+let surface = kit.c.bg_base;\n";

pub(super) fn turn_summary(s: &mut Workspace, scene_name: &str, checks: bool) {
    scene(s, scene_name);
    finish_patch(
        crate::live::live_mut(s),
        scene_name == "patch-multi",
        checks,
        "The recorded patch stays scoped to this turn.",
    );
}

pub(super) fn finish_patch(l: &mut crate::live::Live, multi: bool, checks: bool, reply: &str) {
    use caelum_core::application::{Entry, EntryKind, Provider};
    use caelum_core::checkpoints::{CheckpointDiff, TurnCheckpoint, excerpt};
    use serde_json::json;
    let now = l.feed.displayed_at();
    l.app.sessions[0].scope.provider = Provider::OpenCode;
    l.app.sessions[0].remote_id = Some("ses_turn_summary".into());
    let c = &mut l.app.sessions[0].conversation;
    let mut response = Entry::new("reply".into(), EntryKind::Assistant, reply.into(), true);
    response.started_at = Some(now.saturating_sub(134_000));
    response.metadata = json!({
        "outputStartedAt": now.saturating_sub(134_000),
        "outputDurationMs": 14_000,
        "outputEndedAt": now.saturating_sub(120_000),
        "ended": now.saturating_sub(120_000)
    });
    if checks {
        response.metadata["checks"] = json!([
            {"__typename": "CheckRun", "name": "Workspace tests", "status": "COMPLETED", "conclusion": "SUCCESS"},
            {"__typename": "CheckRun", "name": "Formatting", "status": "COMPLETED", "conclusion": "SUCCESS"}
        ]);
    }
    c.entries.push(response);
    let paths = if multi {
        vec!["src/session.rs", "src/composer.rs", "src/theme.rs"]
    } else {
        vec!["src/session.rs"]
    };
    let checkpoint = TurnCheckpoint {
        id: "turn-1".into(),
        tree_oid: "1111111111111111111111111111111111111111".into(),
        ref_name: String::new(),
        prompt_excerpt: excerpt("Keep the draft and reading position when switching sessions."),
        created_at: now.saturating_sub(150_000),
        turn_id: None,
    };
    l.app.sessions[0].checkpoints = vec![checkpoint.clone()];
    let checkout = l
        .app
        .services
        .checkouts
        .entry("/projects/caelum".into())
        .or_default();
    checkout.checkpoint_diff = Some((
        checkpoint.tree_oid,
        CheckpointDiff {
            working_tree: "reviewed".into(),
            paths: paths.into_iter().map(str::to_owned).collect(),
            diff: "diff --git a/src/session.rs b/src/session.rs\n--- a/src/session.rs\n+++ b/src/session.rs\n@@ -1,1 +1,1 @@\n-restore();\n+restore_owned_draft();\n".into(),
            truncated: false,
        },
    ));
}

pub(super) fn message_actions(s: &mut Workspace) {
    use caelum_core::application::presentation::now;
    use caelum_core::application::{Entry, EntryKind, Provider};
    use serde_json::json;
    scene(s, "messages");
    let now = now();
    let l = s.live.as_mut().unwrap();
    let session = &mut l.app.sessions[0];
    session.scope.provider = Provider::OpenCode;
    session.remote_id = Some("ses_messages".into());
    let mut prompt = Entry::new(
        "opencode-followup".into(),
        EntryKind::User,
        "Keep the thread toolbar quiet.".into(),
        true,
    );
    prompt.started_at = Some(now.saturating_sub(130_000));
    let mut answer = Entry::new(
        "opencode-action".into(),
        EntryKind::Assistant,
        "Copy, fork and bookmark sit under the reply, with the recorded time.".into(),
        true,
    );
    answer.started_at = Some(now.saturating_sub(129_000));
    answer.metadata = json!({
        "outputStartedAt": now.saturating_sub(130_000),
        "outputEndedAt": now.saturating_sub(120_000),
        "ended": now.saturating_sub(120_000)
    });
    session.conversation.entries.push(prompt);
    session.conversation.entries.push(answer);
}

pub(super) fn steering(s: &mut Workspace) {
    use caelum_core::application::presentation::now;
    use caelum_core::application::{Entry, EntryKind, Provider};
    use caelum_core::checkpoints::{TurnCheckpoint, excerpt};
    use serde_json::json;
    scene(s, "messages");
    let now = now();
    let l = s.live.as_mut().unwrap();
    let session = &mut l.app.sessions[0];
    session.scope.provider = Provider::OpenCode;
    session.remote_id = Some("ses_steering".into());
    let mut first = Entry::new(
        "opencode-first".into(),
        EntryKind::Assistant,
        "I started the workspace checks.".into(),
        true,
    );
    first.started_at = Some(now.saturating_sub(140_000));
    first.metadata = json!({
        "outputStartedAt": now.saturating_sub(140_000),
        "outputEndedAt": now.saturating_sub(80_000),
        "ended": now.saturating_sub(80_000)
    });
    let mut follow_up = Entry::new(
        "opencode-steer".into(),
        EntryKind::User,
        "Also check lint while you are there.".into(),
        true,
    );
    follow_up.started_at = Some(now.saturating_sub(79_000));
    let mut answer = Entry::new(
        "opencode-answer".into(),
        EntryKind::Assistant,
        "Checks and lint both pass.".into(),
        true,
    );
    answer.started_at = Some(now.saturating_sub(78_000));
    answer.metadata = json!({
        "outputStartedAt": now.saturating_sub(140_000),
        "outputEndedAt": now.saturating_sub(60_000),
        "ended": now.saturating_sub(60_000)
    });
    session.conversation.entries = vec![
        Entry::new(
            "opencode-build".into(),
            EntryKind::User,
            "Build this and run the checks.".into(),
            true,
        ),
        first,
        follow_up,
        answer,
    ];
    session.checkpoints = vec![TurnCheckpoint {
        id: "turn-1".into(),
        tree_oid: "2222222222222222222222222222222222222222".into(),
        ref_name: String::new(),
        prompt_excerpt: excerpt("Build this and run the checks."),
        created_at: now.saturating_sub(160_000),
        turn_id: None,
    }];
    l.sync_editors();
}

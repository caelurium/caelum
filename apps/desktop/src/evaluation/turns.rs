//! Turn summary, message action and steering fixtures.
use super::scene;
use crate::Workspace;

pub(super) fn external_session(s: &mut Workspace) {
    use caelum_core::application::{Command, Event, Provider, Reply, Summary};
    scene(s, "tool-running");
    let l = crate::live::live_mut(s);
    let session = &mut l.app.sessions[0];
    session.scope.provider = Provider::OpenCode;
    session.remote_id = Some("ses_external".into());
    let key = session.key().unwrap();
    l.app.attach_external(key.clone()).unwrap();
    let request = l
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| matches!(command, Command::Attach(_)))
        .unwrap()
        .0;
    l.app.apply(Event::Completed(
        request,
        Ok(Reply::Attached {
            summary: Summary {
                key,
                title: "Review tool output".into(),
                options: Default::default(),
                parent_id: None,
                working: true,
                updated_at: None,
            },
            history: Box::new(caelum_protocol::SessionHistoryPage {
                data: vec![],
                next_cursor: None,
                is_working: Some(true),
                model: None,
                effort: None,
                agent: None,
            }),
            interactive: true,
        }),
    ));
}

pub(super) fn timed_turn(s: &mut Workspace) {
    use caelum_core::application::{Entry, EntryKind};
    use serde_json::json;
    scene(s, "composer-options");
    let l = crate::live::live_mut(s);
    let start = l.feed.displayed_at().saturating_sub(134_000);
    let c = &mut l.app.sessions[0].conversation;
    c.entries.clear();
    c.entries.push(Entry::new(
        "prompt".into(),
        EntryKind::User,
        "Run the workspace checks".into(),
        true,
    ));
    let mut tool = Entry::new("tool".into(), EntryKind::Tool, String::new(), true);
    tool.name = "cargo".into();
    tool.input = "cargo test".into();
    tool.started_at = Some(start + 1_000);
    tool.metadata = json!({"ended":start + 11_000});
    c.entries.push(tool);
    let mut response = Entry::new(
        "reply".into(),
        EntryKind::Assistant,
        "All checks passed.".into(),
        true,
    );
    response.started_at = Some(start + 11_000);
    response.metadata =
        json!({"outputStartedAt":start,"outputDurationMs":14_000,"ended":start + 14_000});
    c.entries.push(response);
}

pub(super) fn composer_split(s: &mut Workspace) {
    scene(s, "composer-multiline");
    let session = &mut crate::live::live_mut(s).app.sessions[1];
    session.remote_id = Some("split-review".into());
    session.title = "Review keyboard navigation".into();
    session.conversation.history(session.scope.provider, &[serde_json::json!({
        "status": "completed", "items": [
            {"id":"prompt", "type":"userMessage", "content":[{"text":"Check the split pane shortcuts."}]},
            {"id":"answer", "type":"agentMessage", "text":"Both panes keep their drafts when you switch focus."}
        ]
    })], false);
    crate::split::open_session(s, 1, crate::split::SplitOrientation::Horizontal);
}

pub(super) fn split_many(s: &mut Workspace) {
    scene(s, "session-feed");
    for index in [3, 4, 0] {
        crate::split::open_session(s, index, crate::split::SplitOrientation::Horizontal);
    }
    composer_split(s);
}

pub(super) fn show(s: &mut Workspace, name: &str) -> bool {
    match name {
        "math" | "vercel-math" => {
            if name == "vercel-math" {
                scene(s, "vercel");
            }
            math(s);
        }
        "external-session" => external_session(s),
        "overlapping-edits" | "overlapping-edits-many" => {
            overlapping_edits(s, name.ends_with("-many"))
        }
        "turn-summary" => turn_summary(s, "patch-multi", true),
        "turn-summary-compact" => turn_summary(s, "patch-short", false),
        "message-actions" => message_actions(s),
        "steering" => steering(s),
        _ => return false,
    }
    true
}

fn math(s: &mut Workspace) {
    use caelum_core::application::{Entry, EntryKind};

    let prompt = r"How does Euler’s formula describe a rotation by $\pi$ radians?";
    let reply = r"For $z=a+bi$, rotation keeps the radius \(\sqrt{a^2+b^2}\) fixed. Multiplying by a point on the unit circle changes only the angle:

$$
e^{i\theta} = \cos\theta + i\sin\theta
$$

At $\theta=\pi$, Euler’s identity $e^{i\pi}+1=0$ gives a multiplier of $-1$. In matrix form:

```math
R(\pi) = \begin{pmatrix}-1 & 0 \\ 0 & -1\end{pmatrix}
```";
    scene(s, "empty");
    let session = &mut crate::live::live_mut(s).app.sessions[0];
    session.title = "Rotations in the complex plane".into();
    session.conversation.entries = vec![
        Entry::new("prompt".into(), EntryKind::User, prompt.into(), true),
        Entry::new("reply".into(), EntryKind::Assistant, reply.into(), true),
    ];
}

pub(super) fn overlapping_edits(s: &mut Workspace, many: bool) {
    use caelum_core::application::Provider;
    use serde_json::json;
    scene(s, "messages");
    let l = crate::live::live_mut(s);
    let start = l.feed.displayed_at().saturating_sub(12_000);
    l.app.sessions[1].title = "Adjust editor spacing".into();
    for (i, session) in l
        .app
        .sessions
        .iter_mut()
        .take(if many { 3 } else { 2 })
        .enumerate()
    {
        session.remote_id = Some(format!("editing-{i}"));
        let c = &mut session.conversation;
        c.begin_turn(None, start);
        c.set_working(true);
        for (n, path) in ["src/workspace.css", "src/editor.rs", "src/session.rs"]
            .iter()
            .enumerate()
        {
            if (!many && n > 0) || (i == 1 && n == 2) || (i == 2 && n != 2) {
                continue;
            }
            c.apply(
                Provider::Codex,
                "item/completed",
                &json!({
                    "item":{"id":format!("change-{n}"),"type":"fileChange",
                        "changes":[{"path":path,"diff":"@@ -1 +1 @@\n-old\n+new"}]}
                }),
            );
        }
    }
}

pub(super) fn timeline_clock() -> u64 {
    chrono::Local::now()
        .date_naive()
        .and_hms_opt(14, 52, 0)
        .unwrap()
        .and_local_timezone(chrono::Local)
        .unwrap()
        .timestamp_millis() as u64
}

/// A partial history page with an orphan reply, mixed timestamps and ongoing work.
pub(super) fn timeline_page(l: &mut crate::live::Live) {
    use caelum_core::application::{Command, Event, Reply, Summary};
    use serde_json::json;

    let end = timeline_clock();
    let turns = [
        (
            "",
            "The workspace now has separate layouts for a single conversation, a busy project and review.",
        ),
        (
            "Show which project each conversation belongs to, even when the sidebar is narrow.",
            "I grouped threads under their projects and kept the project name on pinned threads.",
        ),
        (
            "Check keyboard navigation.",
            "Focus jumped to the first thread after filtering the list.",
        ),
        (
            "Keep the title in place when I hover over a conversation to see its actions.",
            "Updated the sidebar in [PR #42](https://github.com/caelurium/caelum/pull/42). The actions now replace the timestamp.",
        ),
        (
            "Can you check that in both themes?",
            "I’m checking the compact layout in light and dark mode.",
        ),
    ];
    let data = turns.iter().enumerate().map(|(i, (prompt, reply))| {
        let mut items = Vec::new();
        if !prompt.is_empty() {
            items.push(json!({"id":format!("prompt-{i}"), "type":"userMessage", "content":[{"text":prompt}]}));
        }
        items.push(json!({"id":format!("answer-{i}"), "type":"agentMessage", "text":reply}));
        json!({
            "id":format!("turn-{i}"), "items":items,
            "createdAt":(i < 3).then(|| end - (4 - i as u64) * 420_000),
            "status":if i == 4 { "inProgress" } else { "completed" }
        })
    }).collect();
    l.app.preferences.theme_family = "vercel".into();
    l.app.preferences.accent_color = "theme".into();
    let session = &mut l.app.sessions[0];
    session.remote_id = Some("timeline-page".into());
    session.conversation = Default::default();
    session.invalidate_history();
    let title = session.title.clone();
    l.app.refresh(0);
    let (request, key) = l
        .app
        .commands()
        .into_iter()
        .find_map(|(request, command)| match command {
            Command::Resume(key) if key.id == "timeline-page" => Some((request, key)),
            _ => None,
        })
        .unwrap();
    l.app.apply(Event::Completed(
        request,
        Ok(Reply::Resumed(
            Summary {
                key,
                title,
                options: Default::default(),
                updated_at: None,
                working: true,
                parent_id: None,
            },
            Box::new(caelum_protocol::SessionHistoryPage {
                data,
                next_cursor: Some("earlier".into()),
                is_working: Some(true),
                model: None,
                effort: None,
                agent: None,
            }),
        )),
    ));
    let entries = &mut l.app.sessions[0].conversation.entries;
    entries
        .iter_mut()
        .find(|e| e.id == "codex-answer-2")
        .unwrap()
        .error = "Focus check failed".into();
    l.app.toggle_bookmark(0, "codex-prompt-1".into());
    l.app.toggle_bookmark(0, "codex-answer-3".into());
    l.current_prompt = Some("codex-prompt-3".into());
    crate::commands::browse_turns(l, 0, None);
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
    match n {
        38 => (
            "Where is the current file saved?",
            "The review panel stores the path with the conversation.",
        ),
        39 => (
            "Keep the file open when I switch branches.",
            "The review returns to the same file if it exists on the new branch.",
        ),
        40 => (
            "Test switching projects.",
            "Each project now has an independent draft and reading position.",
        ),
        41 => (
            "Restore the last open conversation on launch.",
            "The active thread is saved alongside the window layout.",
        ),
        42 => (
            "continue",
            "The tab strip now restores the selected thread.",
        ),
        43 => (
            "What if two files share a name?",
            "Both entries show their parent directories.",
        ),
        44 => (
            "Make it easier to find a previous prompt or reply in a long conversation.",
            "Search now highlights matching text and opens the exact message.",
        ),
        45 => (
            "Can I bookmark a response?",
            "Use the bookmark next to Copy below a reply.",
        ),
        46 => (
            "Keep bookmarks when the window closes.",
            "Bookmarks are saved with the conversation.",
        ),
        47 => (
            "Check the compact layout.",
            "All three controls fit at 800 pixels.",
        ),
        _ => TURNS[n as usize % TURNS.len()],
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
        "agent": "build",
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
    l.app.sessions[0].checkpoints = vec![checkpoint.clone()].into();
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
    use caelum_core::application::{Entry, EntryKind, Provider};
    use serde_json::json;
    scene(s, "messages");
    let l = s.live.as_mut().unwrap();
    let now = l.feed.displayed_at();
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
        "agent": "build",
        "outputDurationMs": 10_000,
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
    }]
    .into();
    l.sync_editors();
}

//! Native preview registrations, shared by the app and interaction harness.
use super::{models, scene, turns};
use crate::{Workspace, panels, remote, subagents};
use caelum_core::application::TranscriptDensity;

type Scene = (&'static str, fn(&mut Workspace));

pub(crate) const SCENES: &[Scene] = &[
    ("workspace-recovery", crate::live::recovery::scene),
    ("native-connected", |s| remote::scene(s, "native-connected")),
    ("native-auth", |s| remote::scene(s, "native-auth")),
    ("native-offline", |s| remote::scene(s, "native-offline")),
    ("remote-creating", |s| remote::scene(s, "remote-creating")),
    ("remote-working", |s| remote::scene(s, "remote-working")),
    ("remote-trace", |s| remote::scene(s, "remote-trace")),
    ("remote-work", |s| remote::scene(s, "remote-work")),
    ("remote-setup-failed", |s| {
        remote::scene(s, "remote-setup-failed")
    }),
    ("remote-stopped", |s| remote::scene(s, "remote-stopped")),
    ("remote-create", |s| remote::scene(s, "remote-create")),
    ("remote-handoff", |s| remote::scene(s, "remote-handoff")),
    ("remote-machine", |s| remote::scene(s, "remote-machine")),
    ("remote-runner", |s| remote::scene(s, "remote-runner")),
    ("remote-login", |s| remote::scene(s, "remote-login")),
    ("remote-login-error", |s| {
        remote::scene(s, "remote-login-error")
    }),
    ("remote-model-draft", |s| {
        remote::scene(s, "remote-model-draft")
    }),
    ("remote-changes", |s| remote::scene(s, "remote-changes")),
    ("remote-picker", |s| remote::scene(s, "remote-picker")),
    ("remote-settings", |s| remote::scene(s, "remote-settings")),
    ("vercel-remote-settings", |s| {
        scene(s, "vercel");
        remote::scene(s, "remote-settings");
    }),
    ("ssh-machines", |s| remote::scene(s, "ssh-machines")),
    ("ssh-project", |s| remote::scene(s, "ssh-project")),
    ("ssh-worktree", |s| remote::scene(s, "ssh-worktree")),
    ("ssh-branches", |s| remote::scene(s, "ssh-branches")),
    ("ssh-folders", |s| remote::scene(s, "ssh-folders")),
    ("ssh-archive", |s| remote::scene(s, "ssh-archive")),
    ("ssh-delete", |s| remote::scene(s, "ssh-delete")),
    ("ssh-opencode-v1", |s| remote::scene(s, "ssh-opencode-v1")),
    ("ssh-checkout-picker", |s| {
        remote::scene(s, "ssh-checkout-picker")
    }),
    ("ssh-machine-form", |s| remote::scene(s, "ssh-machine-form")),
    ("ssh-machine-detail", |s| {
        remote::scene(s, "ssh-machine-detail")
    }),
    ("ssh-machine-forget", |s| {
        remote::scene(s, "ssh-machine-forget")
    }),
    ("subagent-running", |s| subagents::scene(s, "running")),
    ("subagents-mixed", |s| subagents::scene(s, "mixed")),
    ("subagent-peek", |s| {
        subagents::scene(s, "running");
        let l = s.live.as_mut().unwrap();
        let child = l.app.peek_subagent(0, "opencode-tool-explore").unwrap();
        l.app.sessions[child].conversation.entries.push(caelum_core::application::Entry::new(
            "child-reply".into(), caelum_core::application::EntryKind::Assistant,
            "I found where the retry timer is armed. I’m checking what happens after a manual disconnect.".into(), true));
        l.sync_editors();
    }),
    ("subagent-completed", |s| subagents::scene(s, "completed")),
    ("subagent-failed", |s| subagents::scene(s, "error")),
    ("update-downloading", |s| {
        crate::updates::scene(s, "downloading")
    }),
    ("update-verifying", |s| {
        crate::updates::scene(s, "verifying")
    }),
    ("update-preparing", |s| {
        crate::updates::scene(s, "preparing")
    }),
    ("update-cancelling", |s| {
        crate::updates::scene(s, "cancelling")
    }),
    ("update-failed", |s| crate::updates::scene(s, "failed")),
    ("update-success", |s| crate::updates::scene(s, "updated")),
    ("home", |s| {
        crate::home::scene(s, "home");
    }),
    ("home-empty", |s| {
        crate::home::scene(s, "home-empty");
    }),
    ("home-draft", |s| {
        crate::home::scene(s, "home-draft");
    }),
    ("home-projects", |s| {
        crate::home::scene(s, "home-projects");
    }),
    ("composer-options", |s| scene(s, "composer-options")),
    ("composer-empty", |s| scene(s, "composer-empty")),
    ("composer-voice", crate::composer::voice::scene),
    ("composer-paste", pasted_context),
    ("composer-multiline", |s| scene(s, "composer-multiline")),
    ("composer-queued", |s| scene(s, "composer-queued")),
    ("composer-inbox", |s| scene(s, "composer-inbox")),
    ("checkpoints", checkpoints),
    ("handoff", |s| scene(s, "handoff")),
    ("composer-queue-error", |s| scene(s, "composer-queue-error")),
    ("composer-queue-waiting", |s| {
        scene(s, "composer-queue-waiting")
    }),
    ("composer-attachments", |s| scene(s, "composer-attachments")),
    ("composer-long", |s| scene(s, "composer-long")),
    ("composer-attachment-status", |s| {
        scene(s, "composer-attachment-status")
    }),
    ("composer-attachment-preview", |s| {
        scene(s, "composer-attachment-preview")
    }),
    ("composer-image-preview", |s| {
        scene(s, "composer-image-preview")
    }),
    ("files-tabs", |s| scene(s, "files-tabs")),
    ("files-tree", |s| scene(s, "files-tree")),
    ("files-image", |s| scene(s, "files-image")),
    ("files-binary", |s| scene(s, "files-binary")),
    ("files-browse", |s| scene(s, "files-browse")),
    ("files-search", |s| scene(s, "files-search")),
    ("terminal", crate::panels::terminal_scene),
    ("tools-collapsed", |s| scene(s, "tools-collapsed")),
    ("tool-running", |s| scene(s, "tool-running")),
    ("turn-timing", turns::timed_turn),
    ("overlapping-edits", |s| turns::overlapping_edits(s, false)),
    ("overlapping-edits-many", |s| {
        turns::overlapping_edits(s, true)
    }),
    ("turn-summary", |s| {
        turns::turn_summary(s, "patch-multi", true)
    }),
    ("turn-summary-compact", |s| {
        turns::turn_summary(s, "patch-short", false)
    }),
    ("message-actions", |s| turns::message_actions(s)),
    ("steering", |s| turns::steering(s)),
    ("work-fold", |s| super::work::fold(s, "work-fold")),
    ("work-fold-expanded", |s| {
        super::work::fold(s, "work-fold-expanded")
    }),
    ("work-fold-live", |s| super::work::fold(s, "work-fold-live")),
    ("work-fold-failed", |s| {
        super::work::fold(s, "work-fold-failed")
    }),
    ("work-fold-exit", |s| super::work::fold(s, "work-fold-exit")),
    ("tool-failure", |s| scene(s, "tool-failure")),
    ("tool-output-long", |s| scene(s, "tool-output-long")),
    ("vercel-tool-output-long", |s| {
        scene(s, "vercel-tool-output-long")
    }),
    ("tool-search", |s| scene(s, "tool-search")),
    ("vercel-tools", |s| scene(s, "vercel-tools")),
    ("compaction", |s| scene(s, "compaction")),
    ("compaction-running", |s| scene(s, "compaction-running")),
    ("compaction-empty", |s| scene(s, "compaction-empty")),
    ("compaction-error", |s| scene(s, "compaction-error")),
    ("compaction-interrupted", |s| {
        scene(s, "compaction-interrupted")
    }),
    ("vercel-compaction", |s| scene(s, "vercel-compaction")),
    ("patch-short", |s| scene(s, "patch-short")),
    ("patch-long", |s| scene(s, "patch-long")),
    ("patch-multi", |s| scene(s, "patch-multi")),
    ("vercel-patch-short", |s| scene(s, "vercel-patch-short")),
    ("vercel-patch-long", |s| scene(s, "vercel-patch-long")),
    ("vercel-patch-multi", |s| scene(s, "vercel-patch-multi")),
    ("merge-ready", |s| scene(s, "merge-ready")),
    ("merge-blocked", |s| scene(s, "merge-blocked")),
    ("merge-pending", |s| scene(s, "merge-pending")),
    ("merge-conflicts", |s| scene(s, "merge-conflicts")),
    ("merge-behind", |s| scene(s, "merge-behind")),
    ("merge-draft", |s| scene(s, "merge-draft")),
    ("merge-merged", |s| scene(s, "merge-merged")),
    ("merge-closed", |s| scene(s, "merge-closed")),
    ("merge-auto-enabled", |s| scene(s, "merge-auto-enabled")),
    ("merge-auto-error", |s| scene(s, "merge-auto-error")),
    ("worktree-create", |s| scene(s, "worktree-create")),
    ("shell-output", |s| scene(s, "shell-output")),
    ("shells-with-files", |s| {
        scene(s, "shells");
        scene(s, "files-tree");
    }),
    ("checkout-output", |s| {
        crate::runner::open(s);
        let l = crate::live::live_mut(s);
        let project = l.runner.project().unwrap().to_owned();
        l.runner.command.replace_text("cargo test --workspace");
        let run_id = l
            .app
            .run_checkout_command(project.clone(), l.runner.command.text.clone())
            .unwrap();
        l.apply_events([caelum_core::application::Event::Runner(caelum_core::runner::RunnerEvent::Finished {
            project, run_id, code: Some(0), duration_ms: 3120,
            output: "test workspace::drafts ... ok\ntest workspace::queue ... ok\n\ntest result: ok. 2 passed; 0 failed".into(),
            truncated: false, cancelled: false
        })]);
    }),
    ("shell-completed", |s| completed_shell(s, false)),
    ("shell-output-completed", |s| completed_shell(s, true)),
    ("shell-output-expired", super::work::expired_shell),
    ("shells-many", |s| scene(s, "shells-many")),
    ("shells-collapsed", |s| scene(s, "shells-collapsed")),
    ("vercel", |s| scene(s, "vercel")),
    ("vercel-solo", super::feed::solo),
    ("vercel-workspace", |s| scene(s, "vercel-workspace")),
    ("vercel-settings", |s| scene(s, "vercel-settings")),
    ("sidebar-projects", |s| scene(s, "sidebar-projects")),
    ("session-feed", |s| scene(s, "session-feed")),
    ("external-session", turns::external_session),
    ("session-feed-details", |s| scene(s, "session-feed-details")),
    ("session-feed-child", |s| scene(s, "session-feed-child")),
    ("conversation-overview", |s| {
        scene(s, "conversation-overview")
    }),
    ("session-review-feedback", |s| {
        scene(s, "session-review-feedback")
    }),
    ("review-inbox", super::review::review_inbox),
    ("pr-inbox", |s| scene(s, "pr-inbox")),
    ("pr-inbox-blocked", |s| scene(s, "pr-inbox-blocked")),
    ("pr-worktree", |s| scene(s, "pr-worktree")),
    ("vercel-pr-inbox", |s| scene(s, "vercel-pr-inbox")),
    ("vercel-pr-inbox-blocked", |s| {
        scene(s, "vercel-pr-inbox-blocked")
    }),
    ("vercel-pr-worktree", |s| scene(s, "vercel-pr-worktree")),
    ("session-feed-colours", |s| scene(s, "session-feed-colours")),
    ("session-feed-chats", |s| scene(s, "session-feed-chats")),
    ("session-feed-current", |s| scene(s, "session-feed-current")),
    ("session-feed-empty", |s| scene(s, "session-feed-empty")),
    ("session-feed-many", |s| scene(s, "session-feed-many")),
    ("thread-tabs", |s| scene(s, "thread-tabs")),
    ("thread-groups", |s| scene(s, "thread-groups")),
    ("thread-subagents", |s| scene(s, "thread-subagents")),
    ("thread-catchup", super::feed::catchup),
    ("messages", |s| scene(s, "messages")),
    ("context-warning", |s| {
        scene(s, "thread-tabs");
        let session = &mut crate::live::live_mut(s).app.sessions[0];
        session.conversation.used_tokens = Some(150_000);
    }),
    ("session-cost", |s| {
        scene(s, "messages");
        let l = crate::live::live_mut(s);
        let session = &mut l.app.sessions[0];
        session.remote_id = Some("session-cost".into());
        session.conversation.used_tokens = Some(184_000);
        session.conversation.context_window = Some(200_000);
        l.preview_spend(
            0,
            caelum_core::telemetry::SessionSpend {
                turns: 12,
                priced: 10,
                estimated: 2,
                usd: Some(1.486),
            },
        );
    }),
    ("translucent", |s| {
        scene(s, "messages");
        let prefs = &mut crate::live::live_mut(s).app.preferences;
        for dark in [false, true] {
            prefs.set_theme_family_for(dark, "translucent");
        }
    }),
    ("archive", |s| scene(s, "archive")),
    ("overview", |s| scene(s, "overview")),
    ("overview-empty", |s| scene(s, "overview-empty")),
    ("overview-blocked", |s| scene(s, "overview-blocked")),
    ("overview-image", |s| scene(s, "overview-image")),
    ("overview-long", |s| scene(s, "overview-long")),
    ("overview-stale", |s| scene(s, "overview-stale")),
    ("overview-cached", |s| scene(s, "overview-cached")),
    ("worktrees", |s| scene(s, "worktrees")),
    ("worktree-manager", |s| scene(s, "worktree-manager")),
    ("worktree-discard", |s| scene(s, "vercel-worktree-discard")),
    ("vercel-worktrees", |s| scene(s, "vercel-worktrees")),
    ("vercel-worktrees-empty", |s| {
        scene(s, "vercel-worktrees-empty")
    }),
    ("sidebar-worktrees", |s| scene(s, "sidebar-worktrees")),
    ("sidebar-worktrees-many", |s| {
        scene(s, "sidebar-worktrees-many")
    }),
    ("sidebar-worktrees-projects", |s| {
        scene(s, "sidebar-worktrees-projects")
    }),
    ("sidebar-worktrees-vercel", |s| {
        scene(s, "sidebar-worktrees-vercel")
    }),
    ("project-destinations", |s| scene(s, "project-destinations")),
    ("worktrees-empty", |s| scene(s, "worktrees-empty")),
    ("worktrees-loading", |s| scene(s, "worktrees-loading")),
    ("worktrees-error", |s| scene(s, "worktrees-error")),
    ("automations", |s| scene(s, "automations")),
    ("vercel-automations", |s| {
        scene(s, "vercel");
        scene(s, "automations");
    }),
    ("automations-storage", |s| scene(s, "automations-storage")),
    ("automations-empty", |s| scene(s, "automations-empty")),
    ("automations-editor", |s| scene(s, "automations-editor")),
    ("automations-gate", |s| scene(s, "automations-gate")),
    ("automations-attention", |s| {
        scene(s, "automations-attention")
    }),
    ("automations-artifact", |s| scene(s, "automations-artifact")),
    ("provider-error", |s| scene(s, "provider-error")),
    ("provider-timeout", |s| provider_failure(s, false)),
    ("provider-rejection", |s| provider_failure(s, true)),
    ("models-empty", |s| scene(s, "models-empty")),
    ("usage-loading", |s| scene(s, "usage-loading")),
    ("files", |s| scene(s, "files")),
    ("mermaid", |s| {
        super::mermaid::scene(s, "mermaid");
    }),
    ("mermaid-architecture", |s| {
        super::mermaid::scene(s, "mermaid-architecture");
    }),
    ("diagram-inspector", |s| {
        super::mermaid::scene(s, "mermaid-architecture");
        let (_, fence) = include_str!("../../preview/fixtures/architecture.md")
            .split_once("```mermaid\n")
            .unwrap();
        let (source, _) = fence.split_once("\n```").unwrap();
        crate::diagrams::inspect(s, source.into());
    }),
    ("mermaid-sequence", |s| {
        super::mermaid::scene(s, "mermaid-sequence");
    }),
    ("mermaid-fallback", |s| {
        super::mermaid::scene(s, "mermaid-fallback");
    }),
    ("markdown-preview", |s| {
        super::mermaid::scene(s, "markdown-preview");
    }),
    ("files-loading", |s| scene(s, "files-loading")),
    ("changes-empty", |s| scene(s, "changes-empty")),
    ("changes-statuses", |s| scene(s, "changes-statuses")),
    ("changes-projects", |s| scene(s, "changes-projects")),
    ("approval", |s| scene(s, "approval")),
    ("approval-rules", |s| scene(s, "approval-rules")),
    ("approval-floating", |s| scene(s, "approval-floating")),
    ("prompt-templates", |s| scene(s, "prompt-templates")),
    ("questions", |s| scene(s, "questions")),
    ("image-preview", |s| scene(s, "image-preview")),
    ("review-error", |s| scene(s, "review-error")),
    ("review-threads", |s| scene(s, "review-threads")),
    ("providers", |s| scene(s, "providers")),
    ("provider-agents", |s| scene(s, "provider-agents")),
    ("notifications", |s| scene(s, "notifications")),
    ("storage", |s| scene(s, "storage")),
    ("about", |s| scene(s, "about")),
    ("about-checking", |s| scene(s, "about-checking")),
    ("about-current", |s| scene(s, "about-current")),
    ("about-update", |s| scene(s, "about-update")),
    ("about-release", |s| scene(s, "about-release")),
    ("about-ahead", |s| scene(s, "about-ahead")),
    ("about-error", |s| scene(s, "about-error")),
    ("vercel-about", |s| scene(s, "vercel-about")),
    ("vercel-about-update", |s| scene(s, "vercel-about-update")),
    ("models", |s| scene(s, "models")),
    ("vercel-models", models::vercel),
    ("models-settings", |s| models::scene(s, "models-settings")),
    ("composer-skills", |s| {
        scene(s, "composer-empty");
        let l = crate::live::live_mut(s);
        l.app.sessions[0].scope.provider = caelum_core::application::Provider::OpenCode;
        let scope = l.app.sessions[0].scope.clone();
        l.app.skills.insert(
            scope,
            Ok(vec![caelum_core::opencode::Skill {
                id: "review".into(),
                name: "Code Review".into(),
                description: "Review a change for correctness and regressions".into(),
            }]),
        );
        l.drafts[0].replace_text("Use $rev");
        l.drafts[0].set_caret("Use $rev".len());
        l.drafts[0].focused = true;
    }),
    ("composer-commands", |s| {
        use caelum_core::templates::{Catalog, Target, Template};
        scene(s, "composer-empty");
        let l = crate::live::live_mut(s);
        let scope = l.app.sessions[0].scope.clone();
        l.app.templates = Catalog::Ready {
            target: Target::Checkout(scope.project.clone()),
            items: vec![Template::parse(
                "review".into(),
                "---\ndescription: Review the current change\nargument_hint: <focus>\n---\nReview $ARGUMENTS".into(),
            )
            .unwrap()],
        };
        l.app.provider_commands.insert(
            scope,
            vec![caelum_protocol::OpenCodeCommandInfo {
                name: "house-style".into(),
                description: Some("Apply the project voice".into()),
            }],
        );
        l.drafts[0].replace_text("/");
        l.drafts[0].set_caret(1);
        l.drafts[0].focused = true;
    }),
    ("composer-long-command", |s| {
        scene(s, "composer-empty");
        let l = crate::live::live_mut(s);
        let scope = l.app.sessions[0].scope.clone();
        let name = "long-command-name-without-breaks-".repeat(4);
        l.app.provider_commands.insert(
            scope,
            vec![caelum_protocol::OpenCodeCommandInfo {
                name: name.clone(),
                description: Some("A long unbroken project command name".into()),
            }],
        );
        let draft = format!("/{name}");
        l.drafts[0].replace_text(&draft);
        l.drafts[0].set_caret(draft.len());
        l.drafts[0].focused = true;
    }),
    ("composer-split", turns::composer_split),
    ("composer-split-many", turns::split_many),
    ("launcher", |s| scene(s, "launcher")),
    ("session", |s| scene(s, "session")),
    ("fork", |s| {
        history(s, caelum_core::application::HistoryAction::Fork)
    }),
    ("edit-branch", |s| {
        history(s, caelum_core::application::HistoryAction::Edit)
    }),
    ("rewind-checkpoint", |s| {
        history(s, caelum_core::application::HistoryAction::Rewind)
    }),
    ("rename-session", |s| {
        let l = crate::live::live_mut(s);
        let index = l.app.selected.unwrap();
        l.app.sessions[index].remote_id = Some("preview-title".into());
        crate::commands::rename::heading(s, index, &mut rune::Tx::default());
    }),
    ("timeline", |s| scene(s, "timeline")),
    ("vercel-timeline", |s| scene(s, "vercel-timeline")),
    ("usage", |s| scene(s, "usage")),
    ("stats", |s| scene(s, "stats")),
    ("vercel-stats", |s| scene(s, "vercel-stats")),
    ("monitor-session", |s| {
        turns::timed_turn(s);
        let c = &mut crate::live::live_mut(s).app.sessions[0].conversation;
        c.used_tokens = Some(124_000);
        c.context_window = Some(200_000);
        c.token_usage = Some(caelum_core::application::TokenUsage {
            total: 124_000,
            input: Some(63_000),
            cached_input: Some(60_000),
            output: Some(1_000),
            ..Default::default()
        });
        let l = crate::live::live_mut(s);
        l.app.sessions[0].remote_id = Some("monitor-session".into());
        l.preview_spend(
            0,
            caelum_core::telemetry::SessionSpend {
                turns: 12,
                priced: 10,
                estimated: 2,
                usd: Some(1.486),
            },
        );
        crate::monitor::preview(s, caelum_core::application::MonitorKind::Session);
    }),
    ("monitor-workspace", |s| {
        scene(s, "conversation-overview");
        crate::monitor::preview(s, caelum_core::application::MonitorKind::Workspace);
    }),
    ("monitor-delivery", |s| {
        scene(s, "session-review-feedback");
        let l = crate::live::live_mut(s);
        let checkout = l
            .app
            .services
            .checkouts
            .get_mut("/projects/caelum")
            .unwrap();
        checkout.git.as_mut().unwrap().branch = Some("feat/session-navigation".into());
        crate::monitor::preview(s, caelum_core::application::MonitorKind::Delivery);
    }),
    ("performance", |s| {
        crate::monitor::preview(s, caelum_core::application::MonitorKind::Performance);
        s.performance.preview();
    }),
    ("stats-empty", |s| scene(s, "stats-empty")),
    ("stats-loading", |s| scene(s, "stats-loading")),
    ("stats-error", |s| scene(s, "stats-error")),
    ("timeline-empty", |s| scene(s, "timeline-empty")),
    ("working", |s| scene(s, "working")),
    ("scheduled-watch", super::work::scheduled_watch),
    ("thinking", |s| scene(s, "thinking")),
    ("retrying", |s| scene(s, "retrying")),
    ("stopping", |s| scene(s, "stopping")),
    ("commands", |s| scene(s, "commands")),
    ("shells", |s| scene(s, "shells")),
    ("empty", |s| scene(s, "empty")),
    ("error", |s| scene(s, "error")),
    ("discussion", |s| scene(s, "discussion")),
    ("review-loading", |s| scene(s, "review-loading")),
    ("tools", |s| scene(s, "tools")),
    ("review", |s| scene(s, "review")),
    ("checks", |s| scene(s, "checks")),
    ("mentions", |s| scene(s, "mentions")),
    ("images", |s| scene(s, "images")),
    ("crowded", |s| scene(s, "crowded")),
    ("inspector", |s| s.inspector.set_open(true)),
    ("compact", |s| {
        s.sidebar.set_open(false);
        s.inspector.set_open(true);
        s.inspector.set_width(300.0);
    }),
    ("settings", |s| super::scene(s, "settings")),
    ("density-compact", |s| {
        super::density_scene(s, TranscriptDensity::Compact)
    }),
    ("density-comfortable", |s| {
        super::density_scene(s, TranscriptDensity::Comfortable)
    }),
    ("density-relaxed", |s| {
        super::density_scene(s, TranscriptDensity::Relaxed)
    }),
];

fn history(state: &mut Workspace, action: caelum_core::application::HistoryAction) {
    use caelum_core::application::{Command, Event, Provider, Reply, Scope};
    use serde_json::json;
    let l = state.live.as_mut().unwrap();
    let path = l.app.projects.first().unwrap().path.clone();
    let index = l.app.new_session(Scope {
        project: path,
        provider: Provider::OpenCode,
    });
    l.app.sessions[index].remote_id = Some("ses_fork_preview".into());
    l.sync_editors();
    if !l.app.open_history_action(index, action, None) {
        return;
    }
    let id = l
        .app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c,Command::History(k,None) if k.id=="ses_fork_preview"))
        .unwrap()
        .0;
    l.app.apply(Event::Completed(
        id,
        Ok(Reply::History(caelum_protocol::SessionHistoryPage {
            data: [
                "Sketch the project sidebar",
                "Keep worktrees grouped with their project",
                "Show how to recover a moved conversation",
            ]
            .iter()
            .enumerate()
            .map(|(i, text)| json!({"id":format!("msg_preview_{i}"),"type":"user","text":text}))
            .collect(),
            next_cursor: Some("older".into()),
            is_working: Some(false),
            model: None,
            effort: None,
            agent: None,
        })),
    ));
    crate::commands::browse_turns(l, index, Some(action));
    if action == caelum_core::application::HistoryAction::Rewind {
        let boundary = l.app.fork_picker().unwrap().points[1].boundary.clone();
        l.app.fork_at(&boundary);
        l.panels.set_overlay(Some(panels::Screen::Fork));
        let id = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::CheckpointFiles(..)))
            .unwrap()
            .0;
        l.app.apply(Event::Completed(
            id,
            Ok(Reply::CheckpointFiles(vec![
                "src/sidebar.rs".into(),
                "src/worktrees.rs".into(),
            ])),
        ));
    }
}

pub(super) fn checkpoints(s: &mut Workspace) {
    use caelum_core::{
        application::{Command, Event, Reply, Task, TaskReply},
        checkpoints::{CheckpointDiff, TurnCheckpoint},
    };
    let l = s.live.as_mut().unwrap();
    let session = &mut l.app.sessions[0];
    session.checkpoints = ["Review the layout", "Keep keyboard focus in the editor"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| TurnCheckpoint {
            id: format!("snapshot-{i}"),
            tree_oid: format!("{i:040x}"),
            ref_name: String::new(),
            created_at: caelum_core::application::presentation::now()
                .saturating_sub((2 - i as u64) * 60_000),
            prompt_excerpt: label.into(),
            turn_id: None,
        })
        .collect::<Vec<_>>()
        .into();
    crate::commands::open_checkpoints(s);
    let l = s.live.as_mut().unwrap();
    let request = l
        .app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Task(Task::CheckpointDiff { .. })))
        .unwrap()
        .0;
    l.apply(Event::Completed(request, Ok(Reply::Task(TaskReply::CheckpointDiff(CheckpointDiff {
        working_tree: "reviewed".into(), paths: vec!["src/editor.rs".into()],
        diff: "diff --git a/src/editor.rs b/src/editor.rs\n--- a/src/editor.rs\n+++ b/src/editor.rs\n@@ -17,1 +17,1 @@\n-    focus_window();\n+    focus_editor();".into(), truncated: false,
    })))));
}

fn pasted_context(state: &mut Workspace) {
    use caelum_core::application::{Attachment, AttachmentKind, Event, Reply, TaskReply};
    scene(state, "composer-empty");
    let live = state.live.as_mut().unwrap();
    let prompt = "Can you trace the failure back to this change?";
    live.drafts[0].replace_text(prompt);
    live.app.sessions[0].sync_draft_text(prompt);
    for (id, source, label, detail) in [
        (
            "issue",
            "https://github.com/example/ui/issues/42",
            "Issue · example/ui#42 · Focus loss",
            "Focus is lost after selecting a file.",
        ),
        (
            "pr",
            "https://github.com/example/ui/pull/47",
            "PR · example/ui#47 · Keep focus",
            "Keep the active editor focused.",
        ),
        (
            "run",
            "https://github.com/example/ui/actions/runs/86",
            "Actions · example/ui run #86 · CI",
            "Step 3: Test editor focus (failure)",
        ),
        (
            "trace",
            "thread 'main' panicked at src/focus.rs:28:9:\n  at src/main.rs:12",
            "Stack trace · src/focus.rs:28",
            "28 | editor.focus()",
        ),
    ] {
        let at = live.drafts[0].text.len();
        let request = live.app.paste_text(0, at..at, source).unwrap();
        live.drafts[0].set_caret(at);
        live.drafts[0].paste(source);
        let mut chip = Attachment::new(label.into(), detail.into(), None, false);
        chip.kind = AttachmentKind::Paste;
        chip.id = id.into();
        live.apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::Hydrated(chip))),
        ));
    }
}

fn completed_shell(state: &mut Workspace, output: bool) {
    use caelum_core::application::Event;
    use serde_json::json;

    scene(state, if output { "shell-output" } else { "shells" });
    let l = state.live.as_mut().unwrap();
    l.apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
        project_path: l.app.sessions[0].scope.project.clone(),
        event_type: "session.synthetic".into(),
        id: Some("evt_shell_finished".into()), created: Some(2000), location: None,
        data: json!({
            "sessionID": "ses_fixture", "description": "cargo test --workspace",
            "metadata": {"source": "shell", "shellID": "shell_fixture", "state": "completed", "exit": 0},
            "text": "<shell id=\"shell_fixture\" state=\"completed\" command=\"cargo test --workspace\">\nCompiling workspace…\nFinished test profile\ntest application::queue_recovery ... ok\ntest application::draft_café ... ok\n\ntest result: ok. 162 passed; 0 failed\n</shell>"
        }),
    }));
    if !output {
        l.expanded
            .insert((0, "opencode-shell-shell_fixture".into()));
    }
}

fn provider_failure(s: &mut Workspace, rejected: bool) {
    use caelum_core::application::Provider;
    use serde_json::json;

    let l = s.live.as_mut().unwrap();
    let session = &mut l.app.sessions[0];
    session.scope.provider = Provider::OpenCode;
    session.conversation = Default::default();
    session.conversation.history(
        Provider::OpenCode,
        &[json!({"id":"prompt", "type":"user", "text":"Review the workspace changes."})],
        false,
    );
    let error = if rejected {
        json!({"type":"provider.invalid-request", "message":"Unsupported feature",
            "response":{"body":json!({"error":{"code":"subscription_sharing_unsupported_capability"}}).to_string()}})
    } else {
        json!({"type":"provider.transport", "status":200, "message":"Timed out waiting for response data"})
    };
    session.conversation.apply(
        Provider::OpenCode,
        "session.execution.failed",
        &json!({"error":error}),
    );
    session.draft = "Keep the next prompt editable.".into();
    l.sync_editors();
}

pub(super) fn activity(l: &mut crate::live::Live, name: &str) {
    use caelum_core::application::Provider;
    use serde_json::json;

    l.app.sessions[0].remote_id = Some("fixture".into());
    l.app.sessions[0].conversation.set_working(true);
    match name {
        "thinking" => l.app.sessions[0].conversation.apply(Provider::Codex, "item/reasoning/summaryTextDelta", &json!({"itemId":"thinking","delta":"Checking the original interactions before changing the layout."})),
        "retrying" => l.app.sessions[0].conversation.set_retrying(true),
        "stopping" => l.app.cancel(0),
        _ => {}
    }
}

pub(super) fn apply_timeline(l: &mut crate::live::Live, name: &str) {
    use caelum_core::application::Provider;
    use serde_json::json;

    if name == "vercel-timeline" {
        super::turns::timeline_page(l);
    } else if name == "timeline" {
        let session = &mut l.app.sessions[0];
        session.conversation = Default::default();
        let end = super::turns::timeline_clock();
        let turns: Vec<_> = (0..48)
            .map(|n| {
                let (prompt, reply) = super::turns::timeline_exchange(n);
                let mut items = vec![json!({
                    "id": format!("prompt-{n}"),
                    "type": "userMessage",
                    "content": [{"text": prompt}]
                })];
                if n % 2 == 0 {
                    items.push(json!({
                        "id": format!("tool-{n}-a"),
                        "type": "commandExecution",
                        "command": "cargo test -p caelum-desktop",
                        "status": "completed"
                    }));
                }
                if n % 3 == 0 {
                    items.push(json!({
                        "id": format!("tool-{n}-b"),
                        "type": "fileChange",
                        "changes": [{"path": "apps/desktop/src/commands/timeline.rs"}],
                        "status": "completed"
                    }));
                }
                items.push(json!({
                    "id": format!("answer-{n}"),
                    "type": "agentMessage",
                    "text": reply
                }));
                json!({
                    "id": format!("turn-{n}"),
                    "createdAt": end - (47 - n) * 660_000 - if n < 41 { 72_000_000 } else { 0 },
                    "status": "completed",
                    "items": items
                })
            })
            .collect();
        session.conversation.history(Provider::Codex, &turns, false);
        l.current_prompt = Some("codex-prompt-42".into());
        crate::commands::browse_turns(l, 0, None);
    } else if name == "timeline-empty" {
        l.app.sessions[0].conversation = Default::default();
        crate::commands::browse_turns(l, 0, None);
    }
}

use crate::live::Live;
use caelum_core::{
    application::{Command, Event, Provider, QueuedPrompt, Reply, Session},
    templates::{Catalog, Target, Template},
};
use caelum_protocol::{ApprovalPrompt, ApprovalRule, QuestionPrompt};
use serde_json::json;

pub(super) fn composer_queue(session: &mut Session, name: &str) {
    if name == "composer-inbox" {
        session.remote_id = Some("ses_fixture".into());
        session.conversation.set_working(true);
        let items = [
            "Keep the sidebar open when I switch projects.",
            "Check the keyboard shortcuts in Overview.",
            "Make sure the draft survives switching between two worktrees on different machines.",
            "Try a long file name in the inspector.",
            "Show me the changes in light mode.",
            "Update the screenshots in the desktop guide.",
            "Summarize the changes for the pull request.",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, text)| json!({"id":format!("inbox-{i}"),"type":"user","payload":{"text":text}}))
        .collect::<Vec<_>>();
        session.inbox.snapshot(session.inbox.revision, &items);
    } else if matches!(
        name,
        "composer-queued" | "composer-queue-error" | "composer-queue-waiting"
    ) {
        session.remote_id = Some("ses_fixture".into());
        session.conversation.set_working(name == "composer-queued");
        session.queue = [
            "Review keyboard focus and session switching.",
            "Check attachments and multiline drafts.",
        ]
        .map(|text| QueuedPrompt {
            skills: Vec::new(),
            provider_command: false,
            text: text.into(),
            options: session.options.clone(),
        })
        .into();
        if name == "composer-queue-error" {
            session.pause_queue();
            session.error = Some("The provider is unavailable. Resume when it reconnects.".into());
        } else if name == "composer-queue-waiting" {
            use caelum_core::application::{AutoResumeReason, QueueState, WaitingResume};
            let reset = caelum_core::application::presentation::now() + 14 * 60_000;
            session.queue_state = QueueState::Waiting(WaitingResume {
                attempt: 1,
                reason: AutoResumeReason::RateLimited {
                    reset_at_ms: Some(reset),
                },
                resume_at_ms: reset,
                retries: 0,
                detail: "The current model has reached its usage limit.".into(),
            });
        }
    }
}

pub(super) fn scene(l: &mut Live, project: &str, name: &str) -> bool {
    if matches!(name, "commands" | "prompt-templates") {
        l.sync_editors();
        let query = if name == "commands" { "/" } else { "/expl" };
        l.drafts[0].replace_text(query);
        l.drafts[0].set_caret(query.len());
        l.drafts[0].focused = true;
        let body = "---\ndescription: Explain a change for a reader\nargument_hint: <change> <audience>\n---\nExplain $1 to $2.";
        l.app.templates = Catalog::Ready {
            target: Target::Checkout(project.into()),
            items: vec![Template::parse("explain".into(), body.into()).unwrap()],
        };
        return true;
    }
    if !matches!(
        name,
        "questions" | "approval" | "approval-rules" | "approval-floating" | "approval-antigravity"
    ) {
        return false;
    }
    if name == "approval-antigravity" {
        l.app.select(0);
        l.app.sessions[0].conversation = Default::default();
        l.app.sessions[1].title = "Verify the build".into();
        for (index, request, summary, description) in [
            (
                0,
                "issues",
                "MCP Tool issues_list",
                "{\n  \"ServerName\": \"tracker\",\n  \"ToolName\": \"issues_list\",\n  \"Arguments\": {}\n}",
            ),
            (
                1,
                "checks",
                "Run the workspace checks?",
                "Command: cargo test --workspace",
            ),
        ] {
            let session = &mut l.app.sessions[index];
            session.scope.provider = Provider::Antigravity;
            session.remote_id = Some(format!("agy-{index}"));
            l.app.approvals.push(ApprovalPrompt {
                provider: session.scope.provider.as_str().into(),
                project_path: session.scope.project.clone(),
                session_id: session.remote_id.clone(),
                request_id: request.into(),
                summary: summary.into(),
                description: description.into(),
                attempt: format!("attempt-{request}"),
                repeatable: None,
                supports_allow_always: true,
            });
        }
        return true;
    }
    if name == "approval-floating" {
        l.app.select(0);
        l.app.sessions[0].remote_id = Some("thread-active".into());
        l.app.sessions[1].scope.project = "/projects/rune".into();
        l.app.sessions[1].scope.provider = Provider::OpenCode;
        l.app.sessions[1].title = "Restore keyboard focus".into();
        l.app.sessions[1].remote_id = Some("thread-rune".into());
        l.app.sessions[2].title = "Verify the release build".into();
        l.app.sessions[2].remote_id = Some("thread-release".into());
        l.app.projects.push(caelum_protocol::ProjectInfo {
            name: "rune".into(),
            path: "/projects/rune".into(),
        });
        l.app.approvals = vec![
            ApprovalPrompt {
                provider: "opencode".into(),
                project_path: "/projects/rune".into(),
                session_id: Some("thread-rune".into()),
                request_id: "floating-rune".into(),
                summary: "Run the focused keyboard tests?".into(),
                description: "Command: cargo test -p rune --lib keyboard_focus -- --nocapture"
                    .into(),
                attempt: "floating-rune-attempt".into(),
                supports_allow_always: false,
                repeatable: Some(ApprovalRule::ExactCommand(
                    "cargo test -p rune --lib keyboard_focus -- --nocapture".into(),
                )),
            },
            ApprovalPrompt {
                provider: "opencode".into(),
                project_path: "/projects/rune".into(),
                session_id: Some("thread-rune".into()),
                request_id: "floating-rune-clippy".into(),
                summary: "Lint the focused keyboard tests?".into(),
                description: "Command: cargo clippy -p rune --lib -- -D warnings".into(),
                attempt: "floating-rune-clippy-attempt".into(),
                supports_allow_always: false,
                repeatable: None,
            },
        ];
        return true;
    }
    l.app.sessions[0].remote_id = Some("thread-fixture".into());
    l.app.sessions[0].conversation = Default::default();
    if name == "questions" {
        l.app.apply(Event::Questions(vec![QuestionPrompt {provider:"codex".into(),project_path:project.into(),session_id:"thread-fixture".into(),request_id:"fixture".into(),title:"Choose the implementation scope".into(),fields:vec![json!({"key":"target","type":"multiselect","title":"Platforms","required":true,"options":[{"value":"macos","label":"macOS","description":"Native desktop experience"},{"value":"linux","label":"Linux","description":"Shared core and CLI"}],"default":["macos"],"custom":true})] }]));
    } else {
        let command = "cargo test --workspace --locked";
        let mut prompt = ApprovalPrompt {
            provider: "codex".into(),
            project_path: project.into(),
            session_id: Some("thread-fixture".into()),
            request_id: "fixture".into(),
            summary: "Run the workspace checks?".into(),
            description: command.into(),
            attempt: "example-grant".into(),
            supports_allow_always: false,
            repeatable: Some(ApprovalRule::ExactCommand(command.into())),
        };
        l.app.apply(Event::Approvals(vec![prompt.clone()]));
        if name == "approval-rules" {
            l.app.allow_similar(prompt.clone());
            settle(l);
            prompt.attempt = "example-match".into();
            l.app.apply(Event::Approvals(vec![prompt]));
            settle(l);
            crate::live::open_rules(l, l.app.sessions[0].key().unwrap());
        }
    }
    true
}

fn settle(l: &mut Live) {
    let (id, _) = l
        .app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Approve(..)))
        .unwrap();
    l.app.apply(Event::Approvals(vec![]));
    l.app.apply(Event::Completed(id, Ok(Reply::Done)));
}

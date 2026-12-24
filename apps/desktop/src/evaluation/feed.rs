use crate::{Workspace, live::Live};
use caelum_core::application::{Provider, Scope, Session, SessionScope, TaskStepStatus};
use serde_json::json;

mod machines;

const NOW: u64 = 1_800_000_000_000;

pub(super) fn design_project(l: &mut Live, project: &str) {
    use std::sync::LazyLock;
    static ICONS: LazyLock<[rune::Image; 2]> = LazyLock::new(|| {
        let website = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
            <rect width="32" height="32" rx="8" fill="#5362d5"/>
            <path fill="white" d="M16 4Q16 16 28 16Q16 16 16 28Q16 16 4 16Q16 16 16 4Z"/>
        </svg>"##;
        [include_bytes!("../../assets/icon.png").as_slice(), website]
            .map(|bytes| crate::live::decode_project_icon(bytes).expect("fixture project icon"))
    });
    l.app.projects.push(caelum_protocol::ProjectInfo {
        name: "caelum".into(),
        path: project.into(),
    });
    l.feed.seed_project_icon(project, ICONS[0].clone());
    l.feed
        .seed_project_icon("/projects/website", ICONS[1].clone());
}

fn active_step(session: &mut Session, title: &str) {
    session.conversation.set_working(true);
    session
        .conversation
        .tasks
        .replace_steps(vec![(None, title.into(), TaskStepStatus::InProgress)], NOW);
}

pub(super) fn worktree_sessions(l: &mut Live) {
    for (path, title, provider) in [
        (
            "/projects/caelum-native",
            "Restore the worktree sidebar",
            Provider::Codex,
        ),
        (
            "/projects/caelum-providers",
            "Reconnect provider sessions",
            Provider::OpenCode,
        ),
    ] {
        let index = l.app.new_session(Scope {
            project: path.into(),
            provider,
        });
        let session = &mut l.app.sessions[index];
        session.title = title.into();
        session.draft = format!("Independent draft for {title}");
        if provider == Provider::Codex {
            session.conversation.set_working(true);
        } else {
            session.queue.push(caelum_core::application::QueuedPrompt {
                skills: Vec::new(),
                provider_command: false,
                text: "Review the reconnect changes".into(),
                options: Default::default(),
            });
            session.pause_queue();
        }
    }
}

pub(super) fn scene(state: &mut Workspace, name: &str) -> bool {
    if name == "thread-subagents" {
        scene(state, "thread-tabs");
        crate::subagents::scene(state, "mixed");
        let l = crate::live::live_mut(state);
        let parent = &mut l.app.sessions[0];
        parent.title = "Review request retries".into();
        parent.conversation.used_tokens = Some(50_000);
        parent.conversation.context_window = Some(200_000);
        super::requests::composer_queue(parent, "composer-queued");
        l.app.questions.push(caelum_protocol::QuestionPrompt {
            provider: parent.scope.provider.as_str().into(),
            project_path: parent.scope.project.clone(),
            session_id: "ses_review_0".into(),
            request_id: "retry-choice".into(),
            title: "Should a manual disconnect stop retries?".into(),
            fields: vec![
                json!({"key":"retry","type":"boolean","title":"Stop retries", "default":true}),
            ],
        });
        return true;
    }
    if name == "thread-groups" {
        scene(state, "session-feed");
        let l = crate::live::live_mut(state);
        let fourth = l.app.new_session(l.app.sessions[0].scope.clone());
        l.app.sessions[fourth].title = "Empty workspace".into();
        for i in [0, 1, 2, fourth, 3] {
            l.app.select(i);
            l.sync_tabs();
        }
        l.sync_editors();
        return true;
    }
    if name == "session-feed-child" {
        scene(state, "session-feed");
        super::review::scene(state, "session-review-feedback");
        let l = crate::live::live_mut(state);
        let parent = &l.app.sessions[0];
        let project = parent.scope.project.clone();
        let url = l.app.session_pull_request(parent).unwrap().url.clone();
        let checkout = l.app.services.checkouts.get_mut(&project).unwrap();
        checkout.git.as_mut().unwrap().branch = parent.details.as_ref().unwrap().branch.clone();
        let index = l
            .app
            .fix_failing_check(project, url, "macOS app smoke test".into(), None)
            .unwrap();
        l.app.sessions[0].title = "Restore draft on tab switch".into();
        l.app.sessions[0].last_activity = Some(NOW - 8 * 60_000);
        l.app.sessions[0].conversation.set_working(true);
        let child = &mut l.app.sessions[index];
        child.title = "macOS app smoke test timeout".into();
        child.last_activity = Some(NOW);
        child.remote_id = Some("fixture-child".into());
        child.draft.clear();
        child.conversation.history(Provider::Codex, &[json!({"status":"inProgress", "items":[
            {"id":"request", "type":"userMessage", "content":[{"text":"Fix the failing macOS app smoke test on PR #95."}]},
            {"id":"progress", "type":"agentMessage", "text":"The test times out waiting for the composer after switching tabs. I’ll check when the new draft receives focus."}
        ]})], false);
        child.conversation.set_working(true);
        l.sync_editors();
        return true;
    }
    if !matches!(
        name,
        "session-feed"
            | "session-feed-details"
            | "thread-tabs"
            | "vercel-workspace"
            | "conversation-overview"
            | "session-feed-current"
            | "session-feed-empty"
            | "session-feed-many"
            | "session-feed-colours"
            | "session-feed-chats"
    ) {
        return false;
    }
    let l = state.live.as_mut().unwrap();
    l.feed.set_display_clock(NOW);
    for (i, session) in l.app.sessions.iter_mut().enumerate() {
        session.last_activity = Some(NOW - (i as u64 + 1) * 900_000);
    }
    let mut projects = vec![
        (
            "/projects/rune",
            "rune",
            "Keep keyboard focus in the editor",
            "fix/editor-focus",
            Provider::Codex,
            2,
        ),
        (
            "/projects/website",
            "website",
            "Ship the refreshed landing page",
            "feat/homepage",
            Provider::OpenCode,
            7,
        ),
        (
            "/projects/tools",
            "developer-tools",
            "Make local builds incremental",
            "build/dev-app",
            Provider::Codex,
            45,
        ),
    ];
    if matches!(name, "session-feed-colours" | "thread-tabs") {
        projects.extend([
            (
                "/projects/glance",
                "glance",
                "Polish the dashboard",
                "feat/dashboard",
                Provider::Codex,
                1,
            ),
            (
                "/projects/singularity",
                "singularity",
                "Keep workspace state consistent",
                "fix/state",
                Provider::OpenCode,
                3,
            ),
        ]);
    }
    for (path, name, title, branch, provider, age) in projects {
        l.app.projects.push(caelum_protocol::ProjectInfo {
            name: name.into(),
            path: path.into(),
        });
        let i = l.app.new_session(Scope {
            project: path.into(),
            provider,
        });
        let session = &mut l.app.sessions[i];
        session.title = title.into();
        session.remote_id = Some(format!("fixture-{i}"));
        session.last_activity = Some(NOW - age * 60_000);
        session.details = Some(caelum_protocol::SessionDetails {
            branch: Some(branch.into()),
            branches: vec![branch.into()],
            branch_is_current: true,
            changes: None,
        });
        session.unread = age == 7;
        let checkout = l.app.services.checkouts.entry(path.into()).or_default();
        checkout.git = Some(caelum_protocol::GitRepositoryStatus {
            project_path: path.into(),
            repository_root: Some(path.into()),
            branch: Some(branch.into()),
            changes: vec![],
        });
        let url = format!("https://github.com/example/{name}/pull/42");
        checkout
            .pull_requests
            .push(caelum_protocol::GitHubPullRequest {
                number: 42,
                title: title.into(),
                url: url.clone(),
                is_draft: false,
                base_ref_name: "main".into(),
                review_decision: None,
                summary: Some(caelum_protocol::GitHubPullRequestSummary {
                    updated_at: "2026-12-15T10:30:00Z".into(),
                    additions: 124,
                    deletions: 32,
                    status_check_rollup: Some(vec![
                        caelum_protocol::GitHubStatusCheck::StatusContext {
                            context: "Desktop".into(),
                            state: "SUCCESS".into(),
                            target_url: None,
                        },
                    ]),
                }),
            });
        l.app
            .services
            .record_discovered_pull_request(path, branch, url);
    }
    if name == "session-feed-details" {
        use caelum_core::application::{Event, Reply};
        let mut saved = l.app.snapshot();
        saved.sessions[3].brief = Some(
            serde_json::from_value(json!({
                "entry": "reply",
                "progress": "Keyboard focus stays in the editor when switching tabs.",
                "next": "Review the keyboard shortcuts."
            }))
            .unwrap(),
        );
        let mut restored = caelum_core::application::Workspace::default();
        restored.enable_store("/unused/workspace.json".into());
        let load = restored.commands()[0].0;
        restored.apply(Event::Completed(
            load,
            Ok(Reply::Snapshot(Some(Box::new(saved)))),
        ));
        let mut finished = restored.sessions.remove(3);
        use caelum_core::application::{Access, Binding};
        finished.projects = Some(vec![
            Binding {
                worktree: "/projects/website".into(),
                access: Access::Read,
            },
            Binding {
                worktree: "/projects/tools".into(),
                access: Access::Write,
            },
        ]);
        finished.details = l.app.sessions[3].details.take();
        l.app.sessions[3] = finished;
        let queued = &mut l.app.sessions[1];
        queued.title = "Check keyboard shortcuts".into();
        queued.last_activity = Some(NOW - 60_000);
        queued.options.model = Some("GPT-5.4".into());
        super::requests::composer_queue(queued, "composer-queued");
        l.app.sessions[2].draft = "Which providers support background commands?".into();
        let site = &mut l.app.sessions[4];
        site.unread = false;
        site.conversation.history(Provider::OpenCode, &[json!({
            "id":"page","type":"assistant","content":[
                {"id":"read","type":"tool","name":"read","state":{"status":"running","input":{"filePath":"src/index.tsx"}}}
            ]
        })], false);
        active_step(site, "Checking mobile navigation");
    }
    if name == "session-feed-current" {
        l.app.preferences.session_scope = SessionScope::CurrentProject;
    }
    if matches!(name, "session-feed-colours" | "thread-tabs") {
        let i = l.app.new_session(Scope {
            project: "/scratch/workshop".into(),
            provider: Provider::Codex,
        });
        let chat = &mut l.app.sessions[i];
        chat.unbound = true;
        chat.title = "Workshop notes".into();
        chat.last_activity = Some(NOW - 30_000);
    }
    if name == "session-feed-chats" {
        for (title, provider, hours, pinned) in [
            ("Workshop notes", Provider::OpenCode, 48, true),
            (
                "Improve release notes for the desktop app",
                Provider::Codex,
                1,
                false,
            ),
            ("Clean up stale worktrees", Provider::OpenCode, 3, false),
            ("Subnet routing on the laptop", Provider::Codex, 24, false),
            ("Compare window managers", Provider::OpenCode, 72, false),
            ("Plan the next workshop", Provider::Codex, 96, false),
        ] {
            let i = l.app.new_session(Scope {
                project: format!("/scratch/chat-{hours}"),
                provider,
            });
            let chat = &mut l.app.sessions[i];
            chat.unbound = true;
            chat.title = title.into();
            chat.last_activity = Some(NOW - hours * 3_600_000);
            chat.pinned = pinned;
        }
    }
    if name == "session-feed-empty" {
        l.panels.searching_sessions = true;
        l.panels.sessions.replace_text("No matching session");
    }
    if name == "session-feed-many" {
        many(l, 2000);
    }
    if name == "thread-tabs" {
        use caelum_core::application::{Entry, EntryKind};

        let checkout = l
            .app
            .services
            .checkouts
            .get_mut("/projects/caelum")
            .unwrap();
        checkout.git.as_mut().unwrap().branch = Some("work/session-4".into());
        let session = &mut l.app.sessions[0];
        session.title = "Application-wide design improvements".into();
        session.last_activity = Some(NOW);
        session.draft.clear();
        session.scope.provider = Provider::OpenCode;
        session.options.agent = Some("build".into());
        session.options.model = Some("openai/gpt-6.3-astra-fast".into());
        session.options.effort = Some("max".into());
        session.conversation.used_tokens = Some(50_000);
        session.conversation.context_window = Some(200_000);
        let efforts = ["low", "medium", "high", "xhigh", "max", "ultra", "personal"]
            .map(|id| json!({"id": id, "name": id}));
        l.app.choices.insert(
            session.scope.clone(),
            serde_json::from_value(json!({
                "models": [{"id": session.options.model, "name": "GPT-6.3 Astra Fast",
                            "efforts": efforts}],
                "agents": [{"id": "build", "name": "Build"}]
            }))
            .unwrap(),
        );
        l.app.sessions[1].title = "Restore the worktree sidebar".into();
        l.app.sessions[8].title = "Workshop notes for the next release".into();
        let chat = l.app.new_background_general_session(Provider::OpenCode);
        l.app.sessions[chat].title = "Weekly release notes".into();
        l.app.sessions[chat].last_activity = Some(NOW - 3_600_000);
        for index in [0, 4, 8, 3, 7, chat, 6, 0] {
            l.app.select(index);
            l.sync_tabs();
        }
        l.app.sessions[3].unread = true;
        let site = &mut l.app.sessions[4].conversation;
        site.set_working(true);
        site.entries.push(Entry::new(
            "layout".into(),
            EntryKind::Reasoning,
            "Check the landing page at laptop widths.".into(),
            false,
        ));
        active_step(
            &mut l.app.sessions[6],
            "Checking chart contrast in dark mode",
        );
    }
    l.app.select(0);
    l.sync_editors();
    if name == "conversation-overview" {
        overview(l);
        super::usage::apply_stats(l, "/projects/caelum", "stats");
        crate::overview::open(state, &mut rune::Tx::default());
    } else if name == "vercel-workspace" {
        l.app.preferences.theme_family = "vercel".into();
        overview(l);
        workspace(state);
    }
    true
}

pub(super) fn catchup(s: &mut Workspace) {
    scene(s, "thread-tabs");
    let l = crate::live::live_mut(s);
    let model = l.app.sessions[0].options.model.clone();
    conversation(
        l,
        "Each conversation now restores its draft and reading position. If you were following the latest message, you’ll land on the first new reply.\n\nAll **18 session tests** passed, including switching tabs during a reply.",
    );
    l.app.sessions[0].options.model = model;
    l.catchup.preview(0, "reply");
}

pub(super) fn solo(s: &mut Workspace) {
    s.sidebar.set_open(false);
    let l = crate::live::live_mut(s);
    l.app.preferences.theme_family = "vercel".into();
    l.feed.set_display_clock(NOW);
    conversation(
        l,
        "Each tab now owns its draft, selection and scroll position. Switching tabs restores all three together.\n\n### When a reply arrives\n\nThe transcript follows new messages only if you were already at the bottom.\n\n```rust\nif reading.at_end() {\n    transcript.follow_latest();\n} else {\n    transcript.restore(reading.anchor());\n}\n```\n\nAll **18 session tests** passed, including the case where a reply arrives in a background tab.",
    );
    l.sync_tabs();
}

fn conversation(l: &mut Live, reply: &str) {
    let current = &mut l.app.sessions[0];
    current.title = "Restore draft on tab switch".into();
    current.last_activity = Some(NOW - 120_000);
    current.options.model = Some("GPT-5.4".into());
    current.draft.clear();
    let started = NOW - 207_000;
    current.conversation = Default::default();
    current.conversation.history(Provider::OpenCode, &[
        json!({"id":"question","type":"user","text":"Why does my draft disappear when I switch tabs?","time":{"created":started-60_000}}),
        json!({"id":"diagnosis","type":"assistant","time":{"created":started-59_000,"completed":started-40_000},"content":[
            {"type":"text","text":"The tab switch resets the editor before the next session can restore its draft. The draft is still saved in `session.draft`.\n\nThe same reset also drops the scroll anchor, so returning to a long thread jumps to the latest reply."}
        ]}),
        json!({"id":"prompt","type":"user","text":"Keep the draft and reading position when switching sessions.","time":{"created":started}}),
        json!({"id":"work","type":"assistant","time":{"created":started,"completed":started+73_000},"content":[
            {"id":"think","type":"reasoning","text":"Trace the active editor and the transcript scroll anchor.","time":{"completed":started+8_000}},
            {"id":"read","type":"tool","name":"read","state":{"status":"completed","input":{"filePath":"src/session.rs"},"time":{"start":started+8_000,"end":started+10_000}}},
            {"id":"patch","type":"tool","name":"apply_patch","state":{"status":"completed","input":{"path":"src/session.rs","patch":super::turns::MULTI_PATCH},"time":{"start":started+10_000,"end":started+25_000}}},
            {"id":"test","type":"tool","name":"bash","state":{"status":"completed","input":{"command":"cargo test session"},"metadata":{"exit":0},"content":[{"type":"text","text":"18 passed; 0 failed"}],"time":{"start":started+25_000,"end":started+73_000}}}
        ]}),
    ], false);
    super::turns::finish_patch(l, true, true, reply);
    l.sync_editors();
    l.drafts[0].clear();
}

/// Exercise the populated workspace with a request from a background tab.
fn workspace(s: &mut Workspace) {
    let l = crate::live::live_mut(s);
    conversation(
        l,
        "Switching tabs now restores the draft and scroll position for that conversation. A background reply only moves the view if you were already at the bottom.\n\nI also capped the composer at **180 px** so a long draft leaves the last reply in view.\n\nThe session tests pass, including switching tabs while a reply is streaming.",
    );
    for index in [0, 3, 4, 0] {
        l.app.select(index);
        l.sync_tabs();
    }
    crate::panels::terminal_scene(s);
}

fn overview(l: &mut Live) {
    use caelum_core::application::{Entry, EntryKind, QueuedPrompt};
    let session = &mut l.app.sessions[1];
    session.title = "Reconnect after sleep".into();
    session.remote_id = Some("reconnect-example".into());
    session.conversation.entries.push(Entry::new(
        "reconnect".into(),
        EntryKind::User,
        "Reconnect to the remote workspace when the laptop wakes up.".into(),
        true,
    ));
    l.app.questions.push(caelum_protocol::QuestionPrompt {
        provider: session.scope.provider.as_str().into(),
        project_path: session.scope.project.clone(),
        session_id: "reconnect-example".into(),
        request_id: "retry-choice".into(),
        title: "Questions".into(),
        fields: vec![
            json!({"key":"retry","type":"boolean","title":"Retry policy",
            "description":"Should a manual disconnect stop automatic retries?", "default":true}),
        ],
    });
    let adapters = &mut l.app.sessions[2];
    adapters.title = "Review the provider adapters".into();
    adapters.unread = true;
    let mut edit = Entry::new(
        "model-selection".into(),
        EntryKind::Tool,
        String::new(),
        true,
    );
    edit.name = "fileChange".into();
    edit.metadata = json!({"changes":[
        {"path":"src/providers.rs","diff":"@@ -1 +1,2 @@\n-defaults.model = model;\n+let provider = defaults.for_provider(id);\n+provider.model = model;"},
        {"path":"tests/providers.rs","diff":"@@ -1 +1,2 @@\n switch_provider();\n+assert_eq!(model(), saved);"}
    ]});
    adapters.conversation.entries.extend([
        Entry::new(
            "defaults".into(),
            EntryKind::User,
            "Check that switching providers preserves each model selection.".into(),
            true,
        ),
        edit,
        Entry::new(
            "adapters".into(),
            EntryKind::Assistant,
            "All three providers now keep their own session and model defaults.\n\nSwitching back to **Codex** restores the last selected model. I added a regression test for the round trip through `OpenCode`.".into(),
            true,
        ),
    ]);
    let focus = &mut l.app.sessions[3].conversation;
    focus.entries.push(Entry::new(
        "focus".into(),
        EntryKind::User,
        "Keep the editor focused when I open the inspector.".into(),
        true,
    ));
    focus.begin_turn(None, NOW - 180_000);
    focus.apply(Provider::Codex, "item/agentMessage/delta",
        &json!({"itemId":"focus-progress", "delta":"I’m tracing where the editor loses focus when the inspector opens."}));
    let session = &l.app.sessions[4];
    l.app.approvals.push(caelum_protocol::ApprovalPrompt {
        attempt: "fixture".into(),
        repeatable: Some(caelum_protocol::ApprovalRule::ExactCommand(
            "cargo test --workspace --locked".into(),
        )),
        provider: session.scope.provider.as_str().into(),
        project_path: session.scope.project.clone(),
        session_id: session.remote_id.clone(),
        request_id: "preview-site".into(),
        summary: "Run the workspace tests?".into(),
        description:
            "Command: cargo test --workspace --locked\nWorking directory: /projects/website".into(),
    });
    l.app.sessions[5].queue.push(QueuedPrompt {
        skills: Vec::new(),
        provider_command: false,
        text: "Compare the cold and incremental build times before the next release.".into(),
        options: Default::default(),
    });
    let mut host =
        caelum_core::host_stats::HostHistory::from_sample(caelum_core::host_stats::HostSample {
            name: "MacBook Pro".into(),
            used_gb: 27.0,
            total_gb: 48.0,
            cpu_percent: 22.0,
        });
    for cpu in [24.0, 18.0, 31.0, 29.0, 20.0, 25.0, 34.0, 28.0, 27.0] {
        host.push(caelum_core::host_stats::HostSample {
            name: "MacBook Pro".into(),
            used_gb: 27.0,
            total_gb: 48.0,
            cpu_percent: cpu,
        });
    }
    l.app.services.host = Some(host);
    machines::seed(l);
    if let Some(checkout) = l.app.services.checkouts.get_mut("/projects/rune") {
        checkout.usage.insert(
            Provider::Antigravity,
            json!({
                "tier": {"name": "Google AI Pro"},
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {
                                "name": "Weekly Limit Remaining",
                                "window": "weekly",
                                "remaining_fraction": 0.86,
                                "description": "Refreshes in 5 days."
                            },
                            {
                                "name": "Five Hour Limit Remaining",
                                "window": "5h",
                                "remaining_fraction": 0.47,
                                "description": "Refreshes in 3 hours."
                            }
                        ]
                    },
                    {
                        "name": "Claude Models",
                        "buckets": [{
                            "name": "Five Hour Limit Remaining",
                            "window": "5h",
                            "remaining_fraction": 0.55,
                            "description": "Refreshes in 2 hours."
                        }]
                    }
                ]
            }),
        );
        checkout.usage.insert(
            Provider::OpenCode,
            json!({
                "workspace": {"name": "OpenCode Go"},
                "go": {
                    "rolling": {"percent": 24.0, "resetsAt": NOW + 3 * 3_600_000, "limited": false},
                    "weekly": {"percent": 41.0, "resetsAt": NOW + 2 * 86_400_000, "limited": false}
                }
            }),
        );
    }
}

pub(super) fn sidebar_projects(l: &mut Live, project: &str) {
    for (path, name) in [
        ("/projects/rune", "rune"),
        ("/projects/website", "website"),
        ("/projects/tools", "developer-tools"),
    ] {
        l.app.projects.push(caelum_protocol::ProjectInfo {
            path: path.into(),
            name: name.into(),
        });
        let index = l.app.new_session(Scope {
            project: path.into(),
            provider: Provider::Codex,
        });
        l.app.sessions[index].draft = format!("Independent draft for {name}");
        l.app.services.checkouts.entry(path.into()).or_default().git = Some(
            serde_json::from_value(json!({
                "projectPath":path,"repositoryRoot":path,"branch":"main","changes":[]
            }))
            .unwrap(),
        );
    }
    for n in 0..6 {
        let index = l.app.new_session(Scope {
            project: project.into(),
            provider: Provider::Codex,
        });
        l.app.sessions[index].title = format!("Workspace task {}", n + 1);
    }
    l.app
        .services
        .checkouts
        .get_mut(project)
        .unwrap()
        .pull_requests = [
        "Give projects and reviews room to breathe",
        "Restore independent session drafts",
        "Improve native keyboard navigation",
        "Polish the compact review workspace",
        "Keep provider requests scoped",
        "Refresh the desktop documentation",
    ]
    .iter()
    .enumerate()
    .map(|(i, title)| caelum_protocol::GitHubPullRequest {
        number: 101 + i as u64,
        title: (*title).into(),
        url: format!("https://github.com/caelurium/caelum/pull/{}", 101 + i),
        is_draft: false,
        base_ref_name: "main".into(),
        review_decision: None,
        summary: None,
    })
    .collect();
    l.app.select(0);
}

fn many(l: &mut Live, count: usize) {
    for n in 0..count {
        let i = l.app.new_session(Scope {
            project: "/projects/rune".into(),
            provider: Provider::Codex,
        });
        l.app.sessions[i].title = format!("Historical session {n}");
        l.app.sessions[i].last_activity = Some(NOW - (n as u64 + 1) * 86_400_000);
    }
}

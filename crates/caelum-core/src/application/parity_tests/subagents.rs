mod codex;
mod progress;

use super::*;
use crate::application::subagents::Subagent;

fn launch(id: &str, at: u64) -> serde_json::Value {
    json!({"id": format!("msg_{id}"), "type": "assistant", "time": {"created": at, "completed": at + 100}, "content": [{
        "type": "tool", "id": id, "name": "subagent", "time": {"created": at, "completed": at + 100},
        "state": {"status": "completed", "input": {"agent": "explore", "description": "Map request flow", "prompt": "Trace the café request path.", "background": true},
        "metadata": {"sessionID": "ses_child", "status": "running"}, "content": [{"type": "text", "text": "Subagent running in the background"}]}
    }]})
}

fn result(id: &str, at: u64, state: &str) -> serde_json::Value {
    json!({"id": id, "type": "synthetic", "time": {"created": at}, "description": "Map request flow",
        "metadata": {"source": "subagent", "childID": "ses_child", "agent": "explore", "state": state},
        "text": format!("<subagent sessionID=\"ses_child\" state=\"{state}\" description=\"Map request flow\">\nFound the café handler.\n</subagent>")})
}

#[test]
fn opencode_links_require_an_opencode_session_even_when_the_id_is_safe_for_codex() {
    for id in [
        "thread-worker",
        "ses_child-with-hyphen",
        "ses_",
        "ses_child/other",
    ] {
        let mut app = workspace();
        let mut task = launch("task", 1000);
        let state = &mut task["content"][0]["state"];
        state["metadata"]["sessionID"] = id.into();
        state["input"]["sessionID"] = id.into();
        let mut report = result("report", 1500, "completed");
        report["metadata"]["childID"] = id.into();
        let c = &mut app.sessions[0].conversation;
        c.history(Provider::OpenCode, &[task, report], false);
        assert_eq!(crate::application::subagents::count(&c.entries), 1);
        assert!(!c.entries[0].background());
        assert!(Subagent::from_entry(&c.entries[0])
            .unwrap()
            .session_id
            .is_none());
        assert!(app.peek_subagent(0, "opencode-tool-task").is_none());
        assert_eq!(app.sessions.len(), 2);
    }
}

#[test]
fn background_subagents_stay_running_until_the_report_and_reconcile_with_history() {
    let start = launch("task", 1000);
    let done = result("msg_done", 2500, "completed");
    let mut live = Conversation::default();
    live.apply(
        Provider::OpenCode,
        "session.tool.input.started",
        &json!({"id":"task", "name":"subagent", "_created":1000}),
    );
    let part = &start["content"][0]["state"];
    live.apply(
        Provider::OpenCode,
        "session.tool.called",
        &json!({"id":"task", "input":part["input"]}),
    );
    live.apply(
        Provider::OpenCode,
        "session.tool.progress",
        &json!({"id":"task", "metadata":part["metadata"]}),
    );
    let success = json!({"id":"task", "metadata":part["metadata"], "content":part["content"], "_created":1100});
    live.apply(Provider::OpenCode, "session.tool.success", &success);
    live.settle();
    assert!(!live.entries[0].complete());
    assert!(live.entries[0].background());
    assert!(live.entries[0].output.is_empty());
    assert_eq!(
        presentation::Tool::from_entry(&live.entries[0], 2000).timing,
        "1.0s"
    );
    live.apply(Provider::OpenCode, "session.synthetic", &done);
    live.apply(Provider::OpenCode, "session.tool.success", &success);
    live.history(Provider::OpenCode, std::slice::from_ref(&start), false);
    let mut restored = Conversation::default();
    restored.history(Provider::OpenCode, &[start.clone(), done.clone()], false);
    live.history(Provider::OpenCode, &[start, done], false);
    for conversation in [&live, &restored] {
        assert_eq!(conversation.entries.len(), 1);
        let entry = &conversation.entries[0];
        assert_eq!(entry.id, "opencode-tool-task");
        assert!(entry.complete());
        let tool = presentation::Tool::from_entry(entry, 9000);
        assert_eq!(tool.output, "Found the café handler.");
        assert_eq!(tool.outcome, presentation::Outcome::Success);
        assert_eq!(tool.timing, "1.5s");
        let task = Subagent::from_entry(entry).unwrap();
        assert_eq!(task.agent, "explore");
        assert_eq!(task.description, "Map request flow");
        assert_eq!(task.prompt, "Trace the café request path.");
        assert_eq!(task.session_id.as_deref(), Some("ses_child"));
    }
}

#[test]
fn completion_only_pages_keep_results_and_merge_when_older_launches_arrive() {
    for (state, outcome) in [
        ("completed", presentation::Outcome::Success),
        ("error", presentation::Outcome::Failure),
        ("cancelled", presentation::Outcome::Interrupted),
    ] {
        let mut conversation = Conversation::default();
        let done = result("msg_done", 2500, state);
        conversation.history(Provider::OpenCode, &[done], false);
        let entry = &conversation.entries[0];
        assert_eq!(entry.kind(), EntryKind::Tool);
        assert!(Subagent::from_entry(entry).is_some());
        let tool = presentation::Tool::from_entry(entry, 9000);
        assert_eq!(tool.output, "Found the café handler.");
        assert_eq!(tool.outcome, outcome);
        assert!(tool.timing.is_empty());
        conversation.history(Provider::OpenCode, &[launch("task", 1000)], true);
        assert_eq!(conversation.entries.len(), 1);
        assert_eq!(conversation.entries[0].id, "opencode-tool-task");
        assert_eq!(
            presentation::Tool::from_entry(&conversation.entries[0], 9000).outcome,
            outcome
        );
    }
}

#[test]
fn a_late_report_does_not_finish_a_newer_round_in_the_same_child() {
    let mut conversation = Conversation::default();
    let first = result("msg_first", 2000, "completed");
    conversation.history(
        Provider::OpenCode,
        &[launch("first", 1000), first.clone(), launch("next", 3000)],
        false,
    );
    conversation.apply(Provider::OpenCode, "session.synthetic", &first);
    assert_eq!(conversation.entries.len(), 2);
    assert!(conversation.entries[0].complete());
    assert!(!conversation.entries[1].complete());
    let mut second = result("msg_second", 5000, "error");
    second["text"] = "Second round failed".into();
    conversation.apply(Provider::OpenCode, "session.synthetic", &second);
    assert_eq!(conversation.entries.len(), 2);
    assert!(conversation.entries[1].complete());
    assert_eq!(conversation.entries[0].output, "Found the café handler.");
    assert_eq!(conversation.entries[1].output, "Second round failed");
    assert_eq!(
        presentation::Tool::from_entry(&conversation.entries[1], 9000).timing,
        "2.0s"
    );
}

#[test]
fn followups_joining_a_running_child_finish_together_without_repeating_the_report() {
    let mut conversation = Conversation::default();
    conversation.history(
        Provider::OpenCode,
        &[launch("first", 1000), launch("followup", 1500)],
        false,
    );
    assert_eq!(
        crate::application::subagents::running(&conversation.entries),
        1
    );
    conversation.apply(
        Provider::OpenCode,
        "session.synthetic",
        &result("msg_done", 2500, "completed"),
    );
    assert_eq!(
        crate::application::subagents::running(&conversation.entries),
        0
    );
    assert_eq!(conversation.entries.len(), 2);
    assert!(conversation.entries[0].output.is_empty());
    assert_eq!(conversation.entries[1].output, "Found the café handler.");
}

#[test]
fn paged_handoffs_finish_after_the_report_has_already_joined_another_task() {
    for order in [["followup", "first"], ["first", "followup"]] {
        let mut conversation = Conversation::default();
        conversation.history(
            Provider::OpenCode,
            &[result("msg_done", 2500, "completed")],
            false,
        );
        for id in order {
            conversation.history(
                Provider::OpenCode,
                &[launch(id, if id == "first" { 1000 } else { 1500 })],
                true,
            );
        }
        assert_eq!(
            crate::application::subagents::running(&conversation.entries),
            0
        );
        assert_eq!(conversation.entries.len(), 2);
        for entry in &conversation.entries {
            assert!(entry.complete());
            assert_eq!(entry.metadata["ended"], 2500);
            assert_eq!(
                entry.output,
                if entry.id == "opencode-tool-followup" {
                    "Found the café handler."
                } else {
                    ""
                }
            );
        }
    }
}

#[test]
fn reports_arriving_in_reverse_order_recover_each_rounds_own_outcome() {
    let mut conversation = Conversation::default();
    conversation.history(
        Provider::OpenCode,
        &[
            launch("first", 1000),
            launch("joined", 1500),
            launch("next", 3000),
        ],
        false,
    );
    let mut newer = result("msg_newer", 5000, "error");
    newer["text"] = "Next round failed".into();
    conversation.apply(Provider::OpenCode, "session.synthetic", &newer);
    conversation.apply(
        Provider::OpenCode,
        "session.synthetic",
        &result("msg_first", 2000, "completed"),
    );
    assert_eq!(conversation.entries.len(), 3);
    assert_eq!(
        crate::application::subagents::running(&conversation.entries),
        0
    );
    assert_eq!(conversation.entries[0].status(), "completed");
    assert_eq!(conversation.entries[0].metadata["ended"], 2000);
    assert!(conversation.entries[0].output.is_empty());
    assert_eq!(conversation.entries[1].output, "Found the café handler.");
    assert_eq!(conversation.entries[2].status(), "error");
    assert_eq!(conversation.entries[2].output, "Next round failed");
}

#[test]
fn foreground_results_keep_output_and_unrelated_markup_stays_literal() {
    let mut message = launch("task", 1000);
    message["content"][0]["state"]["metadata"]["status"] = "completed".into();
    message["content"][0]["state"]["content"][0]["text"] =
        "<subagent sessionID=\"ses_child\" state=\"completed\">\nResult\n</subagent>".into();
    let mut conversation = Conversation::default();
    conversation.history(Provider::OpenCode, &[message], false);
    assert!(conversation.entries[0].complete());
    assert_eq!(conversation.entries[0].output, "Result");
    let mut literal = result("msg_literal", 3000, "completed");
    literal["metadata"]["source"] = "plugin".into();
    conversation.history(Provider::OpenCode, std::slice::from_ref(&literal), false);
    assert_eq!(conversation.entries[1].kind(), EntryKind::Status);
    assert_eq!(conversation.entries[1].text, literal["text"]);
    assert_eq!(
        crate::application::subagents::running(&conversation.entries),
        0
    );
    conversation.history(Provider::OpenCode, &[launch("next", 4000)], false);
    literal["id"] = "msg_shell".into();
    literal["text"] = "<background-result>Child finished.</background-result>".into();
    conversation.history(Provider::OpenCode, &[literal], false);
    assert_eq!(
        conversation.entries.last().unwrap().kind(),
        EntryKind::Status
    );
    assert_eq!(
        crate::application::subagents::running(&conversation.entries),
        1
    );
}

#[test]
fn opening_a_subagent_reuses_its_scoped_session_without_changing_parent_drafts() {
    let mut app = workspace();
    app.sessions[0].draft = "Parent draft".into();
    app.sessions[0]
        .conversation
        .history(Provider::OpenCode, &[launch("task", 1000)], false);

    app.sessions[1].scope = Scope {
        project: "/other".into(),
        provider: Provider::OpenCode,
    };
    app.sessions[1].remote_id = Some("ses_child".into());
    app.select(1);
    let child = app.peek_subagent(0, "opencode-tool-task").unwrap();
    assert_eq!(app.selected, Some(1));
    assert_eq!(app.peek_subagent(0, "opencode-tool-task"), Some(child));
    assert_eq!(app.open_subagent(0, "opencode-tool-task"), Some(child));
    assert_ne!(child, 1);
    assert_eq!(app.sessions[child].scope, app.sessions[0].scope);
    assert_eq!(app.selected, Some(child));
    assert_eq!(app.sessions[0].draft, "Parent draft");
    assert_eq!(app.subagent_parent(child), Some(0));
    assert_eq!(app.open_subagent(0, "opencode-tool-task"), Some(child));
    assert_eq!(app.sessions.len(), 3);
    let commands = app.commands();
    let resumes: Vec<_> = commands
        .iter()
        .filter_map(|(_, cmd)| {
            if let Command::Resume(key) = cmd {
                Some(key)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(resumes.len(), 1);
    assert_eq!(resumes[0].id, "ses_child");
    assert_eq!(resumes[0].scope.project, "/project");
    app.sessions[child].archive_fixture(ArchiveFixture::Forgotten);
    assert!(app.open_subagent(0, "opencode-tool-task").is_none());
    assert!(app.open_subagent(0, "missing").is_none());
}

#[test]
fn discovery_skips_new_subagent_sessions_and_hides_saved_subagents_from_sidebar() {
    let mut app = workspace();
    let scope = Scope {
        project: "/project".into(),
        provider: Provider::OpenCode,
    };
    app.projects.push(caelum_protocol::ProjectInfo {
        path: "/project".into(),
        name: "Project".into(),
    });
    app.sessions[0].scope = scope.clone();
    app.sessions[0].remote_id = Some("ses_parent".into());
    app.sessions[1].scope = scope.clone();
    app.sessions[1].remote_id = Some("ses_saved_child".into());
    app.sessions[1].conversation.set_working(true);
    assert_eq!(app.sidebar_sessions(Some("/project"), "", false).len(), 2);

    app.discover_sessions(scope.clone());
    let list_req = app
        .commands()
        .into_iter()
        .find(|(_, cmd)| matches!(cmd, Command::List(s) if s == &scope))
        .unwrap()
        .0;
    app.apply(Event::Completed(
        list_req,
        Ok(Reply::Sessions(vec![
            Summary {
                key: SessionKey {
                    scope: scope.clone(),
                    id: "ses_saved_child".into(),
                },
                title: "Explore persistence".into(),
                updated_at: Some(2000),
                working: true,
                parent_id: Some("ses_parent".into()),
                options: Options::default(),
            },
            Summary {
                key: SessionKey {
                    scope: scope.clone(),
                    id: "ses_new_child".into(),
                },
                title: "Explore runtime".into(),
                updated_at: Some(2001),
                working: true,
                parent_id: Some("ses_parent".into()),
                options: Options::default(),
            },
        ])),
    ));

    assert_eq!(app.sessions.len(), 2);
    assert!(matches!(
        &app.sessions[1].origin,
        Some(caelum_protocol::SessionOrigin::Subagent {
            parent_remote_id,
            ..
        }) if parent_remote_id == "ses_parent"
    ));
    assert_eq!(app.subagent_parent(1), Some(0));
    assert_eq!(
        app.sidebar_sessions(Some("/project"), "", false),
        vec![crate::application::FeedSession::Local(0)]
    );
    assert!(app.overview_sessions("").is_empty());
}

#[test]
fn peeking_or_resuming_a_subagent_keeps_it_hidden_from_sidebar() {
    let mut app = workspace();
    let scope = Scope {
        project: "/project".into(),
        provider: Provider::OpenCode,
    };
    app.projects.push(caelum_protocol::ProjectInfo {
        path: "/project".into(),
        name: "Project".into(),
    });
    app.sessions[0].scope = scope.clone();
    app.sessions[0].remote_id = Some("ses_parent".into());
    app.sessions[0]
        .conversation
        .history(Provider::OpenCode, &[launch("task", 1000)], false);
    app.sessions[1].scope = scope.clone();
    app.sessions[1].remote_id = Some("ses_resumed_child".into());

    let child = app.peek_subagent(0, "opencode-tool-task").unwrap();
    assert!(matches!(
        &app.sessions[child].origin,
        Some(caelum_protocol::SessionOrigin::Subagent {
            parent_remote_id,
            entry_id,
        }) if parent_remote_id == "ses_parent" && entry_id == "opencode-tool-task"
    ));
    app.sessions[0].conversation.entries.clear();
    assert_eq!(app.subagent_parent(child), Some(0));

    app.refresh_session(1);
    let resume_req = app
        .commands()
        .into_iter()
        .find(|(_, cmd)| matches!(cmd, Command::Resume(k) if k.id == "ses_resumed_child"))
        .unwrap()
        .0;
    app.apply(Event::Completed(
        resume_req,
        Ok(Reply::Session(Summary {
            key: SessionKey {
                scope,
                id: "ses_resumed_child".into(),
            },
            title: "Explore CLI".into(),
            updated_at: Some(3000),
            working: false,
            parent_id: Some("ses_parent".into()),
            options: Options::default(),
        })),
    ));

    assert_eq!(
        app.sidebar_sessions(Some("/project"), "", false),
        vec![crate::application::FeedSession::Local(0)]
    );
}

#[test]
fn stop_all_and_input_count_traverse_nested_orchestrator_workers() {
    let mut app = workspace();
    let scope = Scope {
        project: "/project".into(),
        provider: Provider::OpenCode,
    };
    app.sessions[0].scope = scope.clone();
    app.sessions[0].remote_id = Some("ses_main".into());
    app.sessions[0].conversation.history(
        Provider::OpenCode,
        &[json!({
            "id": "msg_orch",
            "type": "assistant",
            "time": {"created": 1000, "completed": 1100},
            "content": [{
                "type": "tool",
                "id": "orch_task",
                "name": "subagent",
                "time": {"created": 1000, "completed": 1100},
                "state": {
                    "status": "completed",
                    "input": {
                        "agent": "orchestrator",
                        "description": "Coordinate build",
                        "prompt": "Build calculator",
                        "background": true
                    },
                    "metadata": {"sessionID": "ses_orch", "status": "running"},
                    "content": [{"type": "text", "text": "Running"}]
                }
            }]
        })],
        false,
    );
    app.sessions[1].scope = scope.clone();
    app.sessions[1].remote_id = Some("ses_orch".into());
    app.sessions[1].conversation.history(
        Provider::OpenCode,
        &[json!({
            "id": "msg_worker",
            "type": "assistant",
            "time": {"created": 1200, "completed": 1300},
            "content": [{
                "type": "tool",
                "id": "worker_task",
                "name": "subagent",
                "time": {"created": 1200, "completed": 1300},
                "state": {
                    "status": "completed",
                    "input": {
                        "agent": "general",
                        "description": "Write engine.js",
                        "prompt": "Implement engine.js",
                        "background": true
                    },
                    "metadata": {"sessionID": "ses_worker", "status": "running"},
                    "content": [{"type": "text", "text": "Running"}]
                }
            }]
        })],
        false,
    );
    app.questions.push(caelum_protocol::QuestionPrompt {
        provider: "opencode".into(),
        project_path: "/project".into(),
        session_id: "ses_worker".into(),
        request_id: "q_worker".into(),
        title: "Confirm choice".into(),
        fields: Vec::new(),
    });
    assert_eq!(app.subagent_input_count(0), 1);

    let _ = app.commands();
    assert_eq!(app.stop_all_subagents(0), 2);
    let cancelled: Vec<String> = app
        .commands()
        .into_iter()
        .filter_map(|(_, cmd)| match cmd {
            Command::Cancel(key) => Some(key.id),
            _ => None,
        })
        .collect();
    assert!(cancelled.contains(&"ses_orch".to_string()));
    assert!(cancelled.contains(&"ses_worker".to_string()));
}

#[test]
fn background_orchestrator_keeps_main_session_nonblocking_with_single_final_notification() {
    let mut app = workspace();
    let scope = Scope {
        project: "/project".into(),
        provider: Provider::OpenCode,
    };
    app.window_background = true;
    app.sessions[0].scope = scope.clone();
    app.sessions[0].remote_id = Some("ses_main".into());
    app.sessions[0].title = "Main session".into();
    app.sessions[0].conversation.set_working(true);

    let event = |session_id: &str, kind: &str, mut data: serde_json::Value| {
        data["sessionID"] = session_id.into();
        opencode(kind, data)
    };

    app.apply(event(
        "ses_main",
        "session.tool.input.started",
        json!({"id": "orch", "name": "subagent", "_created": 1000}),
    ));
    app.apply(event(
        "ses_main",
        "session.tool.called",
        json!({
            "id": "orch",
            "input": {
                "agent": "orchestrator",
                "description": "Build calculator",
                "prompt": "Coordinate build",
                "background": true
            }
        }),
    ));
    app.apply(event(
        "ses_main",
        "session.tool.success",
        json!({
            "id": "orch",
            "metadata": {"sessionID": "ses_orch", "status": "running"},
            "content": [{"type": "text", "text": "Running"}],
            "_created": 1100
        }),
    ));
    let _ = app.commands();
    app.apply(event(
        "ses_main",
        "session.execution.succeeded",
        json!({"_created": 1200}),
    ));

    assert!(!app.sessions[0].working());
    assert_eq!(app.turn_preview(&app.sessions[0]).label, "Background");
    let cmds = app.commands();
    assert!(!cmds.iter().any(|(_, c)| matches!(c, Command::Notify(_))));
    for (req, cmd) in cmds {
        if let Command::Resume(key) = cmd {
            app.apply(Event::Completed(
                req,
                Ok(Reply::Resumed(
                    Summary {
                        key,
                        title: "Main session".into(),
                        updated_at: Some(1200),
                        working: false,
                        parent_id: None,
                        options: Options::default(),
                    },
                    Box::new(caelum_protocol::SessionHistoryPage {
                        data: Vec::new(),
                        next_cursor: None,
                        is_working: Some(false),
                        model: None,
                        effort: None,
                        agent: None,
                    }),
                )),
            ));
        }
    }
    for (req, cmd) in app.commands() {
        if matches!(cmd, Command::Inbox(_)) {
            app.apply(Event::Completed(req, Ok(Reply::Inbox(Vec::new()))));
        }
    }
    assert!(!app.will_queue(0));
    assert!(app.sessions[0].can_send());

    assert!(app.send(0, "Quick unrelated question".into()));
    let cmds = app.commands();
    let send_req = cmds
        .iter()
        .find_map(|(id, c)| match c {
            Command::Send(k, text, ..)
                if k.id == "ses_main" && text == "Quick unrelated question" =>
            {
                Some(*id)
            }
            _ => None,
        })
        .expect("expected immediate Send");
    app.apply(Event::Completed(send_req, Ok(Reply::Done)));

    app.apply(event(
        "ses_main",
        "session.execution.succeeded",
        json!({"_created": 1500}),
    ));
    let cmds = app.commands();
    assert!(!cmds.iter().any(|(_, c)| matches!(c, Command::Notify(_))));

    let orch = app.peek_subagent(0, "opencode-tool-orch").unwrap();
    app.sessions[orch].conversation.set_working(true);
    let _ = app.commands();
    app.apply(event(
        "ses_orch",
        "session.execution.succeeded",
        json!({"_created": 2000}),
    ));
    let cmds = app.commands();
    assert!(!cmds.iter().any(|(_, c)| matches!(c, Command::Notify(_))));

    app.apply(event(
        "ses_main",
        "session.synthetic",
        json!({
            "id": "msg_done",
            "type": "synthetic",
            "time": {"created": 2150},
            "metadata": {
                "source": "subagent",
                "childID": "ses_orch",
                "agent": "orchestrator",
                "state": "completed"
            },
            "text": "<subagent sessionID=\"ses_orch\" state=\"completed\" description=\"Build calculator\">\nDone.\n</subagent>"
        }),
    ));
    app.apply(event(
        "ses_main",
        "session.text.delta",
        json!({"assistantMessageID": "answer_final", "delta": "Build complete.", "_created": 2180}),
    ));
    app.apply(event(
        "ses_main",
        "session.execution.succeeded",
        json!({"_created": 2200}),
    ));
    let cmds = app.commands();
    assert_eq!(
        cmds.iter()
            .filter(|(_, c)| matches!(c, Command::Notify(_)))
            .count(),
        1
    );
}

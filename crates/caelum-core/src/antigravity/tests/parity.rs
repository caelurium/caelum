use super::Fixture;
use crate::application::{
    subagents::{self, Subagent},
    Command, Event, Options, Provider, Reply, Scope, SessionKey, Summary, Workspace,
};
use caelum_protocol::AntigravityEvent;
use serde_json::{json, Value};
use std::time::Duration;

fn scope() -> Scope {
    Scope {
        project: "/project".into(),
        provider: Provider::Antigravity,
    }
}

fn update(id: &str, params: Value) -> Event {
    Event::Antigravity(AntigravityEvent {
        project_path: scope().project,
        session_id: Some(id.into()),
        method: params["sessionUpdate"].as_str().unwrap().into(),
        params,
    })
}

fn session() -> Workspace {
    let mut app = Workspace::default();
    let i = app.new_session(scope());
    app.sessions[i].remote_id = Some("parent".into());
    app.commands();
    app
}

#[test]
fn delayed_commands_and_skill_aliases_follow_the_checkout_without_leaking_probes() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    let delayed = fixture.root.join("delayed");
    std::fs::create_dir(&delayed).unwrap();
    provider.choices(&fixture.project).unwrap();
    let commands = provider.commands(&delayed).unwrap();
    assert!(commands.iter().any(|c| c.name == "review-delayed"));
    assert!(!commands.iter().any(|c| c.name == "review-project"));
    for (project, name) in [
        (&fixture.project, "review-project"),
        (&delayed, "review-delayed"),
    ] {
        let skills = provider.skills(project).unwrap();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].id, name);
        assert_eq!(skills[0].description, "Review the checkout");
        assert!(provider.list_sessions(project).unwrap().sessions.is_empty());
    }
}

#[test]
fn compact_uses_advertised_session_commands_and_normal_turn_admission() {
    let mut app = session();
    assert!(!app.supports_compaction(0));
    assert!(!app.compact_session(0));
    app.apply(update("parent", json!({"sessionUpdate":"available_commands_update",
        "availableCommands":[{"name":"/compact"}, {"name":"compact"}, {"name":" "}, {"name":"not valid"}]})));
    assert_eq!(app.commands_for(0).count(), 0);
    assert!(!app.supports_compaction(0));
    assert!(!app.send(0, "/compact".into()));
    app.sessions[0].conversation.history(
        Provider::Antigravity,
        &[
            json!({"id":"acp-user-1","type":"user","text":"Explain the router."}),
            json!({"id":"acp-assistant-2","type":"assistant","text":"It routes requests."}),
        ],
        false,
    );
    assert_eq!(app.commands_for(0).count(), 1);
    assert!(app.supports_compaction(0));
    app.sessions[0].draft = "Continue the review".into();
    assert!(app.compact_session(0));
    assert_eq!(app.sessions[0].draft, "Continue the review");
    let request = app
        .commands()
        .into_iter()
        .find_map(|(id, cmd)| match cmd {
            Command::Send(key, text, ..) if key.id == "parent" && text == "/compact" => Some(id),
            _ => None,
        })
        .unwrap();
    app.apply(Event::Completed(request, Ok(Reply::Sent(None))));
    assert!(app.sessions[0].error.is_none());
    app.refresh(0);
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Resume(_))));
    app.apply(update(
        "parent",
        json!({"sessionUpdate":"available_commands_update","availableCommands":[]}),
    ));
    assert!(!app.supports_compaction(0));
    assert!(!app.send(0, "/compact".into()));
}

#[test]
fn skill_submission_uses_leading_slashes_once_and_new_session_options_survive() {
    let mut app = Workspace::default();
    app.new_session(scope());
    app.load_skills(scope());
    let (request, _) = app
        .commands()
        .into_iter()
        .find(|(_, cmd)| matches!(cmd, Command::Skills(s) if *s == scope()))
        .unwrap();
    let skills = ["review", "docs"].map(|id| crate::opencode::Skill {
        id: id.into(),
        name: id.into(),
        description: String::new(),
    });
    app.apply(Event::Completed(request, Ok(Reply::Skills(skills.into()))));
    assert!(app.send(0, "café $unknown $review $docs $review".into()));
    let (request, _) = app
        .commands()
        .into_iter()
        .find(|(_, cmd)| matches!(cmd, Command::Start(..)))
        .unwrap();
    let options = Options {
        agent: Some("plan".into()),
        model: Some("gemini".into()),
        ..Default::default()
    };
    app.apply(Event::Completed(
        request,
        Ok(Reply::Session(Summary {
            key: SessionKey {
                scope: scope(),
                id: "s".into(),
            },
            title: String::new(),
            updated_at: None,
            working: false,
            parent_id: None,
            options: options.clone(),
        })),
    ));
    assert_eq!(app.sessions[0].options, options);
    assert!(app.commands().iter().any(|(_, cmd)| matches!(cmd, Command::Send(_, text, ..) if text == "/review /docs café $unknown")));
}

#[test]
fn mode_and_effort_changes_do_not_overwrite_dirty_composer_choices() {
    let mut app = session();
    let mode = |id| {
        update(
            "parent",
            json!({"sessionUpdate":"current_mode_update","currentModeId":id}),
        )
    };
    app.apply(mode("auto"));
    app.apply(update("parent", json!({"sessionUpdate":"config_option_update",
        "configOptions":[{"id":"model","currentValue":"gemini"}, {"id":"thought_level","currentValue":"low"}]})));
    let options = &app.sessions[0].options;
    assert_eq!(options.agent.as_deref(), Some("auto"));
    assert_eq!(options.model.as_deref(), Some("gemini"));
    assert_eq!(options.effort.as_deref(), Some("low"));
    app.sessions[0].options.agent = Some("plan".into());
    app.options_changed(0);
    app.apply(mode("default"));
    assert_eq!(app.sessions[0].options.agent.as_deref(), Some("plan"));
}

#[test]
fn linked_child_history_survives_replay_without_swallowing_live_updates() {
    let fixture = Fixture::new();
    let project = &fixture.project;
    let provider = fixture.provider();
    let parent = provider
        .start_session_with_options(project, None, None, None)
        .unwrap()
        .session
        .id;
    let events = provider.subscribe();
    provider
        .send_prompt_with_options(project, &parent, "linked-launch", None, None, None)
        .unwrap();
    let mut live = crate::application::Conversation::default();
    loop {
        let event = events.recv_timeout(Duration::from_secs(5)).unwrap();
        live.apply(Provider::Antigravity, &event.method, &event.params);
        if event.method == "antigravity/turnCompleted" {
            break;
        }
    }
    provider.shutdown();

    let provider = fixture.provider();
    let history = provider.session_history(project, &parent).unwrap();
    let mut replay = crate::application::Conversation::default();
    replay.history(Provider::Antigravity, &history.data, false);
    let child = format!("child-{parent}");
    for conversation in [live, replay] {
        let (entry, task) = subagents::all(&conversation.entries).next().unwrap();
        assert_eq!(entry.status(), "completed");
        assert_eq!(entry.output, "Three attempts.");
        assert_eq!(task.session_id.as_ref(), Some(&child));
        assert_eq!(task.description, "Check retries");
        assert_eq!(task.prompt, "Trace retries");
    }
    let events = provider.subscribe();
    let history = provider.session_history(project, &child).unwrap();
    assert_eq!(history.data.len(), 2);
    assert_eq!(history.data[1]["text"], "Three attempts.");
    let mut methods = Vec::new();
    loop {
        let event = events.recv_timeout(Duration::from_secs(5)).unwrap();
        if event.session_id.as_ref() != Some(&child) {
            continue;
        }
        let finished = event.method == "usage_update";
        methods.push(event.method);
        if finished {
            break;
        }
    }
    assert_eq!(methods, ["available_commands_update", "usage_update"]);
}

#[test]
fn partial_launch_updates_preserve_role_prompt_and_report_and_only_link_structured_ids() {
    let mut app = session();
    app.apply(update(
        "parent",
        json!({"sessionUpdate":"tool_call", "toolCallId":"launch",
        "name":"invoke_subagent", "args":{"TypeName":"self","Role":"Inspect the router"},
        "rawInput":{"Prompt":"Trace the request","Model":"gemini"}}),
    ));
    let delta = |result| {
        update(
            "parent",
            json!({"sessionUpdate":"tool_call_update", "toolCallId":"launch", "rawOutput":result}),
        )
    };
    app.apply(delta(json!({"output":"sessionId: fake"})));
    for id in ["parent", "launch", "../invalid"] {
        app.apply(delta(json!({"sessionId":id})));
        assert_eq!(
            subagents::child_id(&app.sessions[0].conversation.entries[0]),
            None
        );
    }
    let entries = &app.sessions[0].conversation.entries;
    assert_eq!(subagents::running(entries), 1);
    assert_eq!(subagents::child_id(&entries[0]), None);
    assert_eq!(app.peek_subagent(0, "acp-tool-launch"), None);
    app.apply(delta(
        json!({"sessionId":"child","output":"Found the handler."}),
    ));
    app.apply(update(
        "parent",
        json!({"sessionUpdate":"tool_call_update","toolCallId":"launch","status":"completed"}),
    ));
    let entries = &app.sessions[0].conversation.entries;
    assert_eq!(subagents::running(entries), 0);
    assert_eq!(subagents::count(entries), 1);
    let task = Subagent::from_entry(&entries[0]).unwrap();
    assert_eq!(task.agent, "self");
    assert_eq!(task.description, "Inspect the router");
    assert_eq!(task.prompt, "Trace the request");
    assert_eq!(task.model.as_deref(), Some("gemini"));
    assert_eq!(entries[0].output, "Found the handler.");
    let child = app.peek_subagent(0, "acp-tool-launch").unwrap();
    assert_eq!(app.selected, Some(0));
    assert_eq!(app.subagent_parent(child), Some(0));
    assert!(app.commands().iter().any(
        |(_, cmd)| matches!(cmd, Command::Resume(key) if key.scope == scope() && key.id == "child")
    ));
}

#[test]
fn replay_keeps_interleaved_tools_in_launch_order_and_accepts_late_output() {
    let updates = [
        json!({"sessionUpdate":"tool_call","toolCallId":"plan","name":"run_command",
            "rawInput":{"CommandLine":"cargo check"}}),
        json!({"sessionUpdate":"agent_message_chunk","text":"checking"}),
        json!({"sessionUpdate":"tool_call","toolCallId":"read","name":"read_file",
            "rawInput":"{\"Path\":\"/project/lib.rs\"}"}),
        json!({"sessionUpdate":"plan","entries":[{"content":"Check the result","status":"pending"}]}),
        json!({"sessionUpdate":"tool_call_update","toolCallId":"read","status":"completed",
            "rawOutput":"1: fn main() {}"}),
        json!({"sessionUpdate":"tool_call_update","toolCallId":"plan",
            "rawOutput":{"output":"Created At: 10\nCommand output:\nok"}}),
        json!({"sessionUpdate":"tool_call_update","toolCallId":"plan",
            "status":"completed","rawOutput":{"exitCode":0}}),
    ];
    let page = crate::antigravity::protocol::history_from_updates(
        &updates,
        "parent",
        &Default::default(),
        Some("/project".as_ref()),
    );
    assert_eq!(page.data.len(), 4);
    assert_eq!(page.data[0]["output"], "ok");
    assert_eq!(page.data[0]["metadata"]["exitCode"], 0);
    assert_eq!(page.data[1]["text"], "checking");
    assert_eq!(page.data[2]["output"], "fn main() {}");
    assert_eq!(page.data[3]["id"], "acp-plan");

    let mut conversation = crate::application::Conversation::default();
    conversation.history(Provider::Antigravity, &page.data, false);
    conversation.apply(
        Provider::Antigravity,
        "tool_call_update",
        &json!({"toolCallId":"plan","rawOutput":{"output":"late"}}),
    );
    let entry = &conversation.entries[0];
    assert_eq!(entry.output, "late");
    assert!(entry.complete());
    assert_eq!(entry.metadata["exitCode"], 0);
    assert!(entry.input.contains("cargo check"));
}

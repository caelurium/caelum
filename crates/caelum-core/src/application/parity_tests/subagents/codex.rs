use super::*;
use crate::application::subagents::{child_id, count, running};
use serde_json::Value;

const CHILD: &str = "019957f1-7066-7194-a819-c7ce81bb04f3";
const PROMPT: &str = "Trace the café handler\nReport the first caller.";

fn spawn(id: &str, child: &str) -> Value {
    json!({
        "type":"collabAgentToolCall", "id":id, "tool":"spawnAgent", "status":"completed",
        "senderThreadId":"session-1", "receiverThreadIds":[child],
        "agentsStates":{(child):{"status":"pendingInit","message":null}},
        "prompt":PROMPT, "model":"requested-model"
    })
}

fn activity(kind: &str) -> Value {
    json!({
        "type":"subAgentActivity","id":format!("activity-{kind}"),"kind":kind,
        "agentThreadId":CHILD,"agentPath":"/root/scout",
        "model":if kind == "started" { Some("resolved-model") } else { None }
    })
}

fn item(c: &mut Conversation, at: u64, item: Value) {
    c.apply(
        Provider::Codex,
        "item/completed",
        &json!({
            "turnId":"turn", "item":item, "completedAtMs":at
        }),
    );
}

#[test]
fn launch_receipt_and_activity_enrich_one_background_task_in_either_order() {
    for activity_first in [false, true] {
        let mut c = Conversation::default();
        let mut start = spawn("launch", CHILD);
        start["receiverThreadIds"] = json!([]);
        start["agentsStates"] = json!({});
        start["status"] = "inProgress".into();
        c.apply(
            Provider::Codex,
            "item/started",
            &json!({
                "turnId":"turn", "item":start, "startedAtMs":1000
            }),
        );
        assert_eq!(child_id(&c.entries[0]), None);
        if activity_first {
            item(&mut c, 1050, activity("started"));
        }
        let mut receipt = spawn("launch", CHILD);
        receipt["prompt"] = Value::Null;
        item(&mut c, 1100, receipt);
        c.apply(
            Provider::Codex,
            "turn/completed",
            &json!({"turn":{"id":"turn","status":"completed"}}),
        );
        if !activity_first {
            item(&mut c, 1150, activity("started"));
        }
        item(
            &mut c,
            1200,
            json!({
                "id":"input","type":"collabAgentToolCall","tool":"sendInput","status":"completed",
                "senderThreadId":"session-1","receiverThreadIds":[CHILD],"prompt":"Check the caller too.",
                "agentsStates":{(CHILD):{"status":"running","message":null}}
            }),
        );
        item(&mut c, 1300, activity("interacted"));
        assert!(!c.working());
        assert_eq!(c.entries.len(), 1);
        let entry = &c.entries[0];
        assert_eq!(entry.id, "codex-launch");
        assert_eq!(entry.kind(), EntryKind::Tool);
        assert!(entry.background() && !entry.complete());
        assert!(entry.metadata["ended"].is_null());
        assert_eq!(entry.started_at, Some(1000));
        assert_eq!(entry.metadata["turnId"], "turn");
        let task = Subagent::from_entry(entry).unwrap();
        assert_eq!(task.session_id.as_deref(), Some(CHILD));
        assert_eq!(task.agent, "scout");
        assert_eq!(task.description, "Trace the café handler");
        assert_eq!(task.prompt, PROMPT);
        assert_eq!(task.model.as_deref(), Some("resolved-model"));

        item(&mut c, 2500, activity("completed"));
        assert_eq!(running(&c.entries), 0);
        assert_eq!(c.entries[0].metadata["ended"], 2500);
        item(
            &mut c,
            2600,
            json!({
                "id":"wait","type":"collabAgentToolCall","tool":"wait","status":"completed",
                "receiverThreadIds":[CHILD],"agentsStates":{(CHILD):{"status":"completed","message":"Found it."}}
            }),
        );
        item(
            &mut c,
            2700,
            json!({
                "id":"close","type":"collabAgentToolCall","tool":"closeAgent","status":"completed",
                "receiverThreadIds":[CHILD],"agentsStates":{(CHILD):{"status":"shutdown"}}
            }),
        );
        item(&mut c, 2800, activity("interrupted"));
        c.history(
            Provider::Codex,
            &[json!({"id":"turn","items":[spawn("launch", CHILD), activity("started")]})],
            false,
        );
        assert_eq!(c.entries.len(), 1);
        assert_eq!(c.entries[0].status(), "completed");
        assert_eq!(c.entries[0].output, "Found it.");
    }
}

#[test]
fn partial_wait_and_paged_history_reconcile_each_receiver_independently() {
    let mut c = Conversation::default();
    let launches = json!({"id":"first","startedAt":10,"status":"completed","items":[
        spawn("a", CHILD), spawn("b", "thread-b"), spawn("c", "thread-c")
    ]});
    let wait = json!({
        "id":"wait","type":"collabAgentToolCall","tool":"wait","status":"completed",
        "senderThreadId":"session-1","receiverThreadIds":[CHILD,"thread-b","thread-c"],
        "agentsStates":{(CHILD):{"status":"completed","message":"Done."},
            "thread-b":{"status":"errored","message":"No permission"}}
    });
    let results = json!({"id":"next","status":"completed","completedAt":13,"items":[wait,activity("completed")]});
    c.history(Provider::Codex, std::slice::from_ref(&results), false);
    assert_eq!(count(&c.entries), 2);
    assert_ne!(c.entries[0].id, c.entries[1].id);
    c.history(Provider::Codex, std::slice::from_ref(&launches), true);
    c.history(Provider::Codex, &[launches, results], false);
    assert_eq!(c.entries.len(), 3);
    assert_eq!(c.entries[0].started_at, Some(10_000));
    assert_eq!(presentation::entry_duration(&c.entries[0]), Some(3000));
    assert_eq!(c.entries[0].id, "codex-a");
    assert_eq!(c.entries[0].output, "Done.");
    assert_eq!(c.entries[1].error, "No permission");
    assert_eq!(
        presentation::entry_outcome(&c.entries[1]),
        presentation::Outcome::Failure
    );
    assert_eq!(running(&c.entries), 1);
    assert_eq!(child_id(&c.entries[2]), Some("thread-c"));
    c.apply(
        Provider::Codex,
        "turn/completed",
        &json!({"turn":{"id":"last","items":[{
            "id":"close","type":"collabAgentToolCall","tool":"closeAgent","status":"completed",
            "receiverThreadIds":["thread-c"],"agentsStates":{}
        }]}}),
    );
    assert_eq!(c.entries[2].status(), "cancelled");
    assert_eq!(running(&c.entries), 0);
}

#[test]
fn a_wait_does_not_end_unreported_workers_or_replay_an_old_result_over_a_followup() {
    let mut c = Conversation::default();
    item(&mut c, 1000, spawn("launch", CHILD));
    let mut wait = json!({
        "id":"wait","type":"collabAgentToolCall","tool":"wait","status":"completed",
        "receiverThreadIds":[CHILD,CHILD,"thread-b"],"agentsStates":{}
    });
    item(&mut c, 1500, wait.clone());
    assert_eq!(running(&c.entries), 1);
    wait["agentsStates"][CHILD] = json!({"status":"completed","message":"First."});
    item(&mut c, 2000, wait.clone());
    assert_eq!(c.entries[0].output, "First.");
    item(&mut c, 2500, activity("interacted"));
    item(&mut c, 2000, wait);
    assert_eq!(c.entries.len(), 1);
    assert_eq!(running(&c.entries), 1);
    assert!(c.entries[0].output.is_empty());
    item(
        &mut c,
        3000,
        json!({
            "id":"second","type":"collabAgentToolCall","tool":"wait","status":"completed",
            "receiverThreadIds":[CHILD],"agentsStates":{(CHILD):{"status":"completed","message":"Second."}}
        }),
    );
    item(&mut c, 2500, activity("interacted"));
    assert_eq!(running(&c.entries), 0);
    assert_eq!(c.entries[0].output, "Second.");
}

#[test]
fn stale_launch_snapshots_and_sparse_receipts_keep_the_live_worker_linked() {
    let mut c = Conversation::default();
    item(&mut c, 1000, spawn("launch", CHILD));
    item(
        &mut c,
        1200,
        json!({
            "id":"launch","type":"collabAgentToolCall","tool":"spawnAgent","status":"completed",
            "receiverThreadIds":[], "agentsStates":{}
        }),
    );
    assert_eq!(child_id(&c.entries[0]), Some(CHILD));
    assert_eq!(running(&c.entries), 1);
    item(&mut c, 1300, activity("completed"));
    c.history(Provider::Codex, &[json!({
        "id":"turn","status":"completed","items":[spawn("item-1", "thread-b"),spawn("item-2", CHILD)]
    })], false);
    assert_eq!(c.entries.len(), 2);
    assert_eq!(child_id(&c.entries[0]), Some("thread-b"));
    assert_eq!(child_id(&c.entries[1]), Some(CHILD));
    assert!(!c.entries[0].complete());
    assert!(c.entries[1].complete());
}

#[test]
fn lifecycle_only_threads_and_spawns_without_receivers_have_safe_links() {
    let mut c = Conversation::default();
    item(&mut c, 1000, activity("started"));
    assert_eq!(child_id(&c.entries[0]), Some(CHILD));
    assert_eq!(running(&c.entries), 1);
    item(&mut c, 1200, activity("interrupted"));
    assert_eq!(c.entries.len(), 1);
    assert_eq!(
        presentation::entry_outcome(&c.entries[0]),
        presentation::Outcome::Interrupted
    );
    item(
        &mut c,
        1300,
        json!({
            "id":"failed","type":"collabAgentToolCall","tool":"spawnAgent","status":"failed",
            "receiverThreadIds":[],"agentsStates":{},"error":{"message":"Worker limit"}
        }),
    );
    assert_eq!(c.entries[1].error, "Worker limit");
    assert_eq!(child_id(&c.entries[1]), None);
    assert_eq!(running(&c.entries), 0);
    item(
        &mut c,
        1500,
        json!({
            "id":"fallback","type":"collabAgentToolCall","tool":"spawnAgent","status":"completed",
            "agentsStates":{"worker_7":{"status":"running"}}
        }),
    );
    assert_eq!(child_id(&c.entries[2]), Some("worker_7"));
    let mut app = workspace();
    for child in ["", " ", "a b", "a/b", "../other", "a?b", "a\n", "session-1"] {
        item(
            &mut app.sessions[1].conversation,
            1000,
            spawn("unsafe", child),
        );
        assert!(app.peek_subagent(1, "codex-unsafe").is_none());
        assert!(!app.stop_subagent(1, "codex-unsafe"));
    }
    assert_eq!(app.sessions.len(), 2);
}

fn event(thread: &str, method: &str, mut params: Value) -> Event {
    params["threadId"] = thread.into();
    Event::Codex(caelum_protocol::CodexEvent {
        project_path: "/project".into(),
        method: method.into(),
        params,
        request_id: None,
    })
}

#[test]
fn child_turn_results_are_scoped_even_when_the_child_was_never_opened() {
    let mut app = workspace();
    app.window_background = true;
    app.sessions[0]
        .conversation
        .history(Provider::OpenCode, &[launch("oc", 1000)], false);
    app.apply(event(
        "session-1",
        "turn/started",
        json!({"turn":{"id":"t"}}),
    ));
    item(
        &mut app.sessions[1].conversation,
        1100,
        spawn("codex", "ses_child"),
    );
    app.apply(event(
        "session-1",
        "turn/completed",
        json!({"turn":{"id":"t","status":"completed"}}),
    ));
    assert!(!app.sessions[1].working());
    assert_eq!(app.turn_preview(&app.sessions[1]).label, "Background");
    assert_eq!(
        app.session_bucket(&FeedSession::Local(1)),
        SessionBucket::Running
    );
    assert!(!app
        .commands()
        .iter()
        .any(|(_, cmd)| matches!(cmd, Command::Notify(_))));
    let mut other = event(
        "ses_child",
        "turn/completed",
        json!({"_created":1400,"turn":{"status":"interrupted"}}),
    );
    if let Event::Codex(event) = &mut other {
        event.project_path = "/other".into();
    }
    app.apply(other);
    app.apply(event(
        "ses_child",
        "turn/completed",
        json!({"_created":1000,"turn":{"status":"completed"}}),
    ));
    assert_eq!(running(&app.sessions[1].conversation.entries), 1);
    app.apply(event(
        "ses_child",
        "turn/completed",
        json!({"_created":1500,"turn":{
            "id":"child-turn","status":"failed","error":{"message":"Child failed"}
        }}),
    ));
    assert_eq!(
        app.sessions[1].conversation.entries[0].error,
        "Child failed"
    );
    assert_eq!(running(&app.sessions[1].conversation.entries), 0);
    assert_eq!(running(&app.sessions[0].conversation.entries), 1);
    app.apply(opencode(
        "session.execution.succeeded",
        json!({"sessionID":"ses_child","_created":2000}),
    ));
    assert_eq!(
        app.sessions[0].conversation.entries[0].status(),
        "completed"
    );
    assert_eq!(app.sessions.len(), 2);
}

#[test]
fn peeking_resumes_once_and_stopping_tracks_the_child_without_navigating() {
    let mut app = workspace();
    app.select(1);
    app.sessions[0].remote_id = Some(CHILD.into());
    app.sessions[1].draft = "Parent draft".into();
    item(
        &mut app.sessions[1].conversation,
        1000,
        spawn("task", CHILD),
    );
    let child = app.peek_subagent(1, "codex-task").unwrap();
    assert_ne!(child, 0);
    assert_eq!(app.peek_subagent(1, "codex-task"), Some(child));
    assert_eq!(app.selected, Some(1));
    let key = app.sessions[child].key().unwrap();
    assert_eq!(key.scope, app.sessions[1].scope);
    assert_eq!(key.id, CHILD);
    assert!(!app.sessions[child].can_open_tab());
    assert_eq!(app.subagent_parent(child), Some(1));
    assert_eq!(
        app.commands()
            .iter()
            .filter(|(_, cmd)| matches!(cmd, Command::Resume(k) if k == &key))
            .count(),
        1
    );
    app.apply(event(
        CHILD,
        "item/agentMessage/delta",
        json!({"itemId":"reply","delta":"Reading."}),
    ));
    assert_eq!(app.sessions[child].conversation.entries[0].text, "Reading.");
    assert_eq!(app.stop_all_subagents(1), 1);
    assert!(!app.stop_subagent(1, "codex-task"));
    let request = app
        .commands()
        .into_iter()
        .find_map(|(id, cmd)| matches!(cmd, Command::Cancel(k) if k == key).then_some(id))
        .unwrap();
    app.apply(Event::Completed(request, Err("Interrupt failed".into())));
    assert_eq!(
        app.sessions[child].error.as_deref(),
        Some("Interrupt failed")
    );
    assert_eq!(app.selected, Some(1));
    assert!(app.stop_subagent(1, "codex-task"));
    app.apply(event(
        CHILD,
        "turn/completed",
        json!({"turn":{"status":"interrupted"}}),
    ));
    assert_eq!(
        app.sessions[1].conversation.entries[0].status(),
        "cancelled"
    );
    assert!(!app.stop_subagent(1, "codex-task"));
    assert_eq!(app.open_subagent(1, "codex-task"), Some(child));
    assert_eq!(app.selected_tab(), Some(FeedSession::Local(1)));
    assert_eq!(app.sessions[1].draft, "Parent draft");
}

#[test]
fn inspecting_a_child_recovers_a_missed_result_only_from_current_history() {
    for (end, expected) in [(1, "running"), (3, "completed")] {
        let mut app = workspace();
        item(
            &mut app.sessions[1].conversation,
            2000,
            spawn("task", CHILD),
        );
        app.peek_subagent(1, "codex-task").unwrap();
        let (request, key) = app
            .commands()
            .into_iter()
            .find_map(|(id, cmd)| match cmd {
                Command::Resume(key) => Some((id, key)),
                _ => None,
            })
            .unwrap();
        let summary = Summary {
            key,
            title: "Worker".into(),
            updated_at: None,
            working: false,
            parent_id: None,
            options: Options::default(),
        };
        app.apply(Event::Completed(request, Ok(Reply::Session(summary))));
        let request = app
            .commands()
            .into_iter()
            .find_map(|(id, cmd)| {
                matches!(cmd, Command::History(key,None) if key.id == CHILD).then_some(id)
            })
            .unwrap();
        let page = serde_json::from_value(json!({"isWorking":false,"data":[{
            "id":"child-turn","status":"completed","completedAt":end,"items":[
                {"type":"agentMessage","id":"message","text":"Recovered."}
            ]
        }]}))
        .unwrap();
        app.apply(Event::Completed(request, Ok(Reply::History(page))));
        let task = &app.sessions[1].conversation.entries[0];
        assert_eq!(task.status(), expected);
        assert_eq!(task.output, if end == 3 { "Recovered." } else { "" });
    }
}

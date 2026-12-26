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

fn chat() -> Workspace {
    let mut app = Workspace::default();
    let root = app.new_session(Scope {
        project: "/project".into(),
        provider: Provider::Codex,
    });
    app.sessions[root].remote_id = Some("thread-a".into());
    app.sessions[root].unbound = true;
    app.open_tabs.push(FeedSession::Local(root));
    app
}

fn start_worker() -> Value {
    json!({"type":"subAgentActivity","id":"spawn","kind":"started",
        "agentThreadId":"thread-b","agentPath":"/root/edition"})
}

fn reply_to_root() -> Value {
    json!({"type":"subAgentActivity","id":"reply","kind":"interacted",
        "agentThreadId":"thread-a","agentPath":"/root"})
}

fn load(app: &mut Workspace, index: usize, item: Value) {
    app.refresh(index);
    let key = app.sessions[index].key().unwrap();
    let request = app
        .commands()
        .into_iter()
        .find_map(|(id, cmd)| matches!(cmd, Command::Resume(k) if k == key).then_some(id))
        .unwrap();
    let summary = Summary {
        key,
        title: app.sessions[index].title.clone(),
        updated_at: None,
        working: false,
        parent_id: None,
        options: Options::default(),
    };
    let page = serde_json::from_value(json!({
        "isWorking":false,"data":[{"id":"turn","status":"completed","items":[item]}]
    }))
    .unwrap();
    app.apply(Event::Completed(request, Ok(Reply::Resumed(summary, page))));
}

fn restore(snapshot: Snapshot) -> Workspace {
    let mut app = Workspace::default();
    app.enable_store("/unused-in-reducer-test".into());
    let (load, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(snapshot)))),
    ));
    app
}

fn assert_chat(app: &Workspace) {
    assert_eq!(
        app.general_sidebar_sessions("", false),
        [FeedSession::Local(0)]
    );
    assert!(app.sessions[0].origin.is_none());
    assert_eq!(app.subagent_parent(0), None);
    assert_eq!(app.tab_owner(0), Some(0));
    assert!(app.sessions[0].can_open_tab());
    assert_eq!(app.subagent_parent(1), Some(0));
    assert_eq!(app.tab_owner(1), Some(0));
    assert!(!app.sessions[1].can_open_tab());
    assert_eq!(app.snapshot().open_tabs, [FeedSession::Local(0)]);
}

#[test]
fn worker_replies_leave_the_parent_visible_before_and_after_preview() {
    for replay in [true, false] {
        let mut app = chat();
        let deliver = |app: &mut Workspace, index: usize, item: Value| {
            if replay {
                load(app, index, item);
            } else {
                let key = app.sessions[index].key().unwrap();
                app.apply(event(&key.id, "item/completed", json!({"item":item})));
            }
        };
        deliver(&mut app, 0, start_worker());
        let worker = app.peek_subagent(0, "codex-spawn").unwrap();
        deliver(&mut app, worker, reply_to_root());
        assert_chat(&app);
        assert_eq!(running(&app.sessions[worker].conversation.entries), 0);
        assert_eq!(app.peek_subagent(worker, "codex-reply"), None);
        assert_eq!(app.open_subagent(worker, "codex-reply"), None);
        assert!(!app.stop_subagent(worker, "codex-reply"));
        assert_chat(&app);
        assert_eq!(app.open_subagent(0, "codex-spawn"), Some(worker));
        assert_eq!(app.selected_tab(), Some(FeedSession::Local(0)));
        let mut restored = restore(app.snapshot());
        assert_chat(&restored);
        assert_eq!(restored.selected, Some(0));
        load(&mut restored, 0, start_worker());
        assert!(restored.sessions[0].can_send());
        assert_chat(&restored);
    }
}

fn reciprocal_origins() -> Snapshot {
    let mut app = chat();
    load(&mut app, 0, start_worker());
    app.peek_subagent(0, "codex-spawn").unwrap();
    let mut saved = app.snapshot();
    saved.sessions[0].origin = Some(caelum_protocol::SessionOrigin::Subagent {
        parent_remote_id: "thread-b".into(),
        entry_id: "codex-reply".into(),
    });
    saved
}

#[test]
fn restoring_reciprocal_codex_origins_recovers_the_chat() {
    let mut app = restore(reciprocal_origins());
    assert_chat(&app);
    load(&mut app, 0, start_worker());
    load(&mut app, 1, reply_to_root());
    assert_chat(&app);
    assert_chat(&restore(app.snapshot()));
}

#[test]
fn either_transcript_can_disprove_a_one_sided_reply_origin() {
    let mut saved = reciprocal_origins();
    saved.sessions[1].origin = None;
    saved.selected = None;
    for worker_first in [false, true] {
        let mut app = restore(saved.clone());
        if worker_first {
            load(&mut app, 1, reply_to_root());
            assert!(app.sessions[0].can_open_tab());
        }
        load(&mut app, 0, start_worker());
        assert_eq!(app.tab_owner(1), Some(0));
        assert_eq!(
            app.general_sidebar_sessions("", false),
            [FeedSession::Local(0)]
        );
    }
}

#[test]
fn ambiguous_cycles_stay_reachable_until_a_launch_identifies_the_worker() {
    let mut saved = reciprocal_origins();
    saved.sessions[0].unbound = false;
    saved.projects.push(caelum_protocol::ProjectInfo {
        name: "Project".into(),
        path: "/project".into(),
    });
    saved.selected = None;
    saved.open_tabs.clear();
    for live in [false, true] {
        let mut app = restore(saved.clone());
        assert!(app.sessions.iter().all(Session::can_open_tab));
        load(&mut app, 1, reply_to_root());
        assert_eq!(app.sidebar_sessions(None, "", false).len(), 2);
        assert_eq!(app.peek_subagent(1, "codex-reply"), None);
        if live {
            app.apply(event(
                "thread-a",
                "item/completed",
                json!({"item":start_worker()}),
            ));
        } else {
            load(&mut app, 0, start_worker());
        }
        let key = app.sessions[0].key().unwrap();
        app.discover_sessions(key.scope.clone());
        let list = app
            .commands()
            .into_iter()
            .find_map(|(id, cmd)| {
                matches!(cmd, Command::List(scope) if scope == key.scope).then_some(id)
            })
            .unwrap();
        app.apply(Event::Completed(
            list,
            Ok(Reply::Sessions(vec![Summary {
                key,
                title: "Chat".into(),
                updated_at: None,
                working: false,
                parent_id: Some("thread-b".into()),
                options: Options::default(),
            }])),
        ));
        assert_eq!(
            app.sidebar_sessions(None, "", false),
            [FeedSession::Local(0)]
        );
        assert_eq!(app.tab_owner(1), Some(0));
        let app = restore(app.snapshot());
        assert_eq!(app.tab_owner(1), Some(0));
        assert_eq!(
            app.sidebar_sessions(None, "", false),
            [FeedSession::Local(0)]
        );
    }
}

#[test]
fn messages_to_ancestors_and_peers_do_not_expand_the_stop_or_input_tree() {
    let mut app = chat();
    item(&mut app.sessions[0].conversation, 1000, start_worker());
    item(
        &mut app.sessions[0].conversation,
        1100,
        spawn("peer", "thread-c"),
    );
    let worker = app.peek_subagent(0, "codex-spawn").unwrap();
    let peer = app.peek_subagent(0, "codex-peer").unwrap();
    item(
        &mut app.sessions[worker].conversation,
        1200,
        spawn("nested", "thread-d"),
    );
    let nested = app.open_subagent(worker, "codex-nested").unwrap();
    assert_eq!(app.selected_tab(), Some(FeedSession::Local(0)));
    item(
        &mut app.sessions[nested].conversation,
        1300,
        reply_to_root(),
    );
    item(
        &mut app.sessions[worker].conversation,
        1400,
        json!({
            "type":"collabAgentToolCall","id":"message","tool":"sendMessage","status":"completed",
            "senderThreadId":"thread-b","receiverThreadIds":["thread-a","thread-c"]
        }),
    );
    for id in ["thread-a", "thread-c", "thread-d"] {
        app.questions.push(caelum_protocol::QuestionPrompt {
            provider: "codex".into(),
            project_path: "/project".into(),
            session_id: id.into(),
            request_id: format!("question-{id}"),
            title: "Choose".into(),
            fields: Vec::new(),
        });
    }
    assert_eq!(app.subagent_parent(peer), Some(0));
    assert_eq!(app.subagent_parent(nested), Some(worker));
    assert_eq!(app.subagent_input_count(nested), 0);
    assert_eq!(app.subagent_input_count(worker), 1);
    assert_eq!(app.subagent_input_count(0), 2);
    assert_eq!(app.stop_all_subagents(nested), 0);
    assert_eq!(app.stop_all_subagents(worker), 1);
    let cancelled: Vec<_> = app
        .commands()
        .into_iter()
        .filter_map(|(_, cmd)| match cmd {
            Command::Cancel(key) => Some(key.id),
            _ => None,
        })
        .collect();
    assert_eq!(cancelled, ["thread-d"]);
    assert_chat(&app);
}

#[test]
fn legacy_receivers_only_join_a_task_once_its_launch_is_known() {
    for action in [
        "sendInput",
        "sendMessage",
        "resumeAgent",
        "followupTask",
        "listAgents",
        "wait",
    ] {
        let mut c = Conversation::default();
        item(
            &mut c,
            3000,
            json!({
                "type":"collabAgentToolCall","id":"update","tool":action,"status":"completed",
                "senderThreadId":"thread-a","agentsStates":{(CHILD):{"status":"running"}}
            }),
        );
        assert_eq!(child_id(&c.entries[0]), None);
        assert_eq!(running(&c.entries), 0);
        item(&mut c, 1000, spawn("launch", CHILD));
        assert_eq!(c.entries.len(), 1);
        assert_eq!(c.entries[0].id, "codex-launch");
        assert_eq!(child_id(&c.entries[0]), Some(CHILD));
        assert_eq!(running(&c.entries), 1);
        item(&mut c, 4000, activity("completed"));
        assert_eq!(running(&c.entries), 0);
    }
}

#[test]
fn a_followup_before_its_launch_survives_a_stale_result_and_history_replay() {
    let mut c = Conversation::default();
    item(&mut c, 2000, activity("completed"));
    item(&mut c, 3000, activity("interacted"));
    assert_eq!(child_id(&c.entries[0]), None);
    assert_eq!(running(&c.entries), 0);
    item(&mut c, 1000, activity("started"));
    item(&mut c, 2000, activity("completed"));
    c.history(Provider::Codex, &[json!({
        "id":"turn","startedAt":1,"completedAt":2,"items":[activity("started"),activity("completed")]
    })], false);
    assert_eq!(c.entries.len(), 1);
    assert_eq!(c.entries[0].id, "codex-activity-started");
    assert_eq!(child_id(&c.entries[0]), Some(CHILD));
    assert_eq!(running(&c.entries), 1);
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

use super::*;
use serde_json::json;

fn output(conversation: &Conversation, id: &str) -> u64 {
    conversation
        .entries
        .iter()
        .find(|entry| entry.id == id)
        .unwrap()
        .metadata["outputDurationMs"]
        .as_u64()
        .unwrap()
}

#[test]
fn reconciling_idle_clears_retrying_before_the_next_turn() {
    let mut conversation = Conversation::default();
    conversation.apply(Provider::OpenCode, "session.retry.scheduled", &json!({}));
    assert!(conversation.working());
    assert!(conversation.retrying());

    conversation.set_working(false);
    assert!(!conversation.working());
    assert!(!conversation.retrying());
    conversation.optimistic("next".into(), "New prompt".into());
    assert!(conversation.working());
    assert!(!conversation.retrying());
    assert!(conversation.entries[0].optimistic());
}

#[test]
fn out_of_order_step_completion_cannot_borrow_another_steps_model() {
    let mut conversation = Conversation::default();
    let start = |conversation: &mut Conversation, id, model, at| {
        conversation.apply(
            Provider::OpenCode,
            "session.step.started",
            &json!({"assistantMessageID":id, "modelID":model, "_created":at}),
        );
    };
    let end = |conversation: &mut Conversation, id, at| {
        conversation.apply(
            Provider::OpenCode,
            "session.step.ended",
            &json!({"assistantMessageID":id, "_created":at,
                    "tokens":{"input":10, "output":4, "cache":{"read":2, "write":1}}}),
        );
    };

    start(&mut conversation, "first", "first-model", 100);
    start(&mut conversation, "second", "second-model", 200);
    end(&mut conversation, "first", 150);
    assert_eq!(conversation.used_tokens, Some(17));
    assert_eq!(conversation.usage_model, None);

    end(&mut conversation, "second", 250);
    assert_eq!(conversation.usage_model.as_deref(), Some("second-model"));
}

#[test]
fn live_duration_includes_submission_wait_thinking_tools_and_retries() {
    for provider in Provider::ALL {
        let mut conversation = Conversation::default();
        conversation.begin_turn(Some("build".into()), 1_000);
        conversation.optimistic("local-1".into(), "Build this".into());
        let events = match provider {
            Provider::OpenCode => vec![
                ("session.execution.started", json!({"_created":3_000})),
                (
                    "session.reasoning.started",
                    json!({"assistantMessageID":"thinking", "_created":4_000}),
                ),
                (
                    "session.tool.called",
                    json!({"id":"build", "name":"bash", "_created":10_000}),
                ),
                (
                    "session.tool.success",
                    json!({"id":"build", "_created":90_000}),
                ),
                ("session.retry.scheduled", json!({"_created":91_000})),
                ("session.execution.started", json!({"_created":100_000})),
                (
                    "session.text.started",
                    json!({"assistantMessageID":"answer", "_created":120_000}),
                ),
                (
                    "session.text.ended",
                    json!({"assistantMessageID":"answer", "text":"Built", "_created":129_000}),
                ),
                ("session.execution.succeeded", json!({"_created":130_000})),
            ],
            Provider::Codex => vec![
                (
                    "turn/started",
                    json!({"turn":{"id":"turn-1"}, "_created":3_000}),
                ),
                (
                    "item/started",
                    json!({"item":{"id":"thinking", "type":"reasoning"}, "_created":4_000}),
                ),
                (
                    "item/started",
                    json!({"item":{"id":"build", "type":"commandExecution"}, "_created":10_000}),
                ),
                (
                    "item/completed",
                    json!({"item":{"id":"build", "type":"commandExecution"}, "_created":90_000}),
                ),
                (
                    "turn/started",
                    json!({"turn":{"id":"turn-1"}, "_created":100_000}),
                ),
                (
                    "item/started",
                    json!({"item":{"id":"answer", "type":"agentMessage"}, "_created":120_000}),
                ),
                (
                    "item/completed",
                    json!({"item":{"id":"answer", "type":"agentMessage", "text":"Built"}, "_created":129_000}),
                ),
                (
                    "turn/completed",
                    json!({"turn":{"id":"turn-1"}, "_created":130_000}),
                ),
            ],
            Provider::Antigravity => vec![
                ("antigravity/turnStarted", json!({"_created": 3_000})),
                (
                    "agent_thought_chunk",
                    json!({"content": {"type": "text", "text": "Thinking"}}),
                ),
                (
                    "tool_call",
                    json!({"toolCallId": "build", "name": "bash", "status": "in_progress"}),
                ),
                (
                    "tool_call_update",
                    json!({"toolCallId": "build", "status": "completed"}),
                ),
                (
                    "agent_message_chunk",
                    json!({"content": {"type": "text", "text": "Built"}}),
                ),
                ("antigravity/turnCompleted", json!({"_created": 130_000})),
            ],
        };
        for (method, data) in events {
            conversation.apply(provider, method, &data);
        }
        let id = if provider == Provider::Antigravity {
            conversation
                .entries
                .iter()
                .rev()
                .find(|entry| entry.kind() == EntryKind::Assistant)
                .map(|entry| entry.id.clone())
                .unwrap()
        } else {
            format!("{}-answer", provider.as_str())
        };
        assert_eq!(output(&conversation, &id), 129_000, "{provider:?}");
        conversation.settle_at(900_000);
        assert_eq!(output(&conversation, &id), 129_000, "duplicate settlement");

        conversation.begin_turn(Some("plan".into()), 200_000);
        conversation.optimistic("local-2".into(), "Next task".into());
        conversation.provider_started_with_agent(Some("plan".into()), 202_000);
        conversation.delta("next-answer".into(), EntryKind::Assistant, "Next", false);
        conversation.settle_at(209_000);
        assert_eq!(output(&conversation, "next-answer"), 9_000);
        assert_eq!(output(&conversation, &id), 129_000);
    }
}

fn history() -> Vec<Value> {
    vec![
        json!({"id":"prompt", "type":"user", "text":"Build this", "time":{"created":1_000}}),
        json!({"id":"work", "type":"assistant", "agent":"build", "time":{"created":3_000,"completed":119_000}, "finish":"tool-calls", "content":[
            {"type":"reasoning", "text":"Inspecting the project"},
            {"type":"text", "text":"I will build and check it"},
            {"id":"build-tool", "type":"tool", "name":"bash", "state":{"status":"completed", "time":{"start":10_000,"end":118_000}, "content":[{"type":"text","text":"Build complete"}]}}
        ]}),
        json!({"id":"answer", "type":"assistant", "agent":"build", "time":{"created":120_000,"completed":129_000}, "finish":"stop", "content":[
            {"type":"text", "text":"Built successfully"},
            {"type":"text", "text":"All done"}
        ]}),
        json!({"id":"idle", "type":"idle", "outcome":"succeeded", "time":{"created":130_000}}),
    ]
}

#[test]
fn restored_duration_spans_every_step_and_ends_at_execution_completion() {
    let mut conversation = Conversation::default();
    let mut messages = history();
    messages.extend([
        json!({"id":"next-prompt", "type":"user", "text":"Next task", "time":{"created":200_000}}),
        json!({"id":"next-answer", "type":"assistant", "agent":"plan", "time":{"created":205_000,"completed":208_000}, "content":[{"type":"text","text":"Next"}]}),
        json!({"id":"next-idle", "type":"idle", "outcome":"succeeded", "time":{"created":209_000}}),
    ]);
    conversation.history(Provider::OpenCode, &messages, false);
    assert_eq!(output(&conversation, "opencode-work"), 118_000);
    assert_eq!(output(&conversation, "opencode-answer"), 128_000);
    assert_eq!(output(&conversation, "opencode-answer-text-1"), 129_000);
    assert_eq!(output(&conversation, "opencode-next-answer"), 9_000);
    let tool = conversation
        .entries
        .iter()
        .find(|entry| entry.id == "opencode-tool-build-tool")
        .unwrap();
    assert_eq!(tool.started_at, Some(10_000));
    assert_eq!(tool.metadata["ended"], 118_000);

    conversation.history(Provider::OpenCode, &[json!({
        "id":"orphan", "type":"assistant", "agent":"build", "time":{"created":300_000,"completed":301_000}, "content":[{"type":"text","text":"No prompt loaded"}]
    })], false);
    assert!(conversation.entries.last().unwrap().metadata["outputDurationMs"].is_null());
}

#[test]
fn earlier_history_fills_missing_prompt_timing_and_late_snapshots_cannot_shorten_it() {
    let mut conversation = Conversation::default();
    let messages = history();
    conversation.history(Provider::OpenCode, &messages[2..], false);
    assert!(conversation
        .entries
        .iter()
        .all(|entry| entry.metadata["outputDurationMs"].is_null()));
    conversation.history(Provider::OpenCode, &messages[..3], true);
    assert_eq!(output(&conversation, "opencode-answer-text-1"), 129_000);

    let mut stale = messages[2].clone();
    stale["time"].as_object_mut().unwrap().remove("completed");
    stale.as_object_mut().unwrap().remove("finish");
    stale["content"] = json!([{"type":"text", "text":"Built"}]);
    conversation.history(Provider::OpenCode, &[stale], false);
    assert_eq!(output(&conversation, "opencode-answer-text-1"), 129_000);
    conversation.history(Provider::OpenCode, &messages, false);
    assert_eq!(output(&conversation, "opencode-answer-text-1"), 129_000);
}

#[test]
fn refresh_preserves_the_original_live_submission_and_completion_times() {
    let mut conversation = Conversation::default();
    conversation.begin_turn(Some("build".into()), 500);
    conversation.optimistic("local".into(), "Build this".into());
    conversation.apply(
        Provider::OpenCode,
        "session.execution.started",
        &json!({"_created":3_000}),
    );
    conversation.apply(
        Provider::OpenCode,
        "session.text.ended",
        &json!({"assistantMessageID":"answer", "ordinal":1,"text":"All done", "_created":129_000}),
    );
    conversation.apply(
        Provider::OpenCode,
        "session.execution.succeeded",
        &json!({"_created":131_000}),
    );
    assert_eq!(output(&conversation, "opencode-answer-text-1"), 130_500);
    conversation.history(Provider::OpenCode, &history(), false);
    assert_eq!(output(&conversation, "opencode-answer-text-1"), 130_500);
    assert_eq!(
        conversation
            .entries
            .iter()
            .filter(|entry| entry.kind() == EntryKind::User)
            .count(),
        1
    );
}

#[test]
fn steering_does_not_restart_the_original_prompt_timer_after_reopening() {
    let mut conversation = Conversation::default();
    let mut messages = history();
    messages.insert(2, json!({"id":"steering", "type":"user", "text":"Also check lint", "time":{"created":119_500}}));
    conversation.history(Provider::OpenCode, &messages, false);
    assert_eq!(output(&conversation, "opencode-answer-text-1"), 129_000);

    let mut paged = Conversation::default();
    paged.history(Provider::OpenCode, &messages[1..], false);
    assert!(paged
        .entries
        .iter()
        .all(|entry| entry.metadata["outputDurationMs"].is_null()));
    paged.history(Provider::OpenCode, &messages[..1], true);
    assert_eq!(output(&paged, "opencode-answer-text-1"), 129_000);
}

#[test]
fn antigravity_live_user_chunks_form_one_row_before_and_after_replay() {
    for optimistic in [false, true] {
        let mut conversation = Conversation::default();
        if optimistic {
            conversation.optimistic("local".into(), "Hello world".into());
        }
        for text in ["Hello ", "world"] {
            conversation.apply(
                Provider::Antigravity,
                "user_message_chunk",
                &json!({"content":{"type":"text","text":text}}),
            );
        }
        assert_eq!(conversation.entries.len(), 1);
        assert_eq!(conversation.entries[0].text, "Hello world");
        conversation.settle();
        assert!(conversation.entries[0].complete());
        conversation.history(
            Provider::Antigravity,
            &[json!({"id":"acp-user-1","type":"user","text":"Hello world"})],
            false,
        );
        assert_eq!(conversation.entries.len(), 1);
        assert_eq!(conversation.entries[0].id, "acp-user-1");
    }
}

#[test]
fn antigravity_consumes_wire_echo_and_streams_only_extra_context() {
    let file = crate::application::Attachment::new("notes".into(), "details".into(), None, false);
    let prompt = crate::application::composer::with_context("Review", &[file]);
    let mut conversation = Conversation::default();
    conversation.optimistic("local".into(), prompt.clone());
    let chunk = |text: &str| json!({"content":{"type":"text","text":text}});
    for text in ["Review", "\n\nAttached context (notes):\ndetails"] {
        conversation.apply(Provider::Antigravity, "user_message_chunk", &chunk(text));
    }
    assert_eq!(conversation.entries.len(), 1);
    assert_eq!(conversation.entries[0].text, prompt);

    for chunks in [vec!["Review", "Extra context"], vec!["ReviewExtra context"]] {
        let mut conversation = Conversation::default();
        conversation.optimistic("local".into(), "Review".into());
        for text in chunks {
            conversation.apply(Provider::Antigravity, "user_message_chunk", &chunk(text));
        }
        assert_eq!(conversation.entries.len(), 2);
        assert_eq!(conversation.entries[0].text, "Review");
        assert_eq!(conversation.entries[1].text, "Extra context");
    }
}

#[test]
fn antigravity_history_reconciliation_adopts_live_chunks_without_duplicating() {
    let mut conversation = Conversation::default();
    conversation.begin_turn(Some("Auto".into()), 1_000);
    conversation.optimistic("local-1".into(), "Perfect raise a PR".into());
    conversation.apply(
        Provider::Antigravity,
        "antigravity/turnStarted",
        &json!({ "_created": 1_200, "model": "Auto" }),
    );
    conversation.apply(
        Provider::Antigravity,
        "agent_message_chunk",
        &json!({
            "content": { "type": "text", "text": "It's already up and ready at PR #335." }
        }),
    );
    conversation.apply(
        Provider::Antigravity,
        "antigravity/turnCompleted",
        &json!({ "_created": 20_500 }),
    );
    assert_eq!(
        conversation
            .entries
            .iter()
            .filter(|e| e.kind() == EntryKind::Assistant)
            .count(),
        1
    );

    // Reconciling a session/load history replay adopts the synthetic acp-live-assistant-* entry
    // into acp-assistant-2 without duplicating it, and preserves the recorded duration.
    conversation.history(
        Provider::Antigravity,
        &[
            json!({ "id": "acp-user-1", "type": "user", "text": "Perfect raise a PR" }),
            json!({
                "id": "acp-assistant-2",
                "type": "assistant",
                "text": "It's already up and ready at PR #335."
            }),
        ],
        false,
    );
    let assistants: Vec<_> = conversation
        .entries
        .iter()
        .filter(|e| e.kind() == EntryKind::Assistant)
        .collect();
    assert_eq!(assistants.len(), 1);
    assert_eq!(assistants[0].id, "acp-assistant-2");
    assert_eq!(output(&conversation, "acp-assistant-2"), 19_500);
}

#[test]
fn antigravity_history_reconciliation_drops_unmatched_completed_live_chunks() {
    let mut conversation = Conversation::default();
    conversation.begin_turn(Some("Auto".into()), 1_000);
    conversation.optimistic("local-1".into(), "Build the feature".into());
    conversation.apply(
        Provider::Antigravity,
        "antigravity/turnStarted",
        &json!({ "_created": 1_100, "model": "Auto" }),
    );
    conversation.apply(
        Provider::Antigravity,
        "agent_message_chunk",
        &json!({
            "content": { "type": "text", "text": "Which option?\n- [1] First\n- [2] Second" }
        }),
    );
    conversation.apply(
        Provider::Antigravity,
        "antigravity/turnCompleted",
        &json!({ "_created": 2_000, "awaitingQuestion": true }),
    );
    conversation.begin_turn(Some("Auto".into()), 3_000);
    conversation.apply(
        Provider::Antigravity,
        "antigravity/turnStarted",
        &json!({ "_created": 3_100, "model": "Auto" }),
    );
    conversation.apply(
        Provider::Antigravity,
        "agent_message_chunk",
        &json!({ "content": { "type": "text", "text": "Finished implementing the feature." } }),
    );
    conversation.apply(
        Provider::Antigravity,
        "antigravity/turnCompleted",
        &json!({ "_created": 10_000 }),
    );

    conversation.history(
        Provider::Antigravity,
        &[
            json!({ "id": "acp-user-1", "type": "user", "text": "Build the feature" }),
            json!({ "id": "acp-user-2", "type": "user", "text": "First" }),
            json!({
                "id": "acp-assistant-3",
                "type": "assistant",
                "text": "Finished implementing the feature."
            }),
        ],
        false,
    );

    let assistants: Vec<_> = conversation
        .entries
        .iter()
        .filter(|e| e.kind() == EntryKind::Assistant)
        .collect();
    assert_eq!(assistants.len(), 1);
    assert_eq!(assistants[0].id, "acp-assistant-3");
    assert_eq!(assistants[0].text, "Finished implementing the feature.");
}

#[test]
fn streaming_deltas_and_utf8_reconcile_match_full_reconciliation() {
    assert_eq!(
        reconciliation::reconcile("café — ", "— résumé 🚀"),
        "café — résumé 🚀"
    );
    assert_eq!(reconciliation::reconcile("€€a", "€a€"), "€€a€");
    assert_eq!(
        reconciliation::reconcile("hello world", "world!"),
        "hello world!"
    );

    let mut conversation = Conversation::default();
    conversation.put(Entry::new(
        "codex-msg".into(),
        EntryKind::Assistant,
        "Hello ".into(),
        false,
    ));
    conversation.delta("codex-msg".into(), EntryKind::Assistant, "lo ", false);
    conversation.delta("codex-msg".into(), EntryKind::Assistant, "🌍", false);
    assert_eq!(conversation.entries[0].text, "Hello 🌍");
    assert_eq!(conversation.entries[0].stream, "lo 🌍");

    conversation.delta("codex-live".into(), EntryKind::Assistant, "Hel", false);
    conversation.delta("codex-live".into(), EntryKind::Assistant, "lo ", false);
    conversation.delta("codex-live".into(), EntryKind::Assistant, "🌍", false);
    assert_eq!(conversation.entries[1].text, "Hello 🌍");
    assert_eq!(conversation.entries[1].stream, "Hello 🌍");

    conversation.delta("codex-cmd".into(), EntryKind::Tool, "line 1\n", true);
    conversation.delta("codex-cmd".into(), EntryKind::Tool, "line 2\n", true);
    assert_eq!(conversation.entries[2].output, "line 1\nline 2\n");
    assert_eq!(conversation.entries[2].stream_output, "line 1\nline 2\n");
}

#[test]
fn codex_reasoning_deltas_preserve_bucket_ordering_and_summary_precedence() {
    let mut conversation = Conversation::default();
    conversation.apply(
        Provider::Codex,
        "item/reasoning/textDelta",
        &json!({ "itemId": "r1", "contentIndex": 0, "delta": "raw " }),
    );
    conversation.apply(
        Provider::Codex,
        "item/reasoning/textDelta",
        &json!({ "itemId": "r1", "contentIndex": 0, "delta": "thought" }),
    );
    assert_eq!(conversation.entries[0].text, "raw thought");

    conversation.apply(
        Provider::Codex,
        "item/reasoning/summaryTextDelta",
        &json!({ "itemId": "r1", "summaryIndex": 0, "delta": "Part 1" }),
    );
    conversation.apply(
        Provider::Codex,
        "item/reasoning/summaryTextDelta",
        &json!({ "itemId": "r1", "summaryIndex": 0, "delta": "!" }),
    );
    conversation.apply(
        Provider::Codex,
        "item/reasoning/summaryTextDelta",
        &json!({ "itemId": "r1", "summaryIndex": 1, "delta": "Part 2" }),
    );
    conversation.apply(
        Provider::Codex,
        "item/reasoning/summaryTextDelta",
        &json!({ "itemId": "r1", "summaryIndex": 1, "delta": " done" }),
    );
    conversation.apply(
        Provider::Codex,
        "item/reasoning/summaryTextDelta",
        &json!({ "itemId": "r1", "summaryIndex": 0, "delta": " (edit)" }),
    );
    assert_eq!(
        conversation.entries[0].text,
        "Part 1! (edit)\n\nPart 2 done"
    );
}

#[test]
fn in_place_tool_and_item_updates_preserve_order_and_ignore_stale_regressions() {
    let mut conversation = Conversation::default();
    conversation.apply(
        Provider::OpenCode,
        "session.tool.input.started",
        &json!({ "id": "t1", "name": "write_file", "_created": 100 }),
    );
    conversation.apply(
        Provider::OpenCode,
        "session.tool.input.delta",
        &json!({ "id": "t1", "delta": "{\"path\":" }),
    );
    conversation.apply(
        Provider::OpenCode,
        "session.tool.input.delta",
        &json!({ "id": "t1", "delta": "\"a.rs\"}" }),
    );
    conversation.apply(
        Provider::OpenCode,
        "session.tool.success",
        &json!({ "id": "t1", "output": "ok", "_created": 250 }),
    );
    conversation.apply(
        Provider::OpenCode,
        "session.tool.input.delta",
        &json!({ "id": "t1", "delta": "late" }),
    );

    assert_eq!(conversation.entries.len(), 1);
    assert_eq!(conversation.entries[0].id, "opencode-tool-t1");
    assert_eq!(conversation.entries[0].input, "{\"path\":\"a.rs\"}");
    assert_eq!(conversation.entries[0].output, "ok");
    assert!(conversation.entries[0].complete());

    let mut running = Entry::new("codex-item-1".into(), EntryKind::Tool, String::new(), false);
    running.name = "bash".into();
    conversation.put(running);
    let mut done = Entry::new("codex-item-1".into(), EntryKind::Tool, String::new(), true);
    done.name = "bash".into();
    done.output = "done".into();
    conversation.put(done);

    assert_eq!(conversation.entries.len(), 2);
    assert_eq!(conversation.entries[1].id, "codex-item-1");
    assert_eq!(conversation.entries[1].output, "done");
    assert!(conversation.entries[1].complete());
}

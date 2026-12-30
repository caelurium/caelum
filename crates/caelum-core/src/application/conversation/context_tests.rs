use serde_json::json;

use super::{
    ContextCategory, ContextLevel, ContextThresholds, Conversation, Entry, EntryKind, Provider,
    TokenUsage,
};

#[test]
fn codex_usage_tracks_cached_input_and_computes_overhead() {
    let mut conv = Conversation::default();
    conv.entries.push(Entry::new(
        "u1".into(),
        EntryKind::User,
        "Explain the context window breakdown.".into(),
        true,
    ));
    let mut tool = Entry::new("t1".into(), EntryKind::Tool, String::new(), true);
    tool.name = "read_file".into();
    tool.input = "crates/caelum-core/src/application/conversation.rs".into();
    tool.output = "x".repeat(4_000);
    conv.entries.push(tool);
    conv.entries.push(Entry::new(
        "r1".into(),
        EntryKind::Reasoning,
        "Checking token usage fields across providers.".repeat(10),
        true,
    ));

    conv.apply(
        Provider::Codex,
        "thread/tokenUsage/updated",
        &json!({
            "tokenUsage": {
                "modelContextWindow": 200_000,
                "last": {
                    "totalTokens": 152_000,
                    "inputTokens": 140_000,
                    "cachedInputTokens": 100_000,
                    "outputTokens": 12_000,
                    "reasoningOutputTokens": 4_000
                }
            }
        }),
    );

    assert_eq!(
        conv.token_usage,
        Some(TokenUsage {
            total: 152_000,
            input: Some(40_000),
            cached_input: Some(100_000),
            cache_write: None,
            output: Some(8_000),
            reasoning: Some(4_000),
        })
    );

    let breakdown = conv.context_breakdown(None, ContextThresholds::default());
    assert_eq!(breakdown.context_window, Some(200_000));
    assert_eq!(breakdown.total_tokens, 152_000);
    assert_eq!(breakdown.level, ContextLevel::Warning);
    assert!(breakdown.percent.unwrap() >= 75.0 && breakdown.percent.unwrap() < 90.0);

    let sum: u64 = breakdown
        .categories
        .iter()
        .map(|c| c.estimated_tokens)
        .sum();
    assert_eq!(sum, 152_000);
    assert!(breakdown
        .categories
        .iter()
        .any(|c| c.category == ContextCategory::System && c.estimated_tokens > 0));
    assert_eq!(breakdown.largest_items[0].entry_id, "t1");
    assert_eq!(breakdown.largest_items[0].category, ContextCategory::Tools);
}

#[test]
fn codex_resume_uses_the_latest_request_not_cumulative_or_older_usage() {
    let mut c = Conversation::default();
    let old = json!({"id":"old", "tokenUsage":{"last":{"totalTokens":900}}});
    let latest = json!({
        "id":"latest", "model":"reasoner", "completedAt":1_700_000_000,
        "items":[{"id":"reply","type":"agentMessage","text":"Done"}],
        "tokenUsage":{
            "modelContextWindow":100_000,
            "total":{"totalTokens":250_000},
            "last":{"totalTokens":40_000,"inputTokens":35_000,"cachedInputTokens":10_000,
                    "cacheWriteInputTokens":500,"outputTokens":5_000,"reasoningOutputTokens":2_000}
        }
    });
    c.history(
        Provider::Codex,
        &[old.clone(), latest.clone(), json!({"id":"pending"})],
        true,
    );
    assert_eq!(c.used_tokens, Some(40_000));
    assert_eq!(c.context_window, Some(100_000));
    assert_eq!(c.usage_model.as_deref(), Some("reasoner"));
    assert_eq!(
        c.token_usage,
        Some(TokenUsage {
            total: 40_000,
            input: Some(24_500),
            cached_input: Some(10_000),
            cache_write: Some(500),
            output: Some(3_000),
            reasoning: Some(2_000),
        })
    );
    c.history(Provider::Codex, &[old], true);
    assert_eq!(c.used_tokens, Some(40_000));
    c.apply(
        Provider::Codex,
        "thread/tokenUsage/updated",
        &json!({
            "_created":1_700_000_001_000_u64,
            "tokenUsage":{"modelContextWindow":200_000,"last":{"totalTokens":52_000}}
        }),
    );
    c.history(
        Provider::Codex,
        &[
            latest,
            json!({"id":"current", "completedAt":1_700_000_002,
            "items":[{"id":"compact","type":"contextCompaction"}]}),
        ],
        false,
    );
    assert_eq!(c.used_tokens, Some(52_000));
    assert_eq!(c.context_window, Some(200_000));
}

#[test]
fn codex_history_respects_compaction_and_missing_usage() {
    let mut c = Conversation::default();
    let before = json!({"id":"old","items":[
        {"id":"a","type":"agentMessage","tokenUsage":{"totalTokens":800}}
    ]});
    let compact = json!({"id":"compact","status":"completed","items":[
        {"id":"compaction","type":"contextCompaction"}
    ]});
    c.history(Provider::Codex, &[before.clone(), compact], false);
    c.history(Provider::Codex, &[before], true);
    assert_eq!(c.used_tokens, None);
    c.history(
        Provider::Codex,
        &[json!({
            "id":"missing", "tokenUsage":{"total":{"totalTokens":400_000},"last":{"totalTokens":-1}}
        })],
        false,
    );
    assert_eq!(c.used_tokens, None);
    c.history(
        Provider::Codex,
        &[json!({"id":"new","items":[
            {"id":"b","type":"agentMessage","tokenUsage":{"totalTokens":150}}
        ]})],
        false,
    );
    assert_eq!(c.used_tokens, Some(150));
    assert_eq!(c.context_window, None);
    assert_eq!(
        c.context_breakdown(Some(10_000), ContextThresholds::default())
            .percent,
        Some(1.5)
    );
    c.apply(Provider::Codex, "thread/compacted", &json!({}));
    c.history(
        Provider::Codex,
        &[json!({"tokenUsage":{"last":{"totalTokens":150}}})],
        false,
    );
    assert_eq!(c.used_tokens, None);
    assert_eq!(c.token_usage, None);
}

#[test]
fn opencode_usage_and_compaction_reset_active_window() {
    let mut conv = Conversation::default();
    let mut old_tool = Entry::new("old-tool".into(), EntryKind::Tool, String::new(), true);
    old_tool.name = "bash".into();
    old_tool.output = "z".repeat(20_000);
    conv.entries.push(old_tool);

    conv.history(
        Provider::OpenCode,
        &[
            json!({
                "id": "cmp1",
                "type": "compaction",
                "status": "completed",
                "summary": "Compacted working summary.",
                "time": { "created": 100 }
            }),
            json!({
                "id": "a1",
                "type": "assistant",
                "content": [{ "type": "text", "text": "Continuing after compaction." }],
                "tokens": {
                    "input": 10_000,
                    "output": 2_000,
                    "cache": { "read": 75_000, "write": 5_000 },
                    "reasoning": 500
                },
                "time": { "created": 200, "completed": 210 }
            }),
        ],
        false,
    );

    assert_eq!(
        conv.token_usage,
        Some(TokenUsage {
            total: 92_000,
            input: Some(10_000),
            cached_input: Some(75_000),
            cache_write: Some(5_000),
            output: Some(2_000),
            reasoning: Some(500),
        })
    );

    let breakdown = conv.context_breakdown(Some(100_000), ContextThresholds::default());
    assert_eq!(breakdown.level, ContextLevel::Critical);
    assert_eq!(breakdown.compacted_entries, 1);
    assert!(breakdown
        .largest_items
        .iter()
        .all(|item| item.entry_id != "old-tool"));
}

#[test]
fn antigravity_usage_and_attachments_estimation() {
    let mut conv = Conversation::default();
    let attachment =
        crate::application::Attachment::new("src/lib.rs".into(), "a".repeat(2_000), None, false);
    let prompt = crate::application::composer::with_context("Review this file", &[attachment]);
    let mut user = Entry::new("u1".into(), EntryKind::User, prompt, true);
    user.media.push(crate::application::presentation::Media {
        name: "screen.png".into(),
        source: "data:image/png;base64,AAAA".into(),
    });
    conv.entries.push(user);

    conv.apply(
        Provider::Antigravity,
        "usage_update",
        &json!({ "used": 2_000, "size": 128_000 }),
    );

    let breakdown = conv.context_breakdown(None, ContextThresholds::default());
    assert_eq!(breakdown.total_tokens, 2_000);
    assert_eq!(breakdown.context_window, Some(128_000));
    assert_eq!(breakdown.level, ContextLevel::Normal);
    assert!(breakdown
        .categories
        .iter()
        .any(|c| c.category == ContextCategory::Attachments && c.estimated_tokens >= 1_500));
    assert_eq!(
        breakdown.largest_items[0].category,
        ContextCategory::Attachments
    );
}

#[test]
fn scales_down_when_estimated_exceeds_reported_total() {
    let mut conv = Conversation::default();
    let mut tool = Entry::new("t1".into(), EntryKind::Tool, String::new(), true);
    tool.name = "grep".into();
    tool.output = "x".repeat(40_000);
    conv.entries.push(tool);
    conv.entries.push(Entry::new(
        "a1".into(),
        EntryKind::Assistant,
        "y".repeat(4_000),
        true,
    ));
    conv.used_tokens = Some(1_100);

    let breakdown = conv.context_breakdown(Some(10_000), ContextThresholds::default());
    let sum: u64 = breakdown
        .categories
        .iter()
        .map(|c| c.estimated_tokens)
        .sum();
    assert_eq!(sum, 1_100);
    assert!(breakdown
        .categories
        .iter()
        .all(|c| c.category != ContextCategory::System));
}

#[test]
fn thresholds_normalize_and_classify_levels() {
    let custom = ContextThresholds {
        warning_percent: 80,
        critical_percent: 60,
    }
    .normalized();
    assert_eq!(custom.warning_percent, 80);
    assert_eq!(custom.critical_percent, 80);
    assert_eq!(custom.level(Some(79.9)), ContextLevel::Normal);
    assert_eq!(custom.level(Some(80.0)), ContextLevel::Critical);
    assert_eq!(custom.level(None), ContextLevel::Normal);
}

#[test]
fn fresh_session_summary_limits_utf8_bytes_including_the_ellipsis() {
    let mut conv = Conversation::default();
    conv.entries.push(Entry::new(
        "c1".into(),
        EntryKind::Compaction,
        "🌍".repeat(1_400),
        true,
    ));
    let summary = conv.fresh_session_summary();
    assert!((3_997..=4_000).contains(&summary.len()));
    assert!(summary.ends_with('…'));
}

#[test]
fn fresh_session_summary_captures_compaction_and_recent_turns() {
    let mut conv = Conversation::default();
    conv.entries.push(Entry::new(
        "c1".into(),
        EntryKind::Compaction,
        "Earlier work implemented token usage parsing.".into(),
        true,
    ));
    conv.entries.push(Entry::new(
        "u1".into(),
        EntryKind::User,
        "Now add the popover UI.".into(),
        true,
    ));
    conv.entries.push(Entry::new(
        "a1".into(),
        EntryKind::Assistant,
        "Added the interactive breakdown popover in desktop.".into(),
        true,
    ));

    let summary = conv.fresh_session_summary();
    assert!(summary.contains("Earlier work implemented token usage parsing."));
    assert!(summary.contains("Now add the popover UI."));
    assert!(summary.contains("Added the interactive breakdown popover in desktop."));
}

#[test]
fn workspace_compact_and_start_fresh_with_summary() {
    let mut workspace = crate::application::Workspace::default();
    let scope = crate::application::Scope {
        project: "/tmp/demo".into(),
        provider: Provider::OpenCode,
    };
    let index = workspace.new_session(scope.clone());
    workspace.sessions[index].remote_id = Some("sess-1".into());
    workspace.sessions[index]
        .conversation
        .entries
        .push(Entry::new(
            "u1".into(),
            EntryKind::User,
            "Inspect context usage.".into(),
            true,
        ));
    workspace.sessions[index]
        .conversation
        .entries
        .push(Entry::new(
            "a1".into(),
            EntryKind::Assistant,
            "Here is the token breakdown.".into(),
            true,
        ));

    assert!(!workspace.supports_compaction(index));
    assert!(!workspace.compact_session(index));

    let next = workspace
        .start_fresh_with_summary(index)
        .expect("fresh session created");
    assert_ne!(next, index);
    assert_eq!(workspace.selected, Some(next));
    assert_eq!(workspace.sessions[next].scope, scope);
    assert!(workspace.sessions[next]
        .draft
        .contains("Inspect context usage."));
    assert!(workspace.sessions[next]
        .draft
        .contains("Here is the token breakdown."));
}

#[test]
fn largest_items_format_json_tool_inputs_without_raw_payloads() {
    let mut conv = Conversation::default();
    let mut read = Entry::new("t-read".into(), EntryKind::Tool, String::new(), true);
    read.name = "read_file".into();
    read.input = r#"{"limit":400,"offset":1,"path":"apps/desktop/src/composer/chrome.rs"}"#.into();
    read.output = "x".repeat(4_000);
    conv.entries.push(read);

    let mut run = Entry::new("t-run".into(), EntryKind::Tool, String::new(), true);
    run.name = "bash".into();
    run.input = r#"{"command":"cargo fmt --all && make check"}"#.into();
    run.output = "y".repeat(2_000);
    conv.entries.push(run);

    let breakdown = conv.context_breakdown(None, ContextThresholds::default());
    assert_eq!(breakdown.largest_items[0].title, "Read");
    assert_eq!(
        breakdown.largest_items[0].preview,
        "apps/desktop/src/composer/chrome.rs"
    );
    assert_eq!(breakdown.largest_items[1].title, "Run");
    assert_eq!(
        breakdown.largest_items[1].preview,
        "cargo fmt --all && make check"
    );
}

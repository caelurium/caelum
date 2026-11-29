use serde_json::json;

use super::{Conversation, Entry, EntryKind};

#[test]
fn separates_thinking_parallel_tools_user_wait_and_generation() {
    let mut conv = Conversation::default();
    conv.begin_turn(Some("build".into()), 1_000);
    conv.set_working(true);

    let mut reasoning = Entry::new(
        "r1".into(),
        EntryKind::Reasoning,
        "Thinking...".into(),
        true,
    );
    reasoning.started_at = Some(1_000);
    reasoning.metadata = json!({ "ended": 12_000 });
    conv.entries.push(reasoning);

    let mut tool_a = Entry::new("t1".into(), EntryKind::Tool, String::new(), true);
    tool_a.name = "cargo".into();
    tool_a.input = "cargo test".into();
    tool_a.started_at = Some(12_000);
    tool_a.metadata = json!({ "ended": 40_000 });
    conv.entries.push(tool_a);

    // Parallel tool overlapping tool_a (15_000..25_000) should not double-count wall clock.
    let mut tool_b = Entry::new("t2".into(), EntryKind::Tool, String::new(), true);
    tool_b.name = "git".into();
    tool_b.input = "git diff".into();
    tool_b.started_at = Some(15_000);
    tool_b.metadata = json!({ "ended": 25_000 });
    conv.entries.push(tool_b);

    // User wait during tool_a (20_000..28_000) is excluded from active execution time.
    conv.set_user_wait(true, 20_000);
    conv.set_user_wait(false, 28_000);

    let mut assistant = Entry::new("a1".into(), EntryKind::Assistant, "Done.".into(), true);
    assistant.started_at = Some(40_000);
    conv.entries.push(assistant);
    conv.note_turn_output("a1");
    conv.finish_turn(46_000);

    let breakdown = conv
        .turn_latency_for_entry("a1")
        .expect("turn latency recorded");
    assert_eq!(breakdown.total_ms, 45_000);
    assert_eq!(breakdown.user_wait_ms, 8_000);
    assert_eq!(breakdown.active_ms, 37_000);
    assert_eq!(breakdown.thinking_ms, 11_000);
    assert_eq!(breakdown.tools_ms, 20_000);
    assert_eq!(breakdown.generation_ms, 6_000);
    assert_eq!(
        breakdown.thinking_ms + breakdown.tools_ms + breakdown.generation_ms,
        breakdown.active_ms
    );
    assert_eq!(breakdown.slowest_tools.len(), 2);
    assert_eq!(breakdown.slowest_tools[0].name, "cargo");
    assert_eq!(breakdown.slowest_tools[0].duration_ms, 28_000);
    assert_eq!(breakdown.slowest_tools[1].name, "git");
    assert_eq!(breakdown.slowest_tools[1].duration_ms, 10_000);
}

#[test]
fn computes_fallback_breakdown_for_restored_history_entries() {
    let mut conv = Conversation::default();
    conv.entries.push(Entry::new(
        "u1".into(),
        EntryKind::User,
        "Run checks".into(),
        true,
    ));
    let mut tool = Entry::new("t1".into(), EntryKind::Tool, String::new(), true);
    tool.name = "bash".into();
    tool.started_at = Some(2_000);
    tool.metadata = json!({ "ended": 12_000 });
    conv.entries.push(tool);
    let mut assistant = Entry::new("a1".into(), EntryKind::Assistant, "All green.".into(), true);
    assistant.started_at = Some(12_000);
    assistant.metadata = json!({
        "outputStartedAt": 1_000,
        "outputEndedAt": 15_000,
        "outputDurationMs": 14_000,
        "ended": 15_000
    });
    conv.entries.push(assistant);

    let breakdown = conv
        .turn_latency_for_entry("a1")
        .expect("history fallback breakdown");
    assert_eq!(breakdown.total_ms, 14_000);
    assert_eq!(breakdown.tools_ms, 10_000);
    assert_eq!(breakdown.generation_ms, 4_000);
    assert_eq!(breakdown.slowest_tools[0].name, "bash");
}

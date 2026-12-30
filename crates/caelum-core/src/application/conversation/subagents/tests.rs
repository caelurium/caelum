use super::*;

fn launch(id: &str, at: u64) -> Entry {
    let mut entry = Entry::new(id.into(), EntryKind::Tool, String::new(), false);
    entry.name = "subagent".into();
    entry.metadata = json!({"sessionID":"ses_child"});
    entry.started_at = Some(at);
    entry.set_background();
    entry
}

#[test]
fn a_large_report_moves_to_a_late_join_and_releases_progress_buffers() {
    let message = |id: &str, state: &str, text: &str| {
        synthetic(&json!({
            "id":id, "text":text, "_created":300,
            "metadata":{"source":"subagent","childID":"ses_child","state":state}
        }))
        .unwrap()
    };
    let output = "result\n".repeat(16_384);
    let mut entries = vec![
        launch("first", 100),
        message("progress", "running", &output),
    ];
    reconcile(&mut entries);
    assert_eq!(entries[0].history_output, output);
    entries.push(message("done", "completed", &output));
    reconcile(&mut entries);
    entries.push(launch("join", 200));
    entries.push(launch("next", 400));
    reconcile(&mut entries);
    entries.push(message("done", "completed", ""));
    reconcile(&mut entries);

    assert_eq!(entries.len(), 3);
    assert!(entries[0].output.is_empty());
    assert_eq!(entries[1].output, output);
    assert_eq!(entries[1].metadata["subagentReport"], "opencode-done");
    assert!(!entries[2].complete());
    for entry in &entries[..2] {
        assert!(entry.complete());
        assert_eq!(entry.history_output.capacity(), 0);
        assert_eq!(entry.stream_output.capacity(), 0);
    }
}

#[test]
fn codex_wait_transfers_the_result_even_when_the_launch_arrives_last() {
    let child = "019957f1-7066-7194-a819-c7ce81bb04f3";
    let output = "answer\n".repeat(16_384);
    for wait_first in [false, true] {
        let mut entries = codex::items(
            &json!({"type":"collabAgentToolCall","tool":"spawnAgent",
                "receiverThreadIds":[child],"prompt":"Inspect the logs"}),
            "codex-launch".into(),
            true,
        );
        entries.extend(codex::items(
            &json!({"type":"collabAgentToolCall","tool":"wait","receiverThreadIds":[child],
                "agentsStates":{(child):{"status":"completed","message":output}}}),
            "codex-wait".into(),
            true,
        ));
        let buffer = entries[1].output.as_ptr();
        if wait_first {
            entries.reverse();
        }
        reconcile(&mut entries);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "codex-launch");
        assert!(entries[0].complete());
        assert_eq!(entries[0].output, output);
        assert_eq!(entries[0].output.as_ptr(), buffer);
        assert_eq!(entries[0].history_output.capacity(), 0);
    }
}

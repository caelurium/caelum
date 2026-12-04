use super::*;

#[test]
fn structured_progress_after_parent_settlement_restores_the_child_without_waking_the_parent() {
    let start = launch("task", 1000);
    let mut pending = start.clone();
    pending["content"][0]["state"]["status"] = "running".into();
    pending["content"][0]["state"]["metadata"] = json!({"sessionID":"ses_child"});
    pending["content"][0]["time"]["completed"] = serde_json::Value::Null;
    for update in [start, result("msg_progress", 1600, "running")] {
        let mut conversation = Conversation::default();
        conversation.history(Provider::OpenCode, std::slice::from_ref(&pending), false);
        conversation.settle();
        assert!(conversation.entries[0].complete());
        conversation.history(Provider::OpenCode, &[update], false);
        assert_eq!(conversation.entries.len(), 1);
        let entry = &conversation.entries[0];
        assert!(!entry.complete());
        assert!(entry.background());
        assert!(entry.metadata["ended"].is_null());
        assert!(!conversation.working());
    }
}

#[test]
fn history_can_identify_a_background_launch_before_parent_idle() {
    let mut conversation = Conversation::default();
    conversation.apply(
        Provider::OpenCode,
        "session.tool.input.started",
        &json!({"id":"task","name":"subagent","_created":1000}),
    );
    conversation.history(Provider::OpenCode, &[launch("task", 1000)], false);
    conversation.settle();
    let entry = &conversation.entries[0];
    assert!(entry.background());
    assert!(!entry.complete());
    assert_eq!(
        crate::application::subagents::child_id(entry),
        Some("ses_child")
    );
}

#[test]
fn running_reports_keep_only_the_unfinished_sibling_active() {
    for with_launches in [false, true] {
        let mut conversation = Conversation::default();
        if with_launches {
            let mut first = launch("a", 1000);
            first["content"][0]["state"]["metadata"]["sessionID"] = "ses_a".into();
            conversation.history(Provider::OpenCode, &[first, launch("b", 1100)], false);
        }
        let mut a = result("msg_a", 1300, "completed");
        a["metadata"]["childID"] = "ses_a".into();
        let mut progress = result("msg_progress", 1200, "running");
        progress["text"] = "<background-result>Shell finished.</background-result>".into();
        conversation.apply(Provider::OpenCode, "session.synthetic", &progress);
        conversation.apply(Provider::OpenCode, "session.synthetic", &a);
        conversation.settle();
        assert!(!conversation.working());
        assert_eq!(conversation.entries.len(), 2);
        assert_eq!(
            crate::application::subagents::running(&conversation.entries),
            1
        );
        for entry in &conversation.entries {
            let finished = crate::application::subagents::child_id(entry) == Some("ses_a");
            assert_eq!(entry.complete(), finished);
            let tool = presentation::Tool::from_entry(entry, 1500);
            if finished {
                assert_eq!(tool.outcome, presentation::Outcome::Success);
                assert_eq!(entry.metadata["ended"], 1300);
            } else {
                assert_eq!(tool.outcome, presentation::Outcome::Running);
                assert!(entry.metadata["ended"].is_null());
                assert!(entry.background());
            }
        }

        let mut done = result("msg_b_done", 1800, "completed");
        done["text"] = "The shell is still running.".into();
        conversation.apply(Provider::OpenCode, "session.synthetic", &done);
        conversation.apply(Provider::OpenCode, "session.synthetic", &progress);
        assert_eq!(conversation.entries.len(), 2);
        assert_eq!(
            crate::application::subagents::running(&conversation.entries),
            0
        );
        let b = conversation
            .entries
            .iter()
            .find(|entry| crate::application::subagents::child_id(entry) == Some("ses_child"))
            .unwrap();
        assert_eq!(b.metadata["ended"], 1800);
        assert_eq!(b.output, done["text"]);
    }
}

#[test]
fn replayed_progress_uses_observation_time_without_reopening_a_completed_launch() {
    let mut conversation = Conversation::default();
    let mut first = result("msg_first", 1300, "running");
    first["text"] = "First observation".into();
    let mut next = result("msg_next", 1600, "running");
    next["text"] = "Newer observation".into();
    conversation.history(Provider::OpenCode, std::slice::from_ref(&next), false);
    conversation.history(
        Provider::OpenCode,
        &[launch("task", 1000), first.clone()],
        true,
    );
    assert_eq!(conversation.entries.len(), 1);
    assert_eq!(conversation.entries[0].output, "Newer observation");
    assert!(!conversation.entries[0].complete());
    conversation.apply(Provider::OpenCode, "session.synthetic", &first);
    assert_eq!(conversation.entries[0].output, "Newer observation");
    let done = result("msg_done", 2000, "error");
    conversation.apply(Provider::OpenCode, "session.synthetic", &done);
    let late = result("msg_late", 2100, "running");
    conversation.apply(Provider::OpenCode, "session.synthetic", &late);
    assert_eq!(conversation.entries.len(), 1);
    assert!(conversation.entries[0].complete());
    assert_eq!(conversation.entries[0].metadata["ended"], 2000);
    assert_eq!(conversation.entries[0].status(), "error");
    assert_eq!(conversation.entries[0].output, "Found the café handler.");

    conversation.history(Provider::OpenCode, &[launch("again", 3000)], false);
    conversation.apply(Provider::OpenCode, "session.synthetic", &first);
    let mut fresh = result("msg_fresh", 3200, "running");
    fresh["text"] = "New round".into();
    conversation.apply(Provider::OpenCode, "session.synthetic", &fresh);
    assert_eq!(conversation.entries.len(), 2);
    assert_eq!(conversation.entries[0].status(), "error");
    assert!(!conversation.entries[1].complete());
    assert_eq!(conversation.entries[1].output, "New round");
    assert!(conversation.entries[1].metadata["ended"].is_null());
}

#[test]
fn replay_without_a_timestamp_cannot_move_a_known_report_to_a_relaunch() {
    let mut conversation = Conversation::default();
    let mut report = result("msg_first", 2000, "completed");
    conversation.history(
        Provider::OpenCode,
        &[launch("first", 1000), report.clone(), launch("again", 3000)],
        false,
    );
    report["time"] = serde_json::Value::Null;
    conversation.apply(Provider::OpenCode, "session.synthetic", &report);
    assert_eq!(conversation.entries.len(), 2);
    assert_eq!(conversation.entries[0].metadata["ended"], 2000);
    assert!(!conversation.entries[1].complete());
}

#[test]
fn replay_of_a_report_id_keeps_the_authoritative_state_and_output_together() {
    let mut conversation = Conversation::default();
    let mut running = result("msg_report", 2300, "running");
    running["text"] = "Already done".into();
    let mut earlier = running.clone();
    earlier["time"]["created"] = 1100.into();
    earlier["text"] = "Earlier".into();
    conversation.apply(Provider::OpenCode, "session.synthetic", &running);
    conversation.history(Provider::OpenCode, &[earlier], false);
    assert_eq!(conversation.entries[0].output, "Already done");
    let terminal = result("msg_report", 2200, "completed");
    conversation.history(Provider::OpenCode, &[terminal], false);
    conversation.apply(Provider::OpenCode, "session.synthetic", &running);
    let entry = &conversation.entries[0];
    assert!(entry.complete());
    assert_eq!(entry.metadata["state"], "completed");
    assert_eq!(entry.metadata["ended"], 2200);
    assert_eq!(entry.output, "Found the café handler.");
}

#[test]
fn live_launch_replay_keeps_joined_progress_until_an_explicit_failure() {
    let mut conversation = Conversation::default();
    conversation.history(
        Provider::OpenCode,
        &[
            launch("task", 1000),
            result("msg_progress", 1600, "running"),
        ],
        false,
    );
    for method in ["session.tool.progress", "session.tool.success"] {
        conversation.apply(
            Provider::OpenCode,
            method,
            &json!({"id":"task","metadata":{"sessionID":"ses_child","status":"running"},"_created":1100}),
        );
        let entry = &conversation.entries[0];
        assert_eq!(entry.metadata["subagentReport"], "opencode-msg_progress");
        assert_eq!(entry.metadata["subagentObservedAt"], 1600);
        assert_eq!(entry.output, "Found the café handler.");
        assert!(!entry.complete());
    }
    conversation.apply(
        Provider::OpenCode,
        "session.tool.failed",
        &json!({"id":"task","output":"Worker failed","_created":1800}),
    );
    conversation.apply(
        Provider::OpenCode,
        "session.synthetic",
        &result("msg_progress", 1600, "running"),
    );
    let entry = &conversation.entries[0];
    assert!(entry.complete());
    assert_eq!(entry.status(), "failed");
    assert!(entry.metadata["subagentReport"].is_null());
    assert_eq!(entry.metadata["ended"], 1800);
    assert_eq!(entry.output, "Worker failed");
}

#[test]
fn terminal_tool_snapshot_supersedes_joined_progress_for_the_same_call() {
    let start = launch("task", 1000);
    let progress = result("msg_progress", 1600, "running");
    let mut conversation = Conversation::default();
    conversation.history(
        Provider::OpenCode,
        &[start.clone(), progress.clone()],
        false,
    );
    let mut done = start;
    let part = &mut done["content"][0];
    part["state"]["metadata"]["status"] = "completed".into();
    part["time"]["completed"] = 1500.into();
    part["state"]["content"][0]["text"] = "Terminal output".into();
    conversation.history(Provider::OpenCode, &[done], false);
    conversation.apply(Provider::OpenCode, "session.synthetic", &progress);
    assert_eq!(conversation.entries.len(), 1);
    let entry = &conversation.entries[0];
    assert!(entry.complete());
    assert_eq!(entry.metadata["status"], "completed");
    assert_eq!(entry.metadata["ended"], 1500);
    assert_eq!(entry.output, "Terminal output");
}

#[test]
fn paging_a_missing_relaunch_reassigns_its_report_before_applying_the_earlier_result() {
    let mut conversation = Conversation::default();
    conversation.history(
        Provider::OpenCode,
        &[launch("first", 1000), result("msg_second", 4000, "error")],
        false,
    );
    let mut first = result("msg_first", 2000, "completed");
    first["text"] = "First result".into();
    conversation.history(Provider::OpenCode, &[first, launch("again", 3000)], true);
    assert_eq!(conversation.entries.len(), 2);
    for entry in &conversation.entries {
        if entry.id == "opencode-tool-first" {
            assert_eq!(entry.status(), "completed");
            assert_eq!(entry.metadata["ended"], 2000);
            assert_eq!(entry.output, "First result");
        } else {
            assert_eq!(entry.id, "opencode-tool-again");
            assert_eq!(entry.status(), "error");
            assert_eq!(entry.metadata["ended"], 4000);
            assert_eq!(entry.output, "Found the café handler.");
        }
    }
}

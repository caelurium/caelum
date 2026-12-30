use super::*;
use crate::opencode::ShellEnd;
use presentation::{entry_outcome, Outcome};

fn completion(command: &str, output: &str, exit: i64) -> serde_json::Value {
    json!({
        "id": "msg_finished", "type": "synthetic", "time": {"created": 2500},
        "description": command,
        "metadata": {"source": "shell", "shellID": "sh_build", "state": "completed", "exit": exit, "truncated": false},
        "text": format!("<shell id=\"sh_build\" state=\"completed\" command=\"{command}\">\n{output}\n</shell>")
    })
}

#[test]
fn background_shell_completion_renders_output_live_and_after_history_refresh() {
    let command = "printf '%s\\n' \"café > log\"\ncargo test";
    let output = "  café output\n<shell>literal output</shell>\n";
    let message = completion(command, output, 0);
    let mut live = Conversation::default();
    let mut event = message.clone();
    event["_event_id"] = "evt_finished".into();
    event["_created"] = 2500.into();
    live.apply(Provider::OpenCode, "session.synthetic", &event);
    let mut restored = Conversation::default();
    restored.history(Provider::OpenCode, std::slice::from_ref(&message), false);
    live.history(Provider::OpenCode, std::slice::from_ref(&message), false);
    for conversation in [&live, &restored] {
        assert_eq!(conversation.entries.len(), 1);
        let entry = &conversation.entries[0];
        assert_eq!(entry.id, "opencode-shell-sh_build");
        assert_eq!(entry.kind(), EntryKind::Tool);
        assert!(entry.background() && entry.complete());
        assert!(presentation::entry_visible(entry));
        let tool = presentation::Tool::from_entry(entry, 9000);
        assert_eq!(tool.summary, "printf …");
        assert_eq!(tool.command.as_deref(), Some(command));
        assert_eq!(tool.output, output);
        assert_eq!(tool.outcome, presentation::Outcome::Success);
        assert_eq!(tool.details, ["Background"]);
        assert!(tool.timing.is_empty());
    }
}

#[test]
fn shell_completion_keeps_failure_timing_and_cannot_be_reopened_by_a_late_start() {
    let mut conversation = Conversation::default();
    let start = json!({"shell": {"id": "sh_build", "status": "running", "command": "cargo test", "time": {"started": 1000}, "metadata": {"exit": null, "ended": null}}});
    conversation.apply(Provider::OpenCode, "session.shell.started", &start);
    let mut event = completion("cargo test", "test failed", 101);
    event["_event_id"] = "evt_finished".into();
    event["_created"] = 2500.into();
    conversation.apply(Provider::OpenCode, "session.synthetic", &event);
    conversation.apply(Provider::OpenCode, "session.shell.started", &start);
    conversation.history(Provider::OpenCode, &[event], false);
    assert_eq!(conversation.entries.len(), 1);
    let entry = &conversation.entries[0];
    assert!(entry.complete());
    let tool = presentation::Tool::from_entry(entry, 9000);
    assert_eq!(tool.output, "test failed");
    assert_eq!(tool.outcome, presentation::Outcome::Failure);
    assert_eq!(tool.details, ["Background"]);
    assert_eq!(tool.failed_exit, Some(101));
    assert_eq!(tool.timing, "1.5s");
    assert!(!conversation.working());
}

#[test]
fn native_shell_history_preserves_output_timing_and_terminal_outcomes() {
    use presentation::Outcome;

    for (status, exit, outcome) in [
        ("exited", json!(0), Outcome::Success),
        ("exited", json!(101), Outcome::Failure),
        ("timeout", json!(null), Outcome::Failure),
        ("killed", json!(null), Outcome::Interrupted),
    ] {
        let message = json!({
            "id": "msg_shell", "type": "shell", "shellID": "sh_build", "command": "cargo test",
            "time": {"created": 1000, "completed": 2500}, "status": status, "exit": exit,
            "output": "final output"
        });
        let mut conversation = Conversation::default();
        conversation.history(Provider::OpenCode, std::slice::from_ref(&message), false);

        let mut running = message;
        running["status"] = "running".into();
        running["time"]["completed"] = json!(null);
        running["exit"] = json!(null);
        running["output"] = "partial output".into();
        conversation.history(Provider::OpenCode, &[running], false);
        assert_eq!(conversation.entries.len(), 1);
        let entry = &conversation.entries[0];
        assert!(entry.complete());
        let tool = presentation::Tool::from_entry(entry, 9000);
        assert_eq!(tool.output, "final output");
        assert_eq!(tool.timing, "1.5s");
        assert_eq!(tool.outcome, outcome);
    }
}

#[test]
fn legacy_job_id_and_cancelled_commands_keep_their_result() {
    for shell_id in [json!(null), json!("")] {
        let mut message = completion("cargo test", "stopped", 0);
        message["metadata"]["exit"] = json!(null);
        message["metadata"]["shellID"] = shell_id;
        message["metadata"]["jobID"] = "sh_build".into();
        message["metadata"]["state"] = "cancelled".into();
        message["text"] =
            "<shell id=\"sh_build\" state=\"cancelled\" command=\"cargo test\">\nstopped\n</shell>"
                .into();
        let mut conversation = Conversation::default();
        conversation.apply(Provider::OpenCode, "session.synthetic", &message);
        conversation.history(Provider::OpenCode, &[message], false);
        assert_eq!(conversation.entries.len(), 1);
        let entry = &conversation.entries[0];
        assert_eq!(entry.id, "opencode-shell-sh_build");
        let tool = presentation::Tool::from_entry(entry, 9000);
        assert_eq!(tool.output, "stopped");
        assert_eq!(tool.outcome, presentation::Outcome::Interrupted);
    }
}

#[test]
fn shell_output_without_the_expected_envelope_is_preserved() {
    for output in [
        "unwrapped output\n",
        "<shell id=\"sh_build\" state=\"completed\" command=\"cargo test\">\npartial output",
    ] {
        let mut message = completion("cargo test", "", 0);
        message["text"] = output.into();
        let mut conversation = Conversation::default();
        conversation.apply(Provider::OpenCode, "session.synthetic", &message);
        assert_eq!(conversation.entries[0].output, output);
    }
}

#[test]
fn shell_markup_without_provider_metadata_is_not_a_command_result() {
    let mut message = completion("cargo test", "output", 0);
    message["metadata"] = json!({"source": "plugin"});
    let mut conversation = Conversation::default();
    conversation.history(Provider::OpenCode, std::slice::from_ref(&message), false);
    assert_eq!(conversation.entries[0].kind(), EntryKind::Status);
    assert_eq!(conversation.entries[0].text, message["text"]);
    message["type"] = "user".into();
    conversation.history(Provider::OpenCode, std::slice::from_ref(&message), false);
    assert_eq!(conversation.entries[0].kind(), EntryKind::User);
    assert_eq!(conversation.entries[0].text, message["text"]);
}

#[test]
fn synthetic_shell_completion_retires_only_its_owner_and_rejects_a_late_output_read() {
    let mut app = workspace();
    app.sessions[1].scope.provider = Provider::OpenCode;
    app.apply(opencode("session.shell.started", json!({
        "sessionID": "session-0", "shell": {"id": "sh_build", "status": "running", "command": "cargo test", "time": {"started": 1000}}
    })));
    app.commands();
    app.task(Task::Shell {
        project: "/project".into(),
        session: "session-0".into(),
        id: "sh_build".into(),
        stop: false,
    });
    let read = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Task(Task::Shell { .. })))
        .unwrap()
        .0;
    app.select(1);
    let mut event = completion("cargo test", "final output", 0);
    event["sessionID"] = "session-0".into();
    event["_event_id"] = "evt_finished".into();
    app.apply(opencode("session.synthetic", event));
    app.apply(opencode("session.shell.started", json!({
        "sessionID": "session-0", "shell": {"id": "sh_build", "status": "running", "command": "cargo test", "time": {"started": 1000}}
    })));
    assert!(app.sessions[0].shells.is_empty());
    assert_eq!(app.selected, Some(1));
    assert!(app.sessions[1].conversation.entries.is_empty());
    app.apply(Event::Completed(
        read,
        Ok(Reply::Task(TaskReply::Shell("stale output".into()))),
    ));
    assert!(app.services.checkouts["/project"].shell_output.is_empty());
    assert_eq!(
        app.sessions[0].conversation.entries[0].output,
        "final output"
    );
}

fn running() -> Workspace {
    let mut app = workspace();
    app.apply(opencode("session.shell.started", json!({
        "sessionID": "session-0", "shell": {"id":"sh_build", "command":"cargo test", "time":{"started":1000}, "status":"running"}
    })));
    app.commands();
    app
}

fn task(stop: bool) -> Task {
    Task::Shell {
        project: "/project".into(),
        session: "session-0".into(),
        id: "sh_build".into(),
        stop,
    }
}

fn request(app: &mut Workspace, stop: bool) -> u64 {
    app.task(task(stop));
    app.commands()
        .into_iter()
        .find(|(_, cmd)| matches!(cmd, Command::Task(Task::Shell { .. })))
        .unwrap()
        .0
}

fn page(data: Vec<serde_json::Value>) -> caelum_protocol::SessionHistoryPage {
    caelum_protocol::SessionHistoryPage {
        data,
        next_cursor: None,
        is_working: Some(false),
        model: None,
        effort: None,
        agent: None,
    }
}

#[test]
fn a_released_read_or_stop_keeps_the_tail_and_recovers_only_the_matching_history_result() {
    for (stop, exit, output, expected) in [
        (false, 0, "tests passed", Outcome::Success),
        (true, 101, "test failure", Outcome::Failure),
    ] {
        let mut app = running();
        let initial = request(&mut app, false);
        app.apply(Event::Completed(
            initial,
            Ok(Reply::Task(TaskReply::Shell("last tail".into()))),
        ));
        let late = request(&mut app, !stop);
        let released = request(&mut app, stop);
        let old = app.sessions[0].shells.clone();
        app.poll_shells(0);
        let list = app.commands().pop().unwrap().0;
        app.sessions[0].conversation.set_working(true);
        app.apply(Event::Completed(
            released,
            Ok(Reply::Task(TaskReply::ShellEnded(
                ShellEnd::Released,
                String::new(),
            ))),
        ));
        app.apply(Event::Completed(late, Err("late failure".into())));
        app.apply(Event::Completed(list, Ok(Reply::Shells(old))));
        assert!(app.sessions[0].shells.is_empty());
        assert!(app.services.checkouts["/project"].shell_output.is_empty());
        let result = app.sessions[0]
            .conversation
            .shell_result("sh_build")
            .unwrap();
        assert_eq!(entry_outcome(result), Outcome::Unknown);
        assert_eq!(result.output, "last tail");
        for stop in [false, true] {
            assert!(app.services.error(&task(stop)).is_none());
            assert!(!app.services.busy(&task(stop)));
            app.task(task(stop));
        }
        app.poll_shells(0);
        let commands = app.commands();
        assert!(
            matches!(&commands[..], [(_, Command::History(key, None))] if key.id == "session-0"),
            "{commands:?}"
        );
        let mut result = completion("cargo test", output, exit);
        result["text"] = format!("<background-result kind=\"shell\" id=\"sh_build\" state=\"completed\" command=\"cargo test\">\n{output}\n</background-result>").into();
        app.apply(Event::Completed(
            commands[0].0,
            Ok(Reply::History(page(vec![
                json!({"id":"other","type":"user","text":"unrelated prompt"}),
                json!({"type":"shell","id":"sh_build","shellID":"different",
                    "status":"completed","exit":1,"output":"unrelated result"}),
                json!({"type":"shell","id":"sh_build","status":"running","output":"partial"}),
                result,
                json!({"type":"shell","id":"sh_build","status":"completed","exit":0,
                    "output":"later duplicate"}),
            ]))),
        ));
        let conversation = &app.sessions[0].conversation;
        assert!(conversation.working());
        assert_eq!(conversation.entries.len(), 1);
        let result = conversation.shell_result("sh_build").unwrap();
        assert_eq!(result.output, output);
        assert_eq!(entry_outcome(result), expected);
        assert_eq!(presentation::entry_duration(result), Some(1500));
        assert!(app.commands().is_empty());
    }
}

#[test]
fn a_failed_read_is_retryable_and_a_terminal_stop_reply_preserves_the_actual_exit() {
    let mut app = running();
    let read = request(&mut app, false);
    app.apply(Event::Completed(read, Err("Service unavailable".into())));
    assert_eq!(
        app.services.error(&task(false)),
        Some("Service unavailable")
    );
    assert_eq!(app.sessions[0].shells.len(), 1);
    let stop = request(&mut app, true);
    app.apply(Event::Completed(
        stop,
        Ok(Reply::Task(TaskReply::ShellEnded(
            ShellEnd::Finished {
                status: "exited".into(),
                exit: Some(2),
                signal: None,
                completed: Some(2100),
            },
            "failed".into(),
        ))),
    ));
    assert!(app.services.error(&task(false)).is_none());
    assert!(app.sessions[0].shells.is_empty());
    let result = app.sessions[0]
        .conversation
        .shell_result("sh_build")
        .unwrap();
    assert_eq!(entry_outcome(result), Outcome::Failure);
    assert_eq!(result.metadata["exit"], 2);
    assert_eq!(result.output, "failed");
    assert_eq!(presentation::entry_duration(result), Some(1100));
}

#[test]
fn collapsed_shell_lists_are_single_flight_and_expiration_is_not_success() {
    let mut app = running();
    app.poll_shells(0);
    app.poll_shells(0);
    let commands = app.commands();
    assert!(matches!(&commands[..], [(_, Command::Shells(_))]));
    app.apply(Event::Completed(commands[0].0, Ok(Reply::Shells(vec![]))));
    let history = app.commands().pop().unwrap();
    assert!(matches!(history.1, Command::History(_, None)));
    app.apply(Event::Completed(
        history.0,
        Ok(Reply::History(page(vec![]))),
    ));
    app.apply(opencode("session.shell.started", json!({
        "sessionID":"session-0", "shell":{"id":"sh_build","command":"cargo test","time":{"started":1000},"status":"running"}
    })));
    app.poll_shells(0);
    assert!(app.commands().is_empty());
    assert!(app.sessions[0].shells.is_empty());
    let result = app.sessions[0]
        .conversation
        .shell_result("sh_build")
        .unwrap();
    assert_eq!(entry_outcome(result), Outcome::Unknown);
    app.apply(opencode(
        "shell.exited",
        json!({"id":"sh_build", "status":"exited", "exit":101}),
    ));
    let result = app.sessions[0]
        .conversation
        .shell_result("sh_build")
        .unwrap();
    assert_eq!(entry_outcome(result), Outcome::Failure);
    assert_eq!(result.input, "cargo test");
    assert!(app.sessions[0].shells.is_empty());
}

#[test]
fn releases_during_a_history_read_get_one_fresh_page_for_the_same_owner() {
    for change_owner in [false, true] {
        let mut app = running();
        let build = app.sessions[0].shells.clone();
        app.apply(opencode("session.shell.started", json!({
            "sessionID":"session-0", "shell":{"id":"sh_check","command":"cargo check","time":{"started":1100},"status":"running"}
        })));
        app.commands();
        let mut latest = page(vec![]);
        latest.next_cursor = Some("older".into());
        app.sessions[0].invalidate_history();
        let list = resume_and_request_shells(&mut app, latest);
        app.apply(Event::Completed(list, Ok(Reply::Shells(build))));
        let first = app.commands().pop().unwrap();
        assert!(matches!(first.1, Command::History(_, None)));
        app.apply(opencode("shell.deleted", json!({"id":"sh_build"})));
        assert!(app.sessions[0].shells.is_empty());
        assert!(app.commands().is_empty());

        let result = completion("cargo test", "durable output", 0);
        if change_owner {
            app.sessions[0].remote_id = Some("replacement".into());
            app.apply(Event::Completed(
                first.0,
                Ok(Reply::History(page(vec![result]))),
            ));
            assert_eq!(
                entry_outcome(
                    app.sessions[0]
                        .conversation
                        .shell_result("sh_build")
                        .unwrap()
                ),
                Outcome::Unknown
            );
        } else {
            app.older(0);
            let older = app.commands();
            assert!(
                matches!(&older[..], [(_, Command::History(_, Some(cursor)))] if cursor == "older")
            );
            app.apply(Event::Completed(first.0, Ok(Reply::History(page(vec![])))));
            let commands = app.commands();
            assert!(
                matches!(&commands[..], [(_, Command::History(key, None))] if key.id == "session-0")
            );
            app.apply(Event::Completed(
                commands[0].0,
                Ok(Reply::History(page(vec![result]))),
            ));
            assert!(app.sessions[0].loading());
            app.apply(Event::Completed(
                older[0].0,
                Ok(Reply::History(page(vec![]))),
            ));
            let conversation = &app.sessions[0].conversation;
            assert_eq!(
                conversation.shell_result("sh_build").unwrap().output,
                "durable output"
            );
            assert_eq!(
                entry_outcome(conversation.shell_result("sh_check").unwrap()),
                Outcome::Unknown
            );
        }
        app.poll_shells(0);
        assert!(app.commands().is_empty());
    }
}

#[test]
fn changed_or_disconnected_owners_reject_shell_updates_and_old_controls() {
    for disconnect in [false, true] {
        let mut app = running();
        let read = request(&mut app, false);
        app.poll_shells(0);
        let list = app.commands().pop().unwrap().0;
        if disconnect {
            app.sessions[0].disconnected = true;
        } else {
            app.sessions[0].remote_id = Some("other".into());
        }
        app.apply(Event::Completed(list, Ok(Reply::Shells(vec![]))));
        app.apply(Event::Completed(
            read,
            Ok(Reply::Task(TaskReply::ShellEnded(
                ShellEnd::Released,
                "wrong".into(),
            ))),
        ));
        app.task(task(true));
        assert!(app.commands().is_empty());
        assert_eq!(app.sessions[0].shells.len(), 1);
        assert!(app.sessions[0]
            .conversation
            .shell_result("sh_build")
            .is_none());
        assert!(app.services.checkouts["/project"].shell_output.is_empty());
    }
}

fn resume_and_request_shells(
    app: &mut Workspace,
    history: caelum_protocol::SessionHistoryPage,
) -> u64 {
    app.refresh(0);
    let resume = app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Resume(_)))
        .unwrap()
        .0;
    let summary = Summary {
        key: app.sessions[0].key().unwrap(),
        title: "test".into(),
        updated_at: None,
        working: false,
        parent_id: None,
        options: Options::default(),
    };
    app.apply(Event::Completed(
        resume,
        Ok(Reply::Resumed(summary, Box::new(history))),
    ));
    app.commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Shells(_)))
        .unwrap()
        .0
}

#[test]
fn resume_history_retires_live_commands_before_a_stale_list_and_preserves_missing_output() {
    let mut app = running();
    let read = request(&mut app, false);
    app.apply(Event::Completed(
        read,
        Ok(Reply::Task(TaskReply::Shell("cached".into()))),
    ));
    let shells = app.sessions[0].shells.clone();
    let list = resume_and_request_shells(&mut app, page(vec![completion("cargo test", "", 0)]));
    assert!(app.sessions[0].shells.is_empty());
    app.apply(Event::Completed(list, Ok(Reply::Shells(shells))));
    assert!(app.sessions[0].shells.is_empty());
    let result = app.sessions[0]
        .conversation
        .shell_result("sh_build")
        .unwrap();
    assert_eq!(result.output, "cached");
    assert_eq!(entry_outcome(result), Outcome::Success);
}

#[test]
fn scoped_exit_and_modern_inbox_result_merge_without_losing_a_failure_or_literal_markup() {
    let mut app = running();
    app.apply(opencode(
        "shell.deleted",
        json!({"id":"sh_build","sessionID":"session-1"}),
    ));
    assert_eq!(app.sessions[0].shells.len(), 1);
    app.apply(opencode(
        "shell.exited",
        json!({"id":"sh_build","status":"exited","exit":101}),
    ));
    assert!(app.sessions[0].shells.is_empty());
    let command = "printf '%s' \"café > file\"\ncargo test";
    let output = "  nested\n</background-result>\n";
    let mut payload = completion(command, "", 0);
    payload["metadata"]["jobID"] = "job_build".into();
    payload["metadata"]["exit"] = json!(null);
    payload["text"] = format!("<background-result kind=\"shell\" id=\"job_build\" state=\"completed\" command=\"{command}\">\n{output}\n</background-result>").into();
    app.apply(opencode("session.inbox.enqueued", json!({
        "sessionID":"session-0", "inboxID":"msg_done", "item":{"type":"synthetic","payload":payload}
    })));
    let result = app.sessions[0]
        .conversation
        .shell_result("sh_build")
        .unwrap();
    assert_eq!(result.output, output);
    assert_eq!(entry_outcome(result), Outcome::Failure);
    assert_eq!(result.metadata["exit"], 101);
    assert_eq!(app.sessions[0].conversation.entries.len(), 1);

    let mut restored = Conversation::default();
    restored.history(Provider::OpenCode, &[payload], false);
    let result = restored.shell_result("sh_build").unwrap();
    assert_eq!(result.output, output);
    assert_eq!(entry_outcome(result), Outcome::Unknown);
}

#[test]
fn shell_metadata_does_not_mistake_a_completed_job_for_a_successful_process() {
    for (key, value, outcome) in [
        ("timeout", json!(true), Outcome::Failure),
        ("signal", json!("SIGTERM"), Outcome::Failure),
        ("killed", json!(true), Outcome::Interrupted),
        ("exit", json!(null), Outcome::Unknown),
    ] {
        let mut app = running();
        let mut result = completion("cargo test", "tail", 0);
        result["metadata"][key] = value;
        app.apply(opencode("session.inbox.enqueued", json!({
            "sessionID":"session-0", "inboxID":"msg_done", "item":{"type":"synthetic","payload": result}
        })));
        assert!(app.sessions[0].shells.is_empty());
        let result = app.sessions[0]
            .conversation
            .shell_result("sh_build")
            .unwrap();
        assert_eq!(entry_outcome(result), outcome);
    }
}

#[test]
fn a_queued_stop_cannot_outlive_the_owners_completed_inbox_result() {
    let mut app = running();
    app.refresh_inbox(0);
    let inbox = app.commands().pop().unwrap().0;
    app.task(task(true));
    let queued = |owner, exit| {
        json!({
            "sessionID":owner, "type":"synthetic", "payload":completion("cargo test","result",exit)
        })
    };
    app.apply(Event::Completed(
        inbox,
        Ok(Reply::Inbox(vec![
            queued("session-0", 0),
            queued("another", 1),
        ])),
    ));
    assert!(app.sessions[0].shells.is_empty());
    assert!(!app.services.busy(&task(true)));
    assert!(!app
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Task(Task::Shell { .. }))));
    let result = app.sessions[0]
        .conversation
        .shell_result("sh_build")
        .unwrap();
    assert_eq!(entry_outcome(result), Outcome::Success);
}

use super::*;

#[test]
fn peaceful_mode_hides_tools_and_reasoning_but_keeps_conversation() {
    let user = Entry::new("u".into(), EntryKind::User, "Hello".into(), true);
    let assistant = Entry::new("a".into(), EntryKind::Assistant, "Result".into(), true);
    let tool = Entry::new("t".into(), EntryKind::Tool, "cargo test".into(), true);
    let reasoning = Entry::new("r".into(), EntryKind::Reasoning, "Thinking".into(), true);
    let compaction = Entry::new("c".into(), EntryKind::Compaction, String::new(), true);
    let status = Entry::new("s".into(), EntryKind::Status, "Connected".into(), true);

    for entry in [&user, &assistant, &tool, &reasoning, &compaction, &status] {
        assert!(entry_visible_in_mode(entry, false));
    }

    assert!(entry_visible_in_mode(&user, true));
    assert!(entry_visible_in_mode(&assistant, true));
    assert!(!entry_visible_in_mode(&tool, true));
    assert!(!entry_visible_in_mode(&reasoning, true));
    assert!(entry_visible_in_mode(&compaction, true));
    assert!(entry_visible_in_mode(&status, true));
}

#[test]
fn completion_time_requires_a_recorded_end_not_a_synthetic_now() {
    let mut entry = Entry::new("a".into(), EntryKind::Assistant, "Done".into(), true);
    entry.started_at = Some(1_000);
    assert_eq!(completed_at(&entry), None);
    entry.metadata = serde_json::json!({"ended": 12_000});
    assert_eq!(completed_at(&entry), Some(12_000));
    entry.metadata = serde_json::json!({"outputEndedAt": 15_000});
    assert_eq!(completed_at(&entry), Some(15_000));
    entry.metadata = serde_json::json!({"ended": 0});
    assert_eq!(completed_at(&entry), None);
}

#[test]
fn relative_time_stays_quiet_and_never_reports_a_future_clock() {
    assert_eq!(relative(10_000, 9_000), "now");
    assert_eq!(relative(0, 30_000), "now");
    assert_eq!(relative(0, 120_000), "2m ago");
    assert_eq!(relative(0, 7_200_000), "2h ago");
    assert_eq!(relative(0, 172_800_000), "2d ago");
    assert_eq!(relative(0, 1_209_600_000), "2w ago");
}

#[test]
fn steering_requires_matching_recorded_turn_windows() {
    let mut first = Entry::new("first".into(), EntryKind::Assistant, "Work".into(), true);
    first.metadata = serde_json::json!({"outputStartedAt": 1_000, "outputEndedAt": 119_000});
    let mut answer = Entry::new("answer".into(), EntryKind::Assistant, "Done".into(), true);
    answer.metadata = serde_json::json!({"outputStartedAt": 1_000, "outputEndedAt": 130_000});
    let mut follow_up = Entry::new("steer".into(), EntryKind::User, "Also lint".into(), true);
    follow_up.started_at = Some(119_500);
    let entries = vec![
        Entry::new("u1".into(), EntryKind::User, "Build".into(), true),
        first.clone(),
        follow_up.clone(),
        answer,
    ];
    assert!(steering(&entries, 2));
    assert_eq!(turn_start(&entries, 3), Some(0));

    // A normal next turn starts after the previous response window closed.
    follow_up.started_at = Some(140_000);
    let mut next = Entry::new("next".into(), EntryKind::Assistant, "Next".into(), true);
    next.metadata = serde_json::json!({"outputStartedAt": 140_000, "outputEndedAt": 160_000});
    let entries = vec![
        Entry::new("u1".into(), EntryKind::User, "Build".into(), true),
        first,
        follow_up,
        next,
    ];
    assert!(!steering(&entries, 2));
    assert_eq!(turn_start(&entries, 3), Some(2));

    // Old histories without the repeated timing stay unlabelled.
    let mut old = Entry::new("old".into(), EntryKind::User, "Next".into(), true);
    old.started_at = Some(140_000);
    let entries = vec![
        Entry::new("u1".into(), EntryKind::User, "Build".into(), true),
        Entry::new("a2".into(), EntryKind::Assistant, "Done".into(), true),
        old,
    ];
    assert!(!steering(&entries, 2));
}

#[test]
fn peaceful_mode_keeps_failed_exit_only_and_interrupted_tools_visible() {
    let mut exit_only = Entry::new("exit".into(), EntryKind::Tool, String::new(), true);
    exit_only.name = "bash".into();
    exit_only.metadata = serde_json::json!({"exit": 1});
    assert_eq!(entry_outcome(&exit_only), Outcome::Failure);
    assert!(entry_visible_in_mode(&exit_only, false));
    assert!(entry_visible_in_mode(&exit_only, true));

    let mut failed_reasoning =
        Entry::new("think".into(), EntryKind::Reasoning, "Check".into(), true);
    failed_reasoning.error = "The provider stopped mid-thought".into();
    assert!(entry_visible_in_mode(&failed_reasoning, true));

    let mut conversation = crate::application::Conversation::default();
    conversation.history(
        crate::application::Provider::Codex,
        &[serde_json::json!({"status":"completed","items":[
            {"id":"run","type":"commandExecution","command":"cargo test","status":"cancelled"}
        ]})],
        false,
    );
    let interrupted = conversation
        .entries
        .iter()
        .find(|entry| entry.kind() == EntryKind::Tool)
        .unwrap();
    assert_eq!(entry_outcome(interrupted), Outcome::Interrupted);
    assert!(entry_visible_in_mode(interrupted, true));
}

#[test]
fn raw_patches_and_clipped_descriptions_keep_their_full_copyable_text() {
    let mut entry = Entry::new("edit".into(), EntryKind::Tool, String::new(), true);
    entry.name = "edit".into();
    let heading = "界".repeat(180);
    entry.input = format!("{heading}\n-old\n+new");
    let row = ToolCall::from_entry(&entry);
    assert_eq!(row.summary, heading);
    assert_eq!(row.patch, entry.input);
    assert!(Tool::from_entry(&entry, 0).input.is_empty());

    let description = format!("{heading} continued");
    entry.input = serde_json::json!({"description":description,"path":"a.rs"}).to_string();
    let tool = Tool::from_entry(&entry, 0);
    assert_eq!(tool.summary, heading);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&tool.input).unwrap(),
        serde_json::json!({"description":description})
    );
    assert!(ToolCall::from_entry(&entry).arguments.is_empty());
}

#[test]
fn streamed_shell_output_is_borrowed_until_it_needs_sanitizing() {
    let mut entry = Entry::new("run".into(), EntryKind::Tool, String::new(), false);
    entry.name = "bash".into();
    entry.output = "one\ntwo".into();
    let call = ToolCall::from_entry(&entry);
    assert!(matches!(
        call.result(&entry, 0).output,
        std::borrow::Cow::Borrowed("one\ntwo")
    ));
    entry.output = r#"<shell id="private" status="done">ok</shell>"#.into();
    assert_eq!(
        call.result(&entry, 0).output,
        r#"<shell status="done">ok</shell>"#
    );
    entry.error = r#"{"type":"tool.error","message":"details"}"#.into();
    let failed = call.result(&entry, 0);
    assert_eq!(failed.outcome, Outcome::Failure);
    assert!(failed.error.is_empty());
    assert_eq!(failed.output, Tool::from_entry(&entry, 0).output);
}

#[test]
fn excerpts_count_collapsed_spaces_and_unicode_before_adding_an_ellipsis() {
    let prefix = "界".repeat(179);
    assert_eq!(
        excerpt(&format!("{prefix} \t\n word")),
        format!("{prefix}…")
    );
    assert_eq!(excerpt(&format!(" {prefix}é  \n")), format!("{prefix}é"));
    assert_eq!(excerpt(&format!("{prefix}éa")), format!("{prefix}é…"));
    assert_eq!(excerpt("  one\u{2003}\n two  three "), "one two three");
    assert_eq!(excerpt("\n \t"), "");
}

#[test]
fn an_attachment_keeps_an_otherwise_hidden_prompt_visible() {
    let hidden = "<system-reminder>hidden</system-reminder>";
    let mut user = Entry::new("u".into(), EntryKind::User, hidden.into(), true);
    assert!(!entry_visible(&user));
    let image =
        crate::application::Attachment::image("shot.png".into(), b"\x89PNG\r\n\x1a\n").unwrap();
    user.text = crate::application::composer::with_context(hidden, &[image]);
    assert!(entry_visible(&user));
    assert!(entry_text(&user).is_empty());
}

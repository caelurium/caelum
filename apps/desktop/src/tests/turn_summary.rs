use super::*;

#[test]
fn recorded_turn_summary_expands_files_and_diffs_without_navigating_live_changes() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));

    assert!(rt.find("turn-summary-0-reply").is_some());
    assert!(rt.find("turn-summary-toggle-0-reply").is_some());
    assert!(rt.find("turn-summary-file-0-reply-0").is_none());

    reveal(&mut rt, "turn-summary-toggle-0-reply");
    click(&mut rt, "turn-summary-toggle-0-reply");
    assert!(rt.find("turn-summary-file-0-reply-0").is_some());
    assert!(rt.find("turn-summary-file-0-reply-1").is_some());
    assert!(rt.find("turn-summary-file-0-reply-2").is_some());

    reveal(&mut rt, "turn-summary-file-0-reply-0");
    click(&mut rt, "turn-summary-file-0-reply-0");
    assert!(rt.find("turn-summary-diff-0-reply-0").is_some());
    assert_eq!(
        crate::live::live(&rt.state).panels.screen,
        crate::panels::Screen::Conversation
    );
    assert!(rt.find("changes-diff").is_none());

    reveal(&mut rt, "turn-summary-file-0-reply-0");
    click(&mut rt, "turn-summary-file-0-reply-0");
    assert!(rt.find("turn-summary-diff-0-reply-0").is_none());
    assert!(rt.find("turn-summary-file-0-reply-0").is_some());
}

#[test]
fn only_the_last_response_of_a_turn_owns_the_summary_strip() {
    let mut rt = design_runtime("turn-summary", (1280.0, 900.0));
    rt.update(|s, _| {
        crate::live::live_mut(s).app.sessions[0]
            .conversation
            .entries
            .push(caelum_core::application::Entry::new(
                "extra".into(),
                caelum_core::application::EntryKind::Assistant,
                "One more response.".into(),
                true,
            ));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-summary-0-extra").is_some());
    assert!(rt.find("turn-summary-0-reply").is_none());
}

#[test]
fn one_file_stays_as_a_direct_row_without_a_redundant_header() {
    let rt = design_runtime("turn-summary-compact", (1280.0, 900.0));
    assert!(rt.find("turn-summary-0-reply").is_some());
    assert!(rt.find("turn-summary-toggle-0-reply").is_none());
    assert!(rt.find("turn-summary-file-0-reply-0").is_some());
    assert!(rt.find("turn-summary-file-0-reply-1").is_none());
}

#[test]
fn turn_summary_is_absent_without_recorded_edits_or_checks() {
    let rt = design_runtime("messages", (1280.0, 900.0));
    assert!(rt.elements().into_iter().all(|element| {
        element
            .key
            .as_deref()
            .is_none_or(|key| !key.starts_with("turn-summary-"))
    }));
}

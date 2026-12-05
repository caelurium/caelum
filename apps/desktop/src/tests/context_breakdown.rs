use super::*;
use caelum_core::application::{Entry, EntryKind, Provider};
use serde_json::json;

#[test]
fn context_inspector_preserves_the_composer_jumps_to_item_and_starts_fresh_with_summary() {
    let mut rt = design_runtime("composer-long", (1280.0, 900.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let session = &mut l.app.sessions[0];
        let mut tool = Entry::new("big-tool".into(), EntryKind::Tool, String::new(), true);
        tool.name = "read_file".into();
        tool.input = "crates/caelum-core/src/application/conversation.rs".into();
        tool.output = "line\n".repeat(1_000);
        session.conversation.entries.push(tool);
        session.conversation.apply(
            Provider::Codex,
            "thread/tokenUsage/updated",
            &json!({
                "tokenUsage": {
                    "modelContextWindow": 200_000,
                    "last": {
                        "totalTokens": 160_000,
                        "inputTokens": 150_000,
                        "cachedInputTokens": 110_000,
                        "outputTokens": 10_000,
                        "reasoningOutputTokens": 2_000
                    }
                }
            }),
        );
    });
    advance(&mut rt, 0.2);

    assert!(rt.find("context-usage").is_some());
    assert!(rt.find("context-breakdown").is_none());

    click(&mut rt, "context-usage");
    advance(&mut rt, 0.2);
    assert!(rt.find("context-breakdown").is_some());
    assert!(rt.state.live.as_ref().unwrap().panels.modal().is_none());
    fill(&mut rt, "live-draft-0", "Keep drafting");
    assert!(rt.find("context-item-0-big-tool").is_some());
    assert!(rt.find("context-action-fresh").is_some());

    click(&mut rt, "context-item-0-big-tool");
    advance(&mut rt, 0.2);
    assert!(rt.find("context-breakdown").is_none());
    assert!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .expanded
            .contains(&(0, "big-tool".into()))
    );

    let initial_sessions = rt.state.live.as_ref().unwrap().app.sessions.len();
    click(&mut rt, "context-usage");
    advance(&mut rt, 0.2);
    click(&mut rt, "context-action-fresh");
    advance(&mut rt, 0.2);

    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.app.sessions.len(), initial_sessions + 1);
    let selected = l.app.selected.expect("new session selected");
    assert_eq!(selected, initial_sessions);
    assert!(
        l.drafts[selected]
            .text
            .contains("Continue from the previous session summary")
    );
}

#[test]
fn empty_session_hides_unreported_context_pill() {
    let mut rt = design_runtime("composer-empty", (1280.0, 900.0));
    rt.update(|s, _| {
        let session = &mut s.live.as_mut().unwrap().app.sessions[0];
        session.conversation.entries.clear();
        session.conversation.used_tokens = None;
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("context-usage").is_none());

    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.sessions[0]
            .conversation
            .entries
            .push(Entry::new(
                "msg-1".into(),
                EntryKind::User,
                "Hello".into(),
                true,
            ));
    });
    advance(&mut rt, 0.2);
    let pill = element(&rt, "context-usage");
    assert!((pill.rect[3] - 28.0).abs() <= 0.5);
}

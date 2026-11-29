use super::*;
use caelum_core::application::{Entry, EntryKind};
use serde_json::json;

#[test]
fn clicking_turn_duration_opens_latency_breakdown_popover() {
    let mut rt = design_runtime("composer-options", (1280.0, 900.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let session = &mut l.app.sessions[0];
        session.conversation.entries.clear();
        session.conversation.entries.push(Entry::new(
            "u1".into(),
            EntryKind::User,
            "Run checks".into(),
            true,
        ));
        let mut tool = Entry::new("t1".into(), EntryKind::Tool, String::new(), true);
        tool.name = "cargo".into();
        tool.input = "cargo test".into();
        tool.started_at = Some(2_000);
        tool.metadata = json!({ "ended": 12_000 });
        session.conversation.entries.push(tool);
        let mut assistant =
            Entry::new("a1".into(), EntryKind::Assistant, "All green.".into(), true);
        assistant.started_at = Some(12_000);
        assistant.metadata = json!({
            "outputStartedAt": 1_000,
            "outputEndedAt": 15_000,
            "outputDurationMs": 14_000,
            "ended": 15_000
        });
        session.conversation.entries.push(assistant);
    });
    advance(&mut rt, 0.8);

    assert!(rt.find("output-details-0-a1").is_some());
    assert!(rt.find("turn-latency-popover").is_none());

    click(&mut rt, "output-details-0-a1");
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-latency-popover").is_some());

    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-latency-popover").is_none());
}

use super::*;

#[test]
fn timing_expands_at_its_response_and_keeps_the_composer_usable() {
    let mut rt = design_runtime("turn-timing", (1280.0, 900.0));

    assert!(rt.find("output-details-0-reply").is_some());
    assert!(rt.find("turn-timing-0-reply").is_none());

    click(&mut rt, "output-details-0-reply");
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-timing-0-reply").is_some());
    fill(&mut rt, "live-draft-0", "Keep drafting");
    assert!(rt.find("turn-timing-0-reply").is_some());

    rt.update(|s, tx| {
        crate::live::live_mut(s).app.sessions[0]
            .conversation
            .set_working(true);
        tx.focus("output-details-0-reply", true);
    });
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find("turn-timing-0-reply").is_none());
    assert!(!crate::live::live(&rt.state).app.sessions[0].stopping());
}

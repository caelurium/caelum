use super::*;
use caelum_core::application::{
    Attachment, AttachmentKind, Command, Event, Reply, Task, TaskReply,
};

const URL: &str = "https://github.com/example/repo/issues/7#issuecomment-1";

fn request(rt: &mut Runtime<Workspace>, source: &str) -> u64 {
    rt.state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .into_iter()
        .find_map(|(id, cmd)| {
            matches!(cmd, Command::Task(Task::HydratePaste { text, .. }) if text == source)
                .then_some(id)
        })
        .expect("paste started hydration")
}

fn finish(rt: &mut Runtime<Workspace>, id: u64) {
    let mut a = Attachment::new(
        "Issue · example/repo#7 · Example".into(),
        "Captured issue discussion".into(),
        None,
        false,
    );
    a.id = "issue-chip".into();
    a.kind = AttachmentKind::Paste;
    rt.update(|s, _| {
        s.live.as_mut().unwrap().apply(Event::Completed(
            id,
            Ok(Reply::Task(TaskReply::Hydrated(a))),
        ))
    });
    advance(rt, 0.2);
}

#[test]
fn paste_replaces_only_the_selected_span_and_previews_the_snapshot() {
    let mut rt = design_runtime("composer-empty", (800.0, 620.0));
    let before = "Review café: ";
    fill(
        &mut rt,
        "live-draft-0",
        &format!("{before}replace me later"),
    );
    rt.update(|s, _| {
        s.live.as_mut().unwrap().drafts[0]
            .set_selection(before.len(), before.len() + "replace me".len())
    });
    rt.paste(URL);
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        format!("{before}{URL} later")
    );
    let id = request(&mut rt, URL);
    assert!(rt.find(&format!("paste-loading-{id}")).is_some());
    assert!(rt.find("github-mark").is_some());
    assert!(element(&rt, "send").focusable);
    rt.update(|s, _| {
        let draft = &mut s.live.as_mut().unwrap().drafts[0];
        draft.set_caret(draft.text.len());
    });
    rt.paste(" today");
    advance(&mut rt, 0.1);
    finish(&mut rt, id);
    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.drafts[0].text, format!("{before} later today"));
    assert_eq!(l.drafts[0].focus, l.drafts[0].text.len());
    assert!(rt.find(&format!("paste-loading-{id}")).is_none());
    assert!(rt.find("github-mark").is_some());
    click(&mut rt, "composer-attachment-issue-chip");
    assert_eq!(
        element(&rt, "attachment-preview-text").text.as_deref(),
        Some("Captured issue discussion")
    );
    key(&mut rt, Key::Escape, Mods::default());
    click(&mut rt, "restore-paste-issue-chip");
    let l = rt.state.live.as_ref().unwrap();
    assert!(l.app.sessions[0].attachments.is_empty());
    assert_eq!(l.drafts[0].text, format!("{before}{URL} later today"));
    assert!(l.app.sessions[0].loading_pastes().next().is_none());
}

#[test]
fn keep_failure_and_send_during_hydration_all_preserve_the_plain_paste() {
    let mut rt = design_runtime("composer-empty", (1280.0, 900.0));
    fill(&mut rt, "live-draft-0", URL);
    let kept = request(&mut rt, URL);
    click(&mut rt, &format!("keep-paste-{kept}"));
    finish(&mut rt, kept);
    assert!(rt.find(&format!("paste-loading-{kept}")).is_none());
    assert_eq!(rt.state.live.as_ref().unwrap().drafts[0].text, URL);
    fill(&mut rt, "live-draft-0", URL);
    let failed = request(&mut rt, URL);
    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .apply(Event::Completed(failed, Err("GitHub is offline".into())))
    });
    advance(&mut rt, 0.1);
    assert!(rt.find("attachment-error-0-0").is_some());
    assert_eq!(rt.state.live.as_ref().unwrap().drafts[0].text, URL);
    fill(&mut rt, "live-draft-0", URL);
    let late = request(&mut rt, URL);
    click(&mut rt, "send");
    assert!(rt.state.live.as_ref().unwrap().drafts[0].text.is_empty());
    fill(&mut rt, "live-draft-0", URL);
    finish(&mut rt, late);
    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.drafts[0].text, URL);
    assert!(l.app.sessions[0].attachments.is_empty());
    assert!(l.app.sessions[0].loading_pastes().next().is_some());
}

#[test]
fn multiline_paste_tracks_the_editors_newlines_and_stays_with_its_session() {
    let mut rt = design_runtime("composer-empty", (1280.0, 900.0));
    let trace = "Traceback (most recent call last):\r\n  File \"app.py\", line 2, in main\r\nValueError: example";
    fill(&mut rt, "live-draft-0", trace);
    let id = request(&mut rt, &trace.replace("\r\n", "\n"));
    assert!(rt.find("stack-trace").is_some());
    click(&mut rt, "live-session-1");
    fill(&mut rt, "live-draft-1", "Keep writing here");
    finish(&mut rt, id);
    let l = rt.state.live.as_ref().unwrap();
    assert!(l.drafts[0].text.is_empty());
    assert_eq!(l.app.sessions[0].attachments.len(), 1);
    assert!(l.app.sessions[1].attachments.is_empty());
    assert_eq!(l.drafts[1].text, "Keep writing here");
    assert!(element(&rt, "live-draft-1").focused);
}

use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::Command;
use caelum_protocol::GitHubPullRequest;

const PROJECT: &str = "/projects/caelum";

fn clear_changes(rt: &mut Runtime<Workspace>) {
    rt.update(|s, _| {
        live_mut(s)
            .app
            .services
            .checkouts
            .get_mut(PROJECT)
            .unwrap()
            .git
            .as_mut()
            .unwrap()
            .changes
            .clear();
    });
}

fn requested_changes(rt: &mut Runtime<Workspace>, branch: &str) -> GitHubPullRequest {
    let pr = GitHubPullRequest {
        number: 42,
        title: "Keep starters scoped to the checkout".into(),
        url: "https://github.com/example/caelum/pull/42".into(),
        is_draft: false,
        base_ref_name: "main".into(),
        review_decision: Some("CHANGES_REQUESTED".into()),
        summary: None,
    };
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app
            .services
            .record_discovered_pull_request(PROJECT, branch, pr.url.clone());
        l.app
            .services
            .checkouts
            .get_mut(PROJECT)
            .unwrap()
            .pull_requests
            .push(pr.clone());
    });
    advance(rt, 0.2);
    pr
}

#[test]
fn home_starter_fills_the_draft_without_sending() {
    let mut rt = design_runtime("home", (800.0, 620.0));
    assert!(rt.find("home-starter-0").is_some());
    let sessions = live(&rt.state).app.sessions.len();

    click(&mut rt, "home-starter-0");

    let l = live(&rt.state);
    assert!(!l.home.editor.text.is_empty());
    assert_eq!(l.app.home.draft.text, l.home.editor.text);
    assert_eq!(l.app.sessions.len(), sessions);
    assert_eq!(l.app.selected, None);
    assert!(element(&rt, "home-draft").focused);
    assert!(
        !live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, command)| matches!(command, Command::Start(..) | Command::Send(..)))
    );
}

#[test]
fn home_starters_hide_without_moving_the_editor_or_send() {
    for size in [(800., 620.), (1280., 1000.)] {
        let mut rt = design_runtime("home", size);
        assert!(rt.find("home-starter-0").is_some());
        assert!(rt.find("home-open-folder").is_none());
        let controls =
            |rt: &Runtime<Workspace>| ["home-draft", "home-send"].map(|key| element(rt, key).rect);
        let before = controls(&rt);
        fill(&mut rt, "home-draft", "Keep this draft");
        advance(&mut rt, 0.4);
        assert!(rt.find("home-starter-0").is_none());
        assert_eq!(controls(&rt), before);
    }
}

#[test]
fn home_starters_hide_without_trusted_checkout_evidence() {
    let mut rt = design_runtime("home", (800.0, 620.0));
    assert!(rt.find("home-starter-0").is_some());
    rt.update(|s, _| {
        live_mut(s)
            .app
            .services
            .checkouts
            .get_mut(PROJECT)
            .unwrap()
            .git = None;
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("home-starter-0").is_none());

    let mut rt = design_runtime("home", (800.0, 620.0));
    rt.update(|s, _| {
        live_mut(s)
            .app
            .services
            .checkouts
            .get_mut(PROJECT)
            .unwrap()
            .git
            .as_mut()
            .unwrap()
            .project_path = "/somewhere-else".into();
    });
    advance(&mut rt, 0.2);
    assert!(
        rt.find("home-starter-0").is_none(),
        "another checkout's changes must not leak into Home"
    );
}

#[test]
fn empty_session_starter_fills_that_sessions_draft_without_sending() {
    let mut rt = design_runtime("empty", (800.0, 620.0));
    assert!(rt.find("live-0-starter-0").is_some());
    let sessions = live(&rt.state).app.sessions.len();

    click(&mut rt, "live-0-starter-0");

    let l = live(&rt.state);
    assert!(!l.drafts[0].text.is_empty());
    assert_eq!(l.app.sessions[0].draft, l.drafts[0].text);
    assert_eq!(l.app.sessions.len(), sessions);
    assert_eq!(l.app.selected, Some(0));
    assert!(element(&rt, "live-draft-0").focused);
    assert!(
        !live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, command)| matches!(command, Command::Start(..) | Command::Send(..)))
    );
}

#[test]
fn session_starters_hide_for_drafts_and_split_panes() {
    let mut rt = design_runtime("empty", (800.0, 620.0));
    fill(&mut rt, "live-draft-0", "Keep this draft");
    assert!(rt.find("live-0-starter-0").is_none());

    let mut rt = design_runtime("empty", (1280.0, 1000.0));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.window_width.set(1400.0);
        l.split.push_pane(
            crate::split::SecondaryPane::Session(1),
            crate::split::SplitOrientation::Vertical,
        );
    });
    advance(&mut rt, 0.2);
    assert!(element(&rt, "split-transcript-1").visible[2] > 0.0);
    assert!(
        rt.find("live-0-starter-0").is_none() && rt.find("live-1-starter-0").is_none(),
        "a visible split keeps both empty states free of checkout starters"
    );
}

#[test]
fn narrow_home_fits_feedback_and_change_starters_on_one_row() {
    let mut rt = design_runtime("home", (800.0, 620.0));
    requested_changes(&mut rt, "main");

    let feedback = element(&rt, "home-starter-0");
    let changes = element(&rt, "home-starter-1");
    assert_eq!(feedback.label.as_deref(), Some("Address PR #42 feedback"));
    assert_eq!(changes.label.as_deref(), Some("Review uncommitted changes"));
    assert!(feedback.rect[2] > 0.0 && changes.rect[2] > 0.0);
    assert!((feedback.rect[1] - changes.rect[1]).abs() < 1.0);
    assert!(feedback.rect[0] >= 0.0);
    assert!(feedback.rect[0] + feedback.rect[2] <= changes.rect[0]);
    assert!(changes.rect[0] + changes.rect[2] <= 800.0);
}

#[test]
fn checkout_feedback_starters_require_the_current_branch() {
    let mut rt = design_runtime("empty", (800.0, 620.0));
    clear_changes(&mut rt);
    let pr = requested_changes(&mut rt, "main");
    assert!(rt.find("live-0-starter-0").is_some());
    assert!(
        rt.elements().iter().any(|element| {
            element.key.as_deref() == Some("live-0-starter-0")
                && element.label.as_deref() == Some(&format!("Address PR #{} feedback", pr.number))
        }),
        "the current branch's requested changes should be offered"
    );

    let mut rt = design_runtime("empty", (800.0, 620.0));
    clear_changes(&mut rt);
    requested_changes(&mut rt, "unrelated");
    assert!(
        rt.find("live-0-starter-0").is_none(),
        "another branch's feedback must not leak into the checkout"
    );
}

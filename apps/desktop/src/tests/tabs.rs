use super::*;
use crate::live::{live, live_mut};

fn tab(rt: &Runtime<Workspace>, index: usize) -> Option<ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(&format!("t-draft-{index}")))
}

#[test]
fn open_threads_are_a_stable_working_set_not_the_recents_feed() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    assert!(rt.find("workspace-titlebar").is_some());
    assert!(tab(&rt, 0).is_some(), "the selected session starts open");
    assert!(tab(&rt, 1).is_none(), "unopened recents stay out");

    reveal(&mut rt, "live-session-1");
    click(&mut rt, "live-session-1");
    assert!(tab(&rt, 0).is_some());
    assert!(tab(&rt, 1).is_some());
    let first = tab(&rt, 0).unwrap().rect[0];
    click(&mut rt, "live-session-2");
    assert!(tab(&rt, 1).is_some());
    // Opening a later thread appends; it never reorders the set by recency.
    assert_eq!(tab(&rt, 0).unwrap().rect[0], first);
}

#[test]
fn closing_a_thread_tab_keeps_its_draft_and_work_and_does_not_archive() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    click(&mut rt, "live-session-1");
    fill(&mut rt, "live-draft-1", "Keep this open thread draft");
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[1].conversation.set_working(true);
    });
    advance(&mut rt, 0.1);
    assert!(tab(&rt, 1).is_some());

    rt.update(|s, _| crate::ui::tabs::close(s, "draft-1"));
    advance(&mut rt, 0.2);

    assert!(tab(&rt, 1).is_none());
    assert_eq!(live(&rt.state).app.selected, Some(0), "focus falls back");
    let session = &live(&rt.state).app.sessions[1];
    assert_eq!(session.draft, "Keep this open thread draft");
    assert!(!session.archived());
    assert!(session.working());
}

#[test]
fn new_thread_reuses_the_active_providers_draft_when_the_default_changes() {
    use caelum_core::application::Provider;

    let mut rt = live_runtime_size((1280.0, 1000.0));
    fill(&mut rt, "live-draft-0", "Keep the Codex draft");
    let sessions = live(&rt.state).app.sessions.len();
    click(&mut rt, "thread-tabs-new");
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert_eq!(live(&rt.state).app.sessions.len(), sessions);
    assert_eq!(
        live(&rt.state).drafts[0].text,
        "Keep the Codex draft",
        "a blank draft in the same scope is reused"
    );

    rt.update(|s, _| {
        live_mut(s).app.preferences.default_provider = Provider::OpenCode;
    });
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    let fresh = l.app.selected.unwrap();
    assert_eq!(fresh, 0);
    assert_eq!(l.app.sessions[fresh].scope.provider, Provider::Codex);
    assert_eq!(l.app.sessions[fresh].scope.project, "/project");
    assert_eq!(l.drafts[0].text, "Keep the Codex draft");
}

#[test]
fn titlebar_history_and_rail_visibility_follow_the_outer_window() {
    assert!(!crate::ui::rail::visible(1039.0));
    assert!(crate::ui::rail::visible(1040.0));
    assert!(crate::ui::rail::visible(1060.0));

    let mut narrow = live_runtime_size((800.0, 620.0));
    assert!(narrow.find("activity-rail").is_none());
    for key in [
        "workspace-titlebar",
        "rail-back",
        "rail-forward",
        "sidebar-toggle",
    ] {
        assert!(narrow.find(key).is_some(), "{key} stays reachable at 800");
    }
    reveal(&mut narrow, "live-session-1");
    click(&mut narrow, "live-session-1");
    reveal(&mut narrow, "live-session-2");
    click(&mut narrow, "live-session-2");
    click(&mut narrow, "rail-back");
    assert_eq!(live(&narrow.state).app.selected, Some(1));
    assert!(live(&narrow.state).panels.history.can_go_back());
    advance(&mut narrow, 0.35);
    click(&mut narrow, "rail-back");
    assert_eq!(live(&narrow.state).app.selected, Some(0));
    advance(&mut narrow, 0.35);
    click(&mut narrow, "rail-forward");
    assert_eq!(
        live(&narrow.state).app.selected,
        Some(1),
        "back kept the forward branch"
    );

    let wide = live_runtime_size((1039.0, 800.0));
    assert!(wide.find("activity-rail").is_none());
    let mut wide = wide;
    wide.set_viewport((1040.0, 800.0), 1.0);
    for _ in 0..4 {
        wide.frame(1.0 / 60.0);
    }
    let rail = element(&wide, "activity-rail");
    let divider = element(&wide, "activity-rail-divider");
    assert!(
        rail.rect[2] >= 43.0,
        "exactly 1040 outer points shows the rail"
    );
    assert!(
        divider.rect[1] >= element(&wide, "workspace-titlebar").rect[3] - 1.0,
        "rail divider starts below the titlebar and traffic lights"
    );
}

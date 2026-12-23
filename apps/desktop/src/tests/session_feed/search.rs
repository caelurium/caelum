use super::*;
use crate::live::{live, live_mut};

fn switch_to(rt: &mut Runtime<Workspace>, destination: &str) {
    click(rt, "open-launcher");
    click(rt, destination);
    advance(rt, 0.3);
}

#[test]
fn returning_to_projects_restores_the_list_even_when_selection_is_offscreen() {
    let mut rt = design_runtime("session-feed-colours", (800., 620.));
    click(&mut rt, "live-session-6");
    reveal(&mut rt, "thread-group-project-/projects/tools");
    advance(&mut rt, 0.3);
    let before = element(&rt, "thread-group-project-/projects/tools").rect[1];
    switch_to(&mut rt, "launch-general");
    switch_to(&mut rt, "launch-all-projects");
    let after = element(&rt, "thread-group-project-/projects/tools").rect[1];
    assert!((before - after).abs() < 1., "{before} -> {after}");
    assert_eq!(live(&rt.state).app.selected, Some(6));
}

#[test]
fn destinations_resume_drafts_and_scope_search_and_archives() {
    let mut rt = design_runtime("session-feed-colours", (800., 620.));
    fill(&mut rt, "live-draft-0", "Project draft");
    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "Workshop");
    assert!(rt.find("live-session-8").is_some());
    click(&mut rt, "open-launcher");
    fill(&mut rt, "launch-search", "General");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).app.selected, Some(8));
    assert!(rt.find("t-local-8").is_some());
    assert!(rt.find("session-search").is_none());
    assert_eq!(
        element(&rt, "sidebar-project-name").text.as_deref(),
        Some("General")
    );
    assert!(rt.find("live-session-0").is_none());
    assert!(rt.find("thread-group-today").is_some());
    fill(&mut rt, "live-draft-8", "Chat draft");
    click(&mut rt, "nav-home");
    advance(&mut rt, 0.3);
    assert!(rt.find("live-session-8").is_some());
    assert!(rt.find("t-local-8").is_none());
    click(&mut rt, "toggle-archived");
    switch_to(&mut rt, "launch-all-projects");
    let l = live(&rt.state);
    assert!(!l.panels.archived);
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.drafts[0].text, "Project draft");
    assert!(rt.find("t-local-8").is_none());
    click(&mut rt, "live-session-8");
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).drafts[8].text, "Chat draft");
    assert!(rt.find("t-local-8").is_some());
    click(&mut rt, "new-session");
    let app = &live(&rt.state).app;
    assert_ne!(app.selected, Some(8));
    assert!(app.sessions[app.selected.unwrap()].unbound);
}

#[test]
fn general_from_a_project_with_no_chats_starts_and_resumes_a_draft() {
    let mut rt = design_runtime("session-feed-current", (800., 620.));
    let before = live(&rt.state).app.sessions.len();
    switch_to(&mut rt, "launch-general");
    let l = live(&rt.state);
    assert!(l.showing_chats());
    assert_eq!(l.app.selected, Some(before));
    fill(&mut rt, &format!("live-draft-{before}"), "Keep this chat");
    click(&mut rt, "open-launcher");
    assert!(element(&rt, "launch-general").item_selected);
    assert!(rt.find("launch-all-projects").is_none());
    click(&mut rt, &launch_key("/projects/rune"));
    advance(&mut rt, 0.3);
    assert!(!live(&rt.state).showing_chats());
    switch_to(&mut rt, "launch-general");
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(before));
    assert_eq!(l.drafts[before].text, "Keep this chat");
    click(&mut rt, "nav-home");
    advance(&mut rt, 0.3);
    switch_to(&mut rt, &launch_key("/projects/rune"));
    assert_eq!(
        element(&rt, "sidebar-project-name").text.as_deref(),
        Some("rune")
    );
    assert_eq!(live(&rt.state).drafts[before].text, "Keep this chat");
}

#[test]
fn home_keeps_folded_projects_searchable_across_draft_destinations() {
    let mut rt = design_runtime("session-feed-colours", (1280., 1000.));
    let glance = "thread-group-project-/projects/glance";
    click(&mut rt, glance);
    click(&mut rt, "nav-home");
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "thread-group-project-").label.as_deref(),
        Some("General threads")
    );
    assert_eq!(element(&rt, glance).expanded, Some(false));
    assert!(rt.find("live-session-3").is_some());

    fill(&mut rt, "home-draft", "Keep this draft");
    click(&mut rt, "home-destination-trigger");
    click(&mut rt, &launch_key("/projects/rune"));
    advance(&mut rt, 0.3);
    assert_current_project(&rt, "rune", "/projects/rune");
    assert_eq!(element(&rt, glance).expanded, Some(false));
    assert!(rt.find("live-session-8").is_some());
    assert!(rt.find("live-session-0").is_some());

    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "glance");
    assert!(rt.find("live-session-6").is_some());
    assert_eq!(live(&rt.state).home.editor.text, "Keep this draft");
}

#[test]
fn session_search_navigates_distant_results_without_switching_until_enter() {
    let mut rt = design_runtime("session-feed-many", (800., 620.));
    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "historical rune");
    assert!(element(&rt, "live-session-6").item_selected);
    key(&mut rt, Key::Up, Mods::default());
    advance(&mut rt, 0.4);
    let last = element(&rt, "live-session-2005");
    assert!(last.item_selected && last.visible[3] > 0.);
    assert!(element(&rt, "session-search").focused);
    assert_eq!(live(&rt.state).app.selected, Some(0));
    rt.update(|s, _| live_mut(s).app.sessions[2005].title = "Renamed".into());
    advance(&mut rt, 0.1);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(live(&rt.state).app.selected, Some(0));
    click(&mut rt, "session-search-clear");
    assert!(element(&rt, "session-search").focused);
    assert!(rt.find("session-search-clear").is_none());
    fill(&mut rt, "session-search", "  historical   rune  ");
    assert!(element(&rt, "live-session-6").item_selected);
    let first_y = element(&rt, "live-session-6").rect[1];
    rt.update(|s, _| {
        live_mut(s).app.sessions[7].last_activity = Some(1_900_000_000_000);
    });
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, "live-session-6").rect[1], first_y);
    key(&mut rt, Key::Down, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "live-session-7").item_selected);
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).app.selected, Some(7));
    assert!(rt.find("session-search").is_none());
    assert!(element(&rt, "live-session-7").item_selected);
}

#[test]
fn provider_history_keeps_the_highlight_visible_past_taller_progress_rows() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    let first = live(&rt.state).app.sessions.len();
    rt.update(|s, tx| {
        let app = &mut live_mut(s).app;
        let scope = app.sessions[0].scope.clone();
        for n in 0..16 {
            let i = app.new_session(scope.clone());
            let session = &mut app.sessions[i];
            session.remote_id = Some(format!("worker-{n}"));
            session.title = format!("Build target {n}");
            session.conversation.set_working(true);
            session.conversation.tasks.replace_steps(
                vec![(
                    None,
                    "Running checks".into(),
                    caelum_core::application::TaskStepStatus::InProgress,
                )],
                1,
            );
        }
        app.select(0);
        crate::commands::sessions::open_history(s, 0, tx);
    });
    advance(&mut rt, 0.3);
    fill(&mut rt, "scoped-session-search", "Build target");
    for i in first + 1..first + 16 {
        key(&mut rt, Key::Down, Mods::default());
        advance(&mut rt, 0.1);
        let row = element(&rt, &format!("provider-session-{i}"));
        assert!(
            row.item_selected && row.visible[3] >= row.rect[3] - 1.,
            "{row:?}"
        );
    }
}

#[test]
fn a_refresh_cannot_redirect_the_first_sidebar_match_or_replace_the_other_pane() {
    let mut rt = design_runtime("session-feed", (1280., 900.));
    fill(&mut rt, "live-draft-0", "Keep on the left");
    rt.update(|s, _| {
        let l = live_mut(s);
        for i in [3, 4] {
            l.app.sessions[i].title = format!("Shared search result {i}");
        }
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.3);
    fill(&mut rt, "live-draft-1", "Keep on the right");
    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "shared search");
    let (first, remaining) = if element(&rt, "live-session-3").item_selected {
        (3, 4)
    } else {
        assert!(element(&rt, "live-session-4").item_selected);
        (4, 3)
    };
    rt.update(|s, _| live_mut(s).app.sessions[first].title = "Renamed".into());
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Enter, Mods::default());
    assert!(element(&rt, "session-search").focused);
    assert_eq!(live(&rt.state).secondary_session(), Some(1));
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).secondary_session(), Some(remaining));
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "Renamed");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert_eq!(l.secondary_session(), Some(first));
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.drafts[0].text, "Keep on the left");
    assert_eq!(l.drafts[1].text, "Keep on the right");
    assert!(element(&rt, &format!("live-draft-{first}")).focused);
}

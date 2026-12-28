use super::*;
use crate::live::{live, live_mut};

#[test]
fn narrow_header_keeps_search_and_project_switching_clear_of_hover_actions() {
    for (scene, title) in [
        ("session-feed", "Search"),
        ("session-feed-current", "caelum"),
        ("session-feed-chats", "Chats"),
    ] {
        let mut rt = design_runtime(scene, (800., 620.));
        rt.update(|s, _| s.sidebar.set_width(220.));
        if title == "Chats" {
            click(&mut rt, "nav-chats");
        }
        advance(&mut rt, 0.3);
        let bar = element(&rt, "thread-actions");
        let heading = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting && e.path.starts_with(&bar.path) && e.text.as_deref() == Some(title)
            })
            .unwrap();
        assert!(!heading.text_cut && heading.visible == heading.rect);
        let search = element(&rt, "search-sessions");
        assert!(search.focusable && search.role == "button");
        assert_eq!(
            search.accessible_name.as_deref(),
            Some(crate::ui::shortcut("Search sessions · ⌘F").as_ref())
        );
        let (x, y) = rt.find("search-sessions").unwrap();
        rt.pointer_move(x, y);
        advance(&mut rt, 0.3);
        let (leading, trailing) = match title {
            "Search" => (search, "open-launcher"),
            "Chats" => (heading, "search-sessions"),
            _ => (element(&rt, "open-launcher"), "search-sessions"),
        };
        assert_eq!(leading.visible, leading.rect);
        let mut right = leading.rect[0] + leading.rect[2];
        for key in [
            "refresh-sessions",
            "toggle-archived",
            trailing,
            "new-session",
        ] {
            let action = element(&rt, key);
            assert!(
                action.focusable && action.role == "button" && action.opacity > 0.99,
                "{scene}: {key}"
            );
            assert_eq!(action.visible, action.rect);
            assert!(
                action.rect[0] >= right && action.rect[2] >= 24.,
                "{scene}: {key}"
            );
            right = action.rect[0] + action.rect[2];
        }
        assert!(right <= bar.rect[0] + bar.rect[2]);
    }
}

#[test]
fn search_replaces_each_sidebar_header_without_moving_the_list() {
    for (width, size) in [(312., (1280., 1000.)), (220., (800., 620.))] {
        for scene in ["session-feed", "session-feed-current", "session-feed-chats"] {
            let mut rt = design_runtime(scene, size);
            rt.update(|s, _| s.sidebar.set_width(width));
            if scene == "session-feed-chats" {
                click(&mut rt, "nav-chats");
            }
            advance(&mut rt, 0.5);
            let header = element(&rt, "thread-actions").rect;
            let list = element(&rt, "sidebar-scroll").rect;
            click(&mut rt, "search-sessions");
            assert!(rt.find("thread-actions").is_none());
            assert!(rt.find("search-sessions").is_none());
            let field = element(&rt, "session-search-field");
            assert_eq!(field.rect, header);
            assert_eq!(field.border_color, None);
            assert_eq!(element(&rt, "sidebar-scroll").rect, list);
            let input = element(&rt, "session-search");
            let close = element(&rt, "session-search-close");
            assert!(input.focused && input.visible == input.rect);
            assert!(close.focusable && close.visible == close.rect);
            assert!(input.rect[0] + input.rect[2] <= close.rect[0]);
            assert!(close.rect[0] + close.rect[2] <= header[0] + header[2]);

            let query = "A search query wider than the sidebar";
            rt.paste(query);
            advance(&mut rt, 0.1);
            assert_eq!(live(&rt.state).panels.sessions.text, query);
            assert_eq!(element(&rt, "session-search-close").rect, close.rect);
            assert_eq!(element(&rt, "sidebar-scroll").rect, list);
            click(&mut rt, "session-search-close");
            assert!(live(&rt.state).panels.sessions.text.is_empty());
            assert!(rt.find("session-search").is_none());
            assert_eq!(element(&rt, "thread-actions").rect, header);
            assert_eq!(element(&rt, "sidebar-scroll").rect, list);
        }
    }
}

#[test]
fn icon_only_project_picker_announces_the_scope_and_opens_from_the_keyboard() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    let launcher = element(&rt, "open-launcher");
    assert_eq!(
        launcher.accessible_name.as_deref(),
        Some("All projects, switch project, current: caelum")
    );
    assert_eq!(
        launcher.help.as_deref(),
        Some("All projects · Switch project")
    );
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.path.starts_with(&launcher.path) && e.text.is_some())
    );
    assert_eq!(launcher.expanded, Some(false));
    click(&mut rt, "toggle-archived");
    assert_eq!(element(&rt, "open-launcher").rect, launcher.rect);
    rt.update(|_, tx| tx.focus("open-launcher", true));
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    advance(&mut rt, 0.3);
    assert!(rt.find("project-picker").is_some());
    assert_eq!(element(&rt, "open-launcher").expanded, Some(true));
}

#[test]
fn returning_to_projects_restores_the_list_even_when_selection_is_offscreen() {
    let mut rt = design_runtime("session-feed-colours", (800., 620.));
    click(&mut rt, "live-session-6");
    reveal(&mut rt, "thread-group-project-/projects/tools");
    advance(&mut rt, 0.3);
    let before = element(&rt, "thread-group-project-/projects/tools").rect[1];
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    let after = element(&rt, "thread-group-project-/projects/tools").rect[1];
    assert!((before - after).abs() < 1., "{before} -> {after}");
    assert_eq!(live(&rt.state).app.selected, Some(6));
}

#[test]
fn destinations_resume_drafts_and_scope_search_and_archives() {
    let mut rt = design_runtime("session-feed-colours", (800., 620.));
    assert!(!element(&rt, "nav-chats").item_selected);
    fill(&mut rt, "live-draft-0", "Project draft");
    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "Workshop");
    assert!(rt.find("live-session-8").is_none());
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).app.selected, Some(8));
    assert!(element(&rt, "nav-chats").item_selected);
    assert_eq!(
        element(&rt, "new-session").label.as_deref(),
        Some("New chat")
    );
    assert!(rt.elements().iter().any(|e| {
        e.path.contains("thread-actions") && e.text.as_deref() == Some("Chats") && !e.text_cut
    }));
    assert!(rt.find("t-local-8").is_some());
    assert!(rt.find("session-search").is_none());
    assert!(rt.find("open-launcher").is_none());
    assert!(rt.find("live-session-0").is_none());
    assert!(rt.find("thread-group-today").is_some());
    fill(&mut rt, "live-draft-8", "Chat draft");
    click(&mut rt, "nav-home");
    advance(&mut rt, 0.3);
    assert!(rt.find("live-session-8").is_some());
    assert!(rt.find("t-local-8").is_some());
    assert!(rt.find("t-local-0").is_none());
    click(&mut rt, "toggle-archived");
    assert!(element(&rt, "nav-chats").item_selected);
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert!(!l.panels.archived);
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.drafts[0].text, "Project draft");
    assert!(rt.find("live-session-8").is_none());
    assert!(rt.find("t-local-8").is_none());
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).drafts[8].text, "Chat draft");
    assert!(rt.find("t-local-8").is_some());
    click(&mut rt, "new-session");
    let app = &live(&rt.state).app;
    assert_ne!(app.selected, Some(8));
    assert!(app.sessions[app.selected.unwrap()].unbound);
}

#[test]
fn chats_starts_and_resumes_an_unsent_draft_outside_the_project_picker() {
    let mut rt = design_runtime("session-feed-current", (800., 620.));
    let before = live(&rt.state).app.sessions.len();
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert!(l.showing_chats());
    assert_eq!(l.app.selected, Some(before));
    fill(&mut rt, &format!("live-draft-{before}"), "Keep this chat");
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    assert!(!live(&rt.state).showing_chats());
    click(&mut rt, "open-launcher");
    assert!(rt.find("launch-general").is_none());
    assert!(rt.find("launch-all-projects").is_none());
    click(&mut rt, &launch_key("/projects/rune"));
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "sidebar-project-name").text.as_deref(),
        Some("rune")
    );
    overview_shortcut(&mut rt);
    advance(&mut rt, 0.3);
    assert!(!element(&rt, "nav-chats").item_selected);
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(before));
    assert_eq!(l.drafts[before].text, "Keep this chat");
}

#[test]
fn chats_toggle_signals_only_the_hidden_sections_requests() {
    let mut rt = design_runtime("conversation-overview", (800., 620.));
    let amber = Some(crate::theme::kit(true).c.warning.fg);
    assert_eq!(status_dot(&rt, "nav-chats"), None);
    // Leave the approval in Projects and put the question in Chats.
    rt.update(|s, _| live_mut(s).app.sessions[1].unbound = true);
    advance(&mut rt, 0.3);
    assert_eq!(status_dot(&rt, "nav-chats"), amber);
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    assert!(live(&rt.state).showing_chats());
    assert_eq!(status_dot(&rt, "nav-chats"), amber);
    rt.update(|s, _| live_mut(s).app.approvals.clear());
    advance(&mut rt, 0.3);
    assert_eq!(status_dot(&rt, "nav-chats"), None);
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    assert!(!live(&rt.state).showing_chats());
    assert_eq!(status_dot(&rt, "nav-chats"), amber);
}

#[test]
fn home_keeps_folded_projects_searchable_across_draft_destinations() {
    let mut rt = design_runtime("session-feed-colours", (1280., 1000.));
    let glance = "thread-group-project-/projects/glance";
    click(&mut rt, glance);
    click(&mut rt, "nav-home");
    advance(&mut rt, 0.3);
    assert!(rt.find("thread-group-project-").is_none());
    assert_eq!(element(&rt, glance).expanded, Some(false));
    assert!(rt.find("live-session-3").is_some());

    fill(&mut rt, "home-draft", "Keep this draft");
    click(&mut rt, "home-destination-trigger");
    click(&mut rt, &launch_key("/projects/rune"));
    advance(&mut rt, 0.3);
    assert_current_project(&rt, "rune", "/projects/rune");
    assert_eq!(element(&rt, glance).expanded, Some(false));
    assert!(rt.find("live-session-8").is_none());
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
    click(&mut rt, "session-search-close");
    click(&mut rt, "search-sessions");
    assert!(element(&rt, "session-search").focused);
    assert!(live(&rt.state).panels.sessions.text.is_empty());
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

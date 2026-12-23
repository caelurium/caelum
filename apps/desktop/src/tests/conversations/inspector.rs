use super::*;

#[test]
fn overview_keeps_unread_out_of_folded_history_and_previews_without_acknowledging() {
    let mut rt = design_runtime("conversation-overview", (1440., 900.));
    let y = |key| element(&rt, key).rect[1];
    assert!(y("overview-session-4") < y("overview-group-Unread"));
    assert!(y("overview-session-2") < y("overview-group-Running"));
    assert!(rt.find("overview-session-0").is_none());
    assert!(tile_shows(&rt, "overview-session-2", "All three providers"));
    click(&mut rt, "overview-filter-unread");
    assert!(
        rt.find("overview-session-4").is_none(),
        "approval takes priority over unread"
    );
    click(&mut rt, "overview-session-2");
    assert!(tile_shows(
        &rt,
        "overview-preview",
        "Check that switching providers"
    ));
    assert!(tile_shows(&rt, "overview-preview", "All three providers"));
    assert!(live(&rt.state).app.sessions[2].unread);

    rt.update(|s, _| live_mut(s).app.sessions[2].conversation.set_working(true));
    advance(&mut rt, 0.3);
    assert!(rt.find("overview-preview").is_none());
    assert!(tile_shows(&rt, "overview-scroll", "No unread sessions"));
    click(&mut rt, "overview-filter-unread");
    assert!(rt.find("overview-session-2").is_some());
    assert!(rt.find("overview-group-Unread").is_none());
    assert!(rt.find("overview-session-0").is_none());
}

#[test]
fn reopening_overview_returns_to_live_work_after_browsing_history() {
    let mut rt = design_runtime("conversation-overview", (800., 620.));
    click(&mut rt, "overview-filter-settled");
    assert!(rt.find("overview-approve-4").is_none());
    click(&mut rt, "overview-session-0");
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    overview_shortcut(&mut rt);
    assert_eq!(live(&rt.state).panels.screen, Screen::Overview);
    assert!(rt.find("overview-approve-4").is_some());
    click(&mut rt, "overview-archived");
    key(&mut rt, Key::Escape, Mods::default());
    overview_shortcut(&mut rt);
    assert!(rt.find("overview-answer-1").is_some());
    click(&mut rt, "overview-session-2");
    assert_eq!(live(&rt.state).app.selected, Some(2));
    overview_shortcut(&mut rt);
    assert!(rt.find("overview-group-Unread").is_none());
    click(&mut rt, "overview-filter-settled");
    assert!(rt.find("overview-session-2").is_some());
}

#[test]
fn overview_arrows_start_at_the_first_request_and_follow_an_unread_reply() {
    let mut rt = design_runtime("conversation-overview", (1280., 900.));
    for index in [1, 4, 2] {
        key(&mut rt, Key::Down, Mods::default());
        assert!(element(&rt, &format!("overview-session-{index}")).item_selected);
    }
    assert!(live(&rt.state).app.sessions[2].unread);
    rt.update(|s, _| live_mut(s).app.sessions[2].conversation.set_working(true));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(live(&rt.state).app.selected, Some(2));
}

#[test]
fn overview_does_not_pair_a_vm_prompt_with_an_earlier_reply() {
    use caelum_core::remote::{Line, Speaker};
    let mut rt = design_runtime("", (1440., 900.));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    overview_shortcut(&mut rt);
    fill(&mut rt, "overview-search", "health check");
    assert!(tile_shows(
        &rt,
        "overview-preview",
        "I added a health check"
    ));
    rt.update(|s, _| {
        let saved = &mut live_mut(s).app.remote.saved;
        let checkout = saved.checkouts.get_mut("checkout-example").unwrap();
        checkout
            .thread
            .lines
            .push(Line::new(Speaker::You, "Can you test it?"));
    });
    advance(&mut rt, 0.2);
    assert!(tile_shows(&rt, "overview-preview", "Can you test it?"));
    assert!(!tile_shows(
        &rt,
        "conversation-overview",
        "I added a health check"
    ));
}

#[test]
fn overview_allowance_uses_the_clicked_provider_scope_and_returns_to_its_filter() {
    use caelum_core::application::{Provider, Task};
    let mut rt = design_runtime("conversation-overview", (800., 620.));
    fill(&mut rt, "overview-search", "unchanged");
    click(&mut rt, "overview-tab-activity");
    reveal(&mut rt, "overview-allowance-antigravity-Gemini-5h");
    click(&mut rt, "overview-allowance-antigravity-Gemini-5h");
    let l = live_mut(&mut rt.state);
    assert_eq!(l.panels.overlay(), Some(Screen::Usage));
    assert_eq!(l.panels.modal(), None);
    assert!(l.app.commands().iter().any(|(_, c)| matches!(c,
        Command::Task(Task::Usage { project, provider: Provider::Antigravity }) if project == "/projects/rune"
    )));
    click(&mut rt, "workspace-back");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Overview);
    assert_eq!(l.overview.search.text, "unchanged");
}

#[test]
fn stacked_overview_keeps_navigation_reachable_while_viewing_usage() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    rt.update(|s, _| crate::split::open_session(s, 3, crate::split::SplitOrientation::Horizontal));
    advance(&mut rt, 0.3);
    overview_shortcut(&mut rt);
    let search = element(&rt, "overview-search").rect;
    click(&mut rt, "overview-tab-activity");
    advance(&mut rt, 0.3);
    let activity = element(&rt, "overview-card-activity");
    assert!(activity.visible[3] >= activity.rect[3] - 1.);
    assert!(rt.find("overview-search").is_none());
    click(&mut rt, "overview-tab-sessions");
    assert_eq!(element(&rt, "overview-search").rect, search);
    fill(&mut rt, "overview-search", "rune editor");
    assert!(rt.find("overview-statistics").is_none());
    let hit = element(&rt, "overview-session-3");
    assert!(hit.visible[3] >= hit.rect[3] - 1.);
    assert!(hit.item_selected);
}

#[test]
fn wide_overview_only_shows_a_rail_for_the_selected_result() {
    let mut rt = design_runtime("conversation-overview", (1600., 950.));
    let full = element(&rt, "overview-scroll").rect;
    assert!(rt.find("overview-rail").is_none());
    click(&mut rt, "overview-session-1");
    advance(&mut rt, 0.2);
    let rail = element(&rt, "overview-rail");
    let list = element(&rt, "overview-scroll");
    assert!(list.rect[0] + list.rect[2] <= rail.rect[0]);
    assert_eq!(live(&rt.state).panels.screen, Screen::Overview);
    assert!(tile_shows(
        &rt,
        "overview-preview",
        live(&rt.state).app.sessions[1].display_title()
    ));
    click(&mut rt, "overview-preview-close");
    advance(&mut rt, 0.3);
    assert!(rt.find("overview-rail").is_none());
    assert_eq!(element(&rt, "overview-scroll").rect, full);
    click(&mut rt, "overview-tab-prs");
    fill(&mut rt, "overview-search", "rune #42");
    assert!(tile_shows(&rt, "overview-prs", "+124"));
    assert!(tile_shows(&rt, "overview-preview", "Desktop"));
    click(&mut rt, "overview-preview-open");
    assert_eq!(live(&rt.state).panels.screen, Screen::Review);
}

#[test]
fn pr_preview_bounds_markdown_and_keeps_failed_checks_visible() {
    let mut rt = design_runtime("overview-blocked", (1280., 1000.));
    overview_shortcut(&mut rt);
    click(&mut rt, "overview-tab-prs");
    fill(&mut rt, "overview-search", "#95");
    let description = element(&rt, "overview-preview-description");
    assert!(description.scroll_axes[1]);
    assert!(description.rect[3] > 0. && description.rect[3] <= 160.);
    let summary = "1 failed · 1 running · 1 cancelled · 1 passed";
    assert!(rt.elements().iter().any(|e| {
        e.path.contains("overview-prs") && e.text.as_deref() == Some(summary) && !e.text_cut
    }));
    assert!(tile_shows(&rt, "overview-preview", "Failed"));
    assert!(!tile_shows(&rt, "overview-preview", "Previous build"));
    click(&mut rt, "overview-preview-checks-toggle");
    for label in ["Running", "Cancelled", "Passed"] {
        assert!(tile_shows(&rt, "overview-preview", label));
    }
}

#[test]
fn worktree_inspector_tracks_the_filter_and_clears_with_it() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (1600., 950.));
    click(&mut rt, "nav-overview");
    click(&mut rt, "overview-tab-worktrees");
    fill(&mut rt, "overview-search", "rune fix/ navigation");
    assert!(tile_shows(&rt, "overview-preview", "fix/key-navigation"));
    click(&mut rt, "overview-search-clear");
    assert!(rt.find("overview-rail").is_none());
}

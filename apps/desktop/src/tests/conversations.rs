use super::*;
use crate::{
    live::{live, live_mut},
    panels::Screen,
};
use caelum_core::application::{Command, Entry, EntryKind, Event};

fn overview_shortcut(rt: &mut Runtime<Workspace>) {
    key(
        rt,
        Key::Command('j'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(rt, 0.4);
}

fn tile_shows(rt: &Runtime<Workspace>, key: &str, content: &str) -> bool {
    let path = element(rt, key).path;
    rt.elements().iter().any(|e| {
        !e.exiting
            && e.path.starts_with(&path)
            && e.text.as_deref().is_some_and(|t| t.contains(content))
    })
}

mod inspector;

#[test]
fn settings_slash_command_restores_the_original_editor_history() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    fill(&mut rt, "live-draft-0", "First revision");
    fill(&mut rt, "live-draft-0", "Second revision");
    fill(&mut rt, "live-draft-0", "/settings");
    rt.update(|s, tx| assert!(crate::commands::dispatch(s, tx)));
    advance(&mut rt, 0.2);
    click(&mut rt, "workspace-back");
    let draft = &mut live_mut(&mut rt.state).drafts[0];
    assert_eq!(draft.text, "Second revision");
    draft.undo();
    assert_eq!(draft.text, "First revision");
}

#[test]
fn overview_preserves_the_reading_place_and_native_draft_through_escape_and_switches() {
    let mut rt = design_runtime("session-feed", (800.0, 620.0));
    rt.update(|s, _| {
        let sessions = &mut live_mut(s).app.sessions;
        sessions[1].conversation.set_working(true);
        let session = &mut sessions[0];
        session.conversation.entries = (0..60)
            .map(|i| {
                Entry::new(
                    format!("note-{i}"),
                    EntryKind::Assistant,
                    format!("Notebook entry {i}"),
                    true,
                )
            })
            .collect();
        session.conversation.set_working(true);
    });
    advance(&mut rt, 0.4);
    fill(&mut rt, "live-draft-0", "Keep this café draft");
    rt.update(|s, tx| {
        s.live.as_mut().unwrap().drafts[0].set_selection(5, 9);
        tx.scroll_center_in_instant("live-transcript-0", "live-entry-0-note-25");
    });
    advance(&mut rt, 0.5);
    let position = live(&rt.state).reading_position(0).offset[1];
    assert!(position > 100.0);
    let reading_line = "live-entry-0-note-25";
    let before_open = element(&rt, reading_line).rect[1];
    overview_shortcut(&mut rt);
    assert_eq!(live(&rt.state).panels.screen, Screen::Overview);
    assert!(element(&rt, "overview-search").focused);
    rt.paste("not here");
    advance(&mut rt, 0.15);
    assert!(rt.find("overview-session-0").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.35);
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    assert_eq!(live(&rt.state).drafts[0].selected(), "this");
    assert!(!live(&rt.state).app.sessions[0].stopping());
    assert!(element(&rt, "live-draft-0").focused);
    let after_escape = element(&rt, reading_line).rect;
    assert!(
        (after_escape[1] - before_open).abs() < 2.0,
        "after escape expected y {before_open}, got {after_escape:?}"
    );

    overview_shortcut(&mut rt);
    click(&mut rt, "overview-session-1");
    assert_eq!(live(&rt.state).app.selected, Some(1));
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    overview_shortcut(&mut rt);
    click(&mut rt, "overview-session-0");
    advance(&mut rt, 0.5);
    assert!(
        rt.find(reading_line).is_some(),
        "lost the visible message at {position}; now {:?}",
        live(&rt.state).reading_position(0)
    );
    assert!(
        (element(&rt, reading_line).rect[1] - before_open).abs() < 2.0,
        "expected y {before_open}, got {:?}",
        element(&rt, reading_line).rect
    );
    let l = rt.state.live.as_mut().unwrap();
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.drafts[0].text, "Keep this café draft");
    assert_eq!(l.drafts[0].selected(), "this");
    assert!(!l.app.commands().iter().any(|(_, c)| matches!(
        c,
        Command::Start(..) | Command::Send(..) | Command::Cancel(_)
    )));
}

#[test]
fn overview_groups_sessions_and_supports_keyboard_navigation_and_tabs() {
    for size in [(800.0, 620.0), (1280.0, 1000.0), (1440.0, 1000.0)] {
        let mut rt = design_runtime("conversation-overview", size);
        assert_eq!(live(&rt.state).panels.screen, Screen::Overview);
        assert!(rt.find("overview-machines").is_none());
        assert_eq!(rt.find("overview-rail").is_some(), size.0 >= 1280.);
        let first_request = element(&rt, "overview-session-1");
        assert!(first_request.visible[3] >= first_request.rect[3] - 1.0);
        assert!(tile_shows(
            &rt,
            "overview-group-Waiting",
            "Waiting for you · 2"
        ));
        assert!(tile_shows(&rt, "overview-group-Unread", "Unread · 1"));
        assert!(tile_shows(&rt, "overview-group-Running", "Running · 2"));
        assert!(tile_shows(&rt, "overview-group-Settled", "Settled · 3"));
        assert!(tile_shows(
            &rt,
            "overview-session-1",
            "Should a manual disconnect"
        ));
        assert!(tile_shows(
            &rt,
            "overview-session-3",
            "tracing where the editor loses focus"
        ));
        assert!(tile_shows(&rt, "overview-session-3", "Running · 3m"));
        assert!(tile_shows(
            &rt,
            "overview-session-4",
            "cargo test --workspace --locked"
        ));
        assert!(tile_shows(
            &rt,
            "overview-session-5",
            "Compare the cold and incremental"
        ));

        let tabs = [
            "overview-tab-sessions",
            "overview-tab-prs",
            "overview-tab-worktrees",
            "overview-tab-machines",
        ];
        let bounds = tabs.map(|key| element(&rt, key).rect);
        assert!(
            bounds
                .windows(2)
                .all(|pair| pair[0][0] + pair[0][2] <= pair[1][0])
        );
        let pills = element(&rt, "overview-requests").rect;
        let search = element(&rt, "overview-search").rect;
        assert!(pills[1] >= search[1] + search[3]);
        assert!(pills[1] + pills[3] <= element(&rt, "overview-scroll").rect[1]);
        click(&mut rt, "overview-tab-prs");
        advance(&mut rt, 0.2);
        assert!(rt.find("overview-prs").is_some());
        assert!(element(&rt, "overview-tab-prs").item_selected);
        assert!(rt.find("overview-requests").is_none());
        for key in tabs {
            let tab = element(&rt, key);
            assert!(tab.path.contains("workspace-titlebar"));
            assert!(tab.visible[2] >= tab.rect[2] - 1., "{size:?}: {tab:?}");
        }
        click(&mut rt, "overview-tab-worktrees");
        advance(&mut rt, 0.2);
        assert!(
            rt.find("overview-worktrees").is_some()
                || tile_shows(&rt, "conversation-overview", "No worktrees loaded")
        );
        click(&mut rt, "overview-tab-machines");
        assert!(rt.find("overview-machines").is_some(), "{size:?}");
        assert!(rt.find("stats-activity").is_none());
        assert!(element(&rt, "nav-overview").item_selected);
        assert!(rt.find("overview-requests").is_none());
        assert!(rt.find("overview-search").is_none());
        click(&mut rt, "overview-tab-sessions");
        advance(&mut rt, 0.2);

        click(&mut rt, "overview-requests");
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
        assert!(live(&rt.state).app.selected.is_some());
    }
}

#[test]
fn narrow_overview_keeps_its_counters_and_feed_in_view() {
    let mut rt = design_runtime("conversation-overview", (610.0, 620.0));
    let keys = [
        "overview-requests",
        "overview-filter-unread",
        "overview-filter-running",
        "overview-filter-settled",
    ];
    for pair in keys.windows(2) {
        let [x, y, width, height] = element(&rt, pair[0]).rect;
        let [left, top, ..] = element(&rt, pair[1]).rect;
        assert!(
            x + width <= left || y + height <= top,
            "{} overlaps {}",
            pair[0],
            pair[1]
        );
    }
    let scroll = element(&rt, "overview-scroll");
    assert!(
        scroll.visible[3] >= 120.0,
        "feed viewport: {:?}",
        scroll.visible
    );
    reveal(&mut rt, "overview-group-Settled");
    click(&mut rt, "overview-group-Settled");
    reveal(&mut rt, "overview-session-0");
}

#[test]
fn overview_search_reveals_folded_matches_and_clear_restores_the_disclosure() {
    let mut rt = design_runtime("conversation-overview", (800., 620.));
    click(&mut rt, "overview-group-Running");
    assert!(rt.find("overview-session-3").is_none());
    fill(&mut rt, "overview-search", "rune editor");
    let result = element(&rt, "overview-session-3");
    assert!(result.item_selected);
    assert!(result.visible[3] >= result.rect[3] - 1.);
    click(&mut rt, "overview-search-clear");
    assert!(element(&rt, "overview-search").focused);
    assert!(rt.find("overview-session-3").is_none());
    assert!(rt.find("overview-session-1").is_some());
}

#[test]
fn overview_does_not_activate_a_different_thread_when_the_selection_disappears() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    rt.update(|s, _| {
        let sessions = &mut live_mut(s).app.sessions;
        sessions[3].title = "Build workspace".into();
        sessions[4].title = "Build website".into();
        sessions[4].unread = false;
    });
    overview_shortcut(&mut rt);
    fill(&mut rt, "overview-search", "build");
    key(&mut rt, Key::Down, Mods::default());
    assert!(element(&rt, "overview-session-4").item_selected);
    rt.update(|s, _| live_mut(s).app.sessions[4].title = "Publish website".into());
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(live(&rt.state).panels.screen, Screen::Overview);
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(live(&rt.state).app.selected, Some(3));
}

#[test]
fn overview_opens_a_result_in_its_own_column_and_keeps_the_opposite_draft() {
    use crate::split::{ActivePane, SplitOrientation, composer_target};
    for pane in [ActivePane::Primary, ActivePane::Secondary] {
        let mut rt = design_runtime("session-feed", (1280., 1000.));
        fill(&mut rt, "live-draft-0", "Original thread");
        rt.update(|s, _| crate::split::open_session(s, 3, SplitOrientation::Vertical));
        advance(&mut rt, 0.3);
        fill(&mut rt, "live-draft-3", "Keep this Rune draft");
        rt.update(|s, _| crate::split::focus_pane(s, pane));
        overview_shortcut(&mut rt);
        let search = element(&rt, "overview-search");
        let draft = element(&rt, "message-composer");
        assert!(search.focused);
        assert!(
            search.rect[0] + search.rect[2] < draft.rect[0]
                || draft.rect[0] + draft.rect[2] < search.rect[0]
        );
        fill(&mut rt, "overview-search", "ship website landing");
        let opposite = if pane == ActivePane::Primary {
            ActivePane::Secondary
        } else {
            ActivePane::Primary
        };
        key(
            &mut rt,
            Key::Command('l'),
            Mods {
                cmd: true,
                ..Default::default()
            },
        );
        advance(&mut rt, 0.2);
        assert_eq!(live(&rt.state).split.active, opposite);
        let owner = if opposite == ActivePane::Primary {
            0
        } else {
            3
        };
        assert!(element(&rt, &format!("live-draft-{owner}")).focused);
        assert!(element(&rt, &format!("live-session-{owner}")).item_selected);
        overview_shortcut(&mut rt);
        assert_eq!(live(&rt.state).split.active, pane);
        assert_eq!(
            element(&rt, "overview-search").text.as_deref(),
            Some("ship website landing")
        );
        assert!(element(&rt, "overview-search").focused);
        assert_eq!(
            rt.elements()
                .iter()
                .filter(|e| !e.exiting && e.key.as_deref() == Some("conversation-overview"))
                .count(),
            1
        );
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        let l = live(&rt.state);
        assert_eq!(composer_target(l), Some(4));
        assert!(element(&rt, "live-draft-4").focused);
        assert_eq!(l.app.active_project.as_deref(), Some("/projects/website"));
        if pane == ActivePane::Secondary {
            assert_eq!(l.app.selected, Some(0));
            assert_eq!(l.secondary_session(), Some(4));
            assert_eq!(l.drafts[0].text, "Original thread");
        } else {
            assert_eq!(l.app.selected, Some(4));
            assert_eq!(l.secondary_session(), Some(3));
            assert_eq!(l.drafts[3].text, "Keep this Rune draft");
        }
    }
}

#[test]
fn switching_neighbours_keeps_the_left_overview_and_its_query() {
    use crate::split::{self, ActivePane, SplitOrientation::Vertical};
    let mut rt = design_runtime("session-feed", (1280., 900.));
    rt.update(|s, _| {
        split::open_session(s, 3, Vertical);
        split::open_session(s, 4, Vertical);
        split::focus_pane(s, ActivePane::Primary);
    });
    advance(&mut rt, 0.3);
    overview_shortcut(&mut rt);
    fill(&mut rt, "overview-search", "review");
    click(&mut rt, "split-switcher-trigger");
    assert!(element(&rt, "split-switcher-0").item_selected);
    click(&mut rt, "split-switcher-2");
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(3));
    assert_eq!(l.secondary_session(), Some(0));
    assert_eq!(
        element(&rt, "overview-search").text.as_deref(),
        Some("review")
    );
    assert!(element(&rt, "live-draft-0").focused);
    click(&mut rt, "split-switcher-trigger");
    click(&mut rt, "split-switcher-0");
    assert!(element(&rt, "overview-search").focused);
    overview_shortcut(&mut rt);
    assert!(element(&rt, "live-draft-3").focused);
}

#[test]
fn stacked_overview_keeps_a_result_visible_and_can_return_to_a_parked_draft() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    rt.update(|s, _| crate::split::open_session(s, 3, crate::split::SplitOrientation::Horizontal));
    advance(&mut rt, 0.3);
    fill(&mut rt, "live-draft-3", "Return to this thread");
    overview_shortcut(&mut rt);
    fill(&mut rt, "overview-search", "ship website landing");
    let hit = element(&rt, "overview-session-4");
    assert!(hit.visible[3] >= hit.rect[3] - 1., "{hit:?}");
    assert!(element(&rt, "overview-search").visible[2] >= 300.);
    click(&mut rt, "split-switcher-trigger");
    assert!(element(&rt, "split-switcher-1").item_selected);
    click(&mut rt, "split-switcher-2");
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).secondary_session(), Some(3));
    assert_eq!(
        element(&rt, "live-draft-3").text.as_deref(),
        Some("Return to this thread")
    );
}

#[test]
fn palette_can_open_a_review_by_repository_and_number_from_the_conversation() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    let expected = live(&rt.state)
        .app
        .open_pull_requests()
        .into_iter()
        .find(|(project, pr)| *project == "/projects/rune" && pr.number == 42)
        .map(|(project, pr)| (project.to_owned(), pr.url.clone()))
        .unwrap();
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "rune #42");
    assert_eq!(
        element(&rt, "palette-item-0").description.as_deref(),
        Some("rune · into main")
    );
    key(&mut rt, Key::Enter, Mods::default());
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Review);
    assert_eq!(l.panels.review, Some(expected));
}

#[test]
fn shift_enter_opens_the_exact_pr_beside_the_focused_thread_and_keeps_the_other_draft() {
    use crate::split::{SecondaryPane, SplitOrientation};
    let mut rt = design_runtime("session-feed", (1280., 1000.));
    fill(&mut rt, "live-draft-0", "The first thread");
    rt.update(|s, _| crate::split::open_session(s, 3, SplitOrientation::Vertical));
    advance(&mut rt, 0.2);
    fill(&mut rt, "live-draft-3", "Keep Rune here");
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "rune #42");
    key(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.selected, Some(3));
    assert!(
        matches!(l.split.visible_secondary(), Some(SecondaryPane::Review(p,u)) if p == "/projects/rune" && u.ends_with("/42"))
    );
    assert_eq!(
        element(&rt, "live-draft-3").text.as_deref(),
        Some("Keep Rune here")
    );
    assert!(rt.find("review-header").is_some());
    click(&mut rt, "split-close");
    assert_eq!(live(&rt.state).secondary_session(), Some(0));
    assert_eq!(
        element(&rt, "live-draft-0").text.as_deref(),
        Some("The first thread")
    );
}

#[test]
fn overview_pr_search_keeps_keyboard_selection_on_the_exact_repository() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    click(&mut rt, "nav-overview");
    click(&mut rt, "overview-tab-prs");
    fill(&mut rt, "overview-search", "#42");
    key(&mut rt, Key::Down, Mods::default());
    assert!(element(&rt, "overview-search").focused);
    let selected = |rt: &Runtime<Workspace>| {
        live(&rt.state)
            .app
            .open_pull_requests()
            .into_iter()
            .find(|(_, pr)| {
                element(rt, &crate::code_view::source_key(&pr.url, "pull-request")).item_selected
            })
            .map(|(project, pr)| (project.to_owned(), pr.url.clone()))
    };
    let (_, removed) = selected(&rt).unwrap();
    rt.update(|s, _| {
        for checkout in live_mut(s).app.services.checkouts.values_mut() {
            checkout.pull_requests.retain(|pr| pr.url != removed);
        }
    });
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Enter, Mods::default());
    assert!(live(&rt.state).panels.review.is_none());
    key(&mut rt, Key::Down, Mods::default());
    let chosen = selected(&rt).unwrap();
    assert_ne!(chosen.1, removed);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(live(&rt.state).panels.review, Some(chosen));
}

#[test]
fn overview_archive_shows_the_remote_owner_and_resets_live_status_filters() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-archive"));
    advance(&mut rt, 0.2);
    let archived = live(&rt.state).app.last_archived().unwrap();
    click(&mut rt, "dismiss-archive");
    rt.update(|s, _| live_mut(s).app.sessions[1].conversation.set_working(true));
    overview_shortcut(&mut rt);
    click(&mut rt, "overview-filter-running");
    click(&mut rt, "overview-archived");
    assert!(tile_shows(&rt, "overview-tab-sessions", "Archived"));
    assert!(tile_shows(&rt, "overview-tab-sessions", "1"));
    assert!(tile_shows(
        &rt,
        &format!("overview-session-{archived}"),
        "build-box · /srv/caelum"
    ));
    click(&mut rt, "overview-filter-settled");
    assert!(!live(&rt.state).overview.archived);
    assert!(rt.find("overview-session-0").is_some());
}

#[test]
fn overview_prioritizes_pending_requests_over_passive_waiting() {
    let mut rt = design_runtime("conversation-overview", (1280.0, 1000.0));
    rt.update(|s, _| {
        live_mut(s).app.sessions[0].error = Some("Provider process exited".into());
    });
    advance(&mut rt, 0.2);
    let y = |key| element(&rt, key).rect[1];
    assert!(
        y("overview-session-1") < y("overview-session-4"),
        "pending questions should lead approvals"
    );
    assert!(
        y("overview-session-4") < y("overview-session-0"),
        "pending approvals should lead passive waiting"
    );

    fill(&mut rt, "overview-search", "keyboard focus");
    assert!(rt.find("overview-session-1").is_none());
    click(&mut rt, "overview-requests");
    advance(&mut rt, 0.2);
    assert!(element(&rt, "overview-session-1").item_selected);
}

#[test]
fn overview_approval_shows_the_pending_command_and_answers_once() {
    let mut rt = design_runtime("conversation-overview", (1280.0, 1000.0));
    reveal(&mut rt, "overview-session-4");
    assert!(tile_shows(
        &rt,
        "overview-session-4",
        "cargo test --workspace --locked"
    ));
    assert!(rt.find("overview-approve-4").is_some());
    assert!(rt.find("overview-deny-4").is_some());

    click(&mut rt, "overview-approve-4");
    let commands = rt.state.live.as_mut().unwrap().app.commands();
    assert_eq!(
        commands
            .iter()
            .filter(|(_, command)| matches!(
                command,
                Command::Approve(prompt, caelum_protocol::ApprovalDecision::AllowOnce)
                    if prompt.request_id == "preview-site"
            ))
            .count(),
        1
    );
    assert_eq!(
        live(&rt.state).panels.screen,
        Screen::Overview,
        "inline approval must not leave Overview"
    );

    click(&mut rt, "overview-approve-4");
    assert!(
        rt.state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .iter()
            .all(|(_, command)| !matches!(command, Command::Approve(..))),
        "a second click must not repeat the one-shot decision"
    );

    rt.update(|s, _| live_mut(s).app.approvals.clear());
    advance(&mut rt, 0.2);
    assert!(rt.find("overview-approve-4").is_none());
    assert!(rt.find("overview-deny-4").is_none());
}

#[test]
fn overview_keeps_the_next_approval_in_reach_when_a_session_changes_groups() {
    let mut rt = design_runtime("conversation-overview", (800.0, 620.0));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.questions.clear();
        let scope = app.sessions[4].scope.clone();
        for i in 0..24 {
            let index = app.new_session(scope.clone());
            app.sessions[index].title = format!("Running session {i}");
            app.sessions[index].conversation.set_working(true);
            app.sessions[index].last_activity = Some(u64::MAX);
        }
        app.sessions[4].conversation.set_working(true);
    });
    advance(&mut rt, 0.4);
    rt.update(|_, tx| tx.scroll_key_to("overview-session-4", 0.0));
    advance(&mut rt, 0.3);
    let before = element(&rt, "overview-rows").rect[1];
    let mut next = live(&rt.state).app.approvals[0].clone();
    next.attempt = "follow-up".into();
    next.request_id = "follow-up".into();
    click(&mut rt, "overview-approve-4");
    rt.update(|s, _| live_mut(s).app.apply(Event::Approvals(vec![])));
    advance(&mut rt, 0.4);
    let after = element(&rt, "overview-rows").rect[1];
    assert!(
        (before - after).abs() < 1.0,
        "list moved: {before} → {after}"
    );

    rt.update(|s, _| live_mut(s).app.apply(Event::Approvals(vec![next])));
    advance(&mut rt, 0.4);
    click(&mut rt, "overview-approve-4");
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, command)| {
        matches!(command, Command::Approve(prompt, caelum_protocol::ApprovalDecision::AllowOnce)
            if prompt.request_id == "follow-up")
    }));
}

#[test]
fn overview_keeps_two_lines_and_exposes_the_complete_approval_on_truncation() {
    let mut rt = design_runtime("conversation-overview", (800.0, 620.0));
    let summary = "Allow the agent to read the build configuration, start the local preview server, and check the new keyboard shortcuts in both themes before continuing with the review?";
    rt.update(|s, _| {
        let prompt = &mut live_mut(s).app.approvals[0];
        prompt.summary = summary.into();
        prompt.description.clear();
    });
    reveal(&mut rt, "overview-session-4");
    let row = element(&rt, "overview-session-4");
    let snippet = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&row.path) && e.text.as_deref() == Some(summary))
        .expect("complete approval excerpt");
    assert!(snippet.text_cut);
    assert_eq!(snippet.help.as_deref(), Some(summary));
    let [_, height] = snippet.text_size.unwrap();
    assert!(height <= 24.0);
    let action = element(&rt, "overview-approve-4");
    assert!(action.rect[1] + action.rect[3] <= snippet.rect[1] + 1.);
    assert!(snippet.rect[1] >= row.visible[1]);
    assert!(snippet.rect[1] + height <= row.visible[1] + row.visible[3] + 1.0);
    reveal(&mut rt, "overview-group-Settled");
    click(&mut rt, "overview-group-Settled");
    reveal(&mut rt, "overview-session-0");
    let settled = element(&rt, "overview-session-0");
    assert!(tile_shows(&rt, "overview-session-0", "Draft"));
    assert!((settled.rect[3] - row.rect[3]).abs() <= 1.);
    rt.update(|s, _| live_mut(s).app.sessions[0].conversation.entries.clear());
    advance(&mut rt, 0.2);
    assert!((element(&rt, "overview-session-0").rect[3] - row.rect[3]).abs() <= 1.);
}

#[test]
fn overview_streams_visible_excerpts_and_keeps_filtered_updates_for_when_the_row_returns() {
    let mut rt = design_runtime("conversation-overview", (1280.0, 1000.0));
    let card = "overview-session-3";
    let delta = |id: &str, text: &str| {
        Event::Codex(caelum_protocol::CodexEvent {
            project_path: "/projects/rune".into(),
            method: "item/agentMessage/delta".into(),
            params: serde_json::json!({"threadId":"fixture-3","itemId":id,"delta":text}),
            request_id: None,
        })
    };
    rt.update(|s, _| assert!(live_mut(s).apply_events([delta("step", "Checking the editor")])));
    advance(&mut rt, 0.1);
    rt.update(|s, _| assert!(live_mut(s).apply_events([delta("step", " after sleep.")])));
    advance(&mut rt, 0.1);
    assert!(tile_shows(&rt, card, "Checking the editor after sleep."));
    rt.update(|s, _| {
        let l = live_mut(s);
        assert!(l.apply_events([delta("step", &" progress".repeat(40))]));
        assert!(!l.apply_events([delta("step", " beyond the excerpt")]));
    });
    fill(&mut rt, "overview-search", "Reconnect");
    assert!(rt.find(card).is_none());
    rt.update(|s, _| {
        assert!(!live_mut(s).apply_events([delta("final-step", "Found the focus change.")]))
    });
    fill(&mut rt, "overview-search", "keyboard focus");
    assert!(tile_shows(&rt, card, "Found the focus change."));
    let now = live(&rt.state).feed.displayed_at();
    rt.update(|s, tx| {
        let l = live_mut(s);
        assert!(!l.overview.tick(now + 59_999, tx));
        l.feed.set_display_clock(now + 60_000);
        assert!(l.overview.tick(now + 60_000, tx));
    });
    advance(&mut rt, 0.1);
    assert!(tile_shows(&rt, card, "Running · 4m"));
    fill(&mut rt, "overview-search", "absent");
    rt.update(|s, tx| assert!(!live_mut(s).overview.tick(now + 120_000, tx)));
}

#[test]
fn overview_moves_background_sessions_between_running_and_settled_live() {
    let mut rt = design_runtime("session-feed", (1280.0, 1000.0));
    overview_shortcut(&mut rt);
    assert!(rt.find("overview-group-Running").is_none());
    assert!(rt.find("overview-group-Settled").is_some());
    fill(&mut rt, "overview-search", "keyboard focus");
    assert!(rt.find("overview-session-3").is_some());
    let event = |method: &str| {
        Event::Codex(caelum_protocol::CodexEvent {
            project_path: "/projects/rune".into(),
            method: method.into(),
            params: serde_json::json!({"threadId":"fixture-3", "turn":{"id":"turn"}}),
            request_id: None,
        })
    };
    rt.update(|s, _| assert!(live_mut(s).apply_events([event("turn/started")])));
    advance(&mut rt, 0.25);
    assert!(rt.find("overview-group-Running").is_some());
    assert!(tile_shows(&rt, "overview-session-3", "Running"));
    let spinning_arcs = |rt: &Runtime<Workspace>| {
        rt.elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("overview-spinner-arc")
                    && e.loop_phase.is_some()
            })
            .collect::<Vec<_>>()
    };
    let active = spinning_arcs(&rt);
    assert!(
        !active
            .iter()
            .any(|e| e.path.contains("overview-group-Running")),
        "activity belongs to the running row"
    );
    assert!(
        active.iter().any(|e| e.path.contains("overview-session-3")),
        "running session row should show an active spinner"
    );
    rt.update(|s, _| assert!(live_mut(s).apply_events([event("turn/completed")])));
    advance(&mut rt, 0.25);
    assert!(rt.find("overview-group-Running").is_none());
    assert!(rt.find("overview-group-Settled").is_some());
    assert!(rt.find("overview-session-3").is_some());
    assert!(
        spinning_arcs(&rt).is_empty(),
        "idle overview should not keep spinners animating"
    );
}

#[test]
fn overview_windows_large_projects_and_finds_sessions_outside_the_sidebar_filter() {
    let mut rt = design_runtime("session-feed-many", (800.0, 620.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.preferences.session_scope = caelum_core::application::SessionScope::CurrentProject;
        l.panels.sessions.replace_text("no match");
        for session in l.app.sessions.iter_mut().filter(|s| s.title.ends_with('9')) {
            session.conversation.set_working(true);
        }
        assert_eq!(l.app.overview_sessions("").len(), 200);
    });
    click(&mut rt, "nav-overview");
    advance(&mut rt, 0.4);
    let mounted = rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("overview-session-"))
        })
        .count();
    assert!((1..64).contains(&mounted), "{mounted} mounted");
    let distant = "overview-session-1000";
    assert!(rt.find(distant).is_none());
    rt.update(|s, _| {
        live_mut(s)
            .overview
            .set_collapsed(crate::overview::Section::Settled, false)
    });
    advance(&mut rt, 0.2);
    rt.update(|_, tx| tx.scroll_center_in_instant("overview-scroll", distant));
    advance(&mut rt, 0.3);
    let anchor = element(&rt, distant);
    assert!((anchor.rect[3] - anchor.visible[3]).abs() < 1.0);
    // Removing and restoring the taller running section must preserve the keyed anchor.
    for collapsed in [true, false] {
        rt.update(|s, _| {
            live_mut(s)
                .overview
                .set_collapsed(crate::overview::Section::Running, collapsed);
        });
        advance(&mut rt, 0.4);
        assert!((element(&rt, distant).rect[1] - anchor.rect[1]).abs() < 1.0);
    }
    fill(&mut rt, "overview-search", "Historical session 1999");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(rt.state.title(), "Historical session 1999");
    assert_eq!(live(&rt.state).panels.sessions.text, "no match");
}

#[test]
fn overview_opens_the_scoped_vm_thread_and_preserves_its_draft() {
    let mut rt = design_runtime("", (1440.0, 1000.0));
    rt.update(|s, _| {
        crate::remote::scene(s, "remote-working");
        live_mut(s).app.sessions[0].conversation.set_working(true);
    });
    advance(&mut rt, 0.3);
    fill(
        &mut rt,
        "remote-draft-checkout-example",
        "Keep this VM draft",
    );
    overview_shortcut(&mut rt);
    let target = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.role == "button"
                && e.path.contains("conversation-overview")
                && e.label.as_deref() == Some("Add a health check and show me the changes.")
        })
        .expect("scoped VM row");
    let vm = target.key.unwrap();
    assert!(tile_shows(&rt, &vm, "dev-01"));
    assert!(tile_shows(&rt, &vm, "Running cargo"));
    assert!(tile_shows(&rt, &vm, "Draft"));
    click(&mut rt, "overview-session-0");
    click(&mut rt, "overview-preview-open");
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    overview_shortcut(&mut rt);
    click(&mut rt, &vm);
    click(&mut rt, "overview-preview-open");
    let l = live(&rt.state);
    assert!(l.managed_thread());
    assert_eq!(
        l.app.remote.saved.selected.as_deref(),
        Some("checkout-example")
    );
    assert_eq!(
        element(&rt, "remote-draft-checkout-example")
            .text
            .as_deref(),
        Some("Keep this VM draft")
    );
}

#[test]
fn request_shortcut_leads_to_the_actual_input_and_the_menu_browses_prompts() {
    let mut rt = design_runtime("conversation-overview", (1280., 1000.));
    click(&mut rt, "overview-requests");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    let selected = live(&rt.state).app.selected.unwrap();
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    match selected {
        1 => assert!(rt.find("question-submit-retry-choice").is_some()),
        4 => assert!(rt.find("allow-once-preview-site").is_some()),
        _ => panic!("selected {selected} instead of a session needing input"),
    }
    reveal(&mut rt, "live-session-0");
    click(&mut rt, "live-session-0");
    assert_eq!(live(&rt.state).app.selected, Some(0));
    let before = live(&rt.state).drafts[0].text.clone();
    choose_workspace_action(&mut rt, "Timeline");
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::Timeline));
    assert_eq!(live(&rt.state).commands.turns.as_ref().unwrap().index, 0);
    assert_eq!(live(&rt.state).drafts[0].text, before);
}

#[test]
fn overview_status_filters_isolate_a_section_and_restore_disclosures() {
    let mut rt = design_runtime("conversation-overview", (1280., 1000.));
    assert!(rt.find("overview-filter-running").is_some());
    assert!(rt.find("overview-filter-settled").is_some());
    assert!(rt.find("overview-session-0").is_none());
    fill(&mut rt, "overview-search", "Refine the session workspace");
    assert!(rt.find("overview-session-0").is_some());
    fill(&mut rt, "overview-search", "");
    click(&mut rt, "overview-filter-running");
    assert!(element(&rt, "overview-filter-running").item_selected);
    assert!(rt.find("overview-session-3").is_some());
    assert!(rt.find("overview-session-1").is_none());
    click(&mut rt, "overview-filter-settled");
    assert!(element(&rt, "overview-filter-settled").item_selected);
    assert!(rt.find("overview-session-3").is_none());
    assert!(rt.find("overview-session-0").is_some());
    click(&mut rt, "overview-filter-settled");
    assert!(!element(&rt, "overview-filter-settled").item_selected);
    assert!(rt.find("overview-session-1").is_some());
    assert!(rt.find("overview-session-0").is_none());
    click(&mut rt, "overview-group-Settled");
    assert!(rt.find("overview-session-0").is_some());
    click(&mut rt, "overview-filter-settled");
    click(&mut rt, "overview-group-Settled");
    assert!(rt.find("overview-session-0").is_none());
    click(&mut rt, "overview-filter-settled");
    assert!(rt.find("overview-session-0").is_some());
}

#[test]
fn peaceful_mode_hides_tool_calls_and_reasoning_via_menu_settings_and_palette() {
    let mut rt = design_runtime("session-feed", (1024.0, 720.0));
    rt.update(|s, _| {
        let session = &mut live_mut(s).app.sessions[0];
        session.conversation.entries = vec![
            Entry::new("u1".into(), EntryKind::User, "Run the build".into(), true),
            Entry::new(
                "r1".into(),
                EntryKind::Reasoning,
                "Checking workspace".into(),
                true,
            ),
            Entry::new("t1".into(), EntryKind::Tool, "cargo check".into(), true),
            Entry::new(
                "a1".into(),
                EntryKind::Assistant,
                "The build succeeded.".into(),
                true,
            ),
        ];
    });
    advance(&mut rt, 0.2);

    assert!(!live(&rt.state).app.preferences.peaceful_mode);
    assert!(rt.find("live-entry-0-u1").is_some());
    assert!(rt.find("live-entry-0-r1").is_some());
    assert!(rt.find("live-entry-0-t1").is_some());
    assert!(rt.find("live-entry-0-a1").is_some());

    choose_workspace_action(&mut rt, "Peaceful mode");
    advance(&mut rt, 0.2);
    assert!(live(&rt.state).app.preferences.peaceful_mode);
    assert!(rt.find("live-entry-0-u1").is_some());
    assert!(rt.find("live-entry-0-r1").is_none());
    assert!(rt.find("live-entry-0-t1").is_none());
    assert!(rt.find("live-entry-0-a1").is_some());

    choose_workspace_action(&mut rt, "Peaceful mode");
    advance(&mut rt, 0.2);
    assert!(!live(&rt.state).app.preferences.peaceful_mode);
    assert!(rt.find("live-entry-0-r1").is_some());
    assert!(rt.find("live-entry-0-t1").is_some());

    key(
        &mut rt,
        Key::Command(','),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::Settings));
    reveal(&mut rt, "peaceful-mode-switch");
    click(&mut rt, "peaceful-mode-switch");
    advance(&mut rt, 0.2);
    assert!(live(&rt.state).app.preferences.peaceful_mode);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find("live-entry-0-t1").is_none());

    key(
        &mut rt,
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::Palette));
    rt.paste("peaceful");
    advance(&mut rt, 0.1);
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(!live(&rt.state).app.preferences.peaceful_mode);
    assert!(rt.find("live-entry-0-t1").is_some());
}

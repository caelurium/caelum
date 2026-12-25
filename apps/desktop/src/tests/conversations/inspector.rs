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
    assert!(element(&rt, "overview-session-2").item_selected);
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
    assert!(element(&rt, "overview-session-1").item_selected);
    for index in [4, 2] {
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
fn inbox_keeps_streaming_past_the_row_excerpt() {
    let mut rt = design_runtime("conversation-overview", (1280., 1000.));
    click(&mut rt, "overview-session-3");
    let delta = |text: &str| {
        Event::Codex(caelum_protocol::CodexEvent {
            project_path: "/projects/rune".into(),
            method: "item/agentMessage/delta".into(),
            params: serde_json::json!({"threadId":"fixture-3","itemId":"focus-progress","delta":text}),
            request_id: None,
        })
    };
    rt.update(|s, _| assert!(live_mut(s).apply_events([delta(&" progress".repeat(40))])));
    advance(&mut rt, 0.2);
    rt.update(|s, _| assert!(live_mut(s).apply_events([delta(" still streaming")])));
    advance(&mut rt, 0.2);
    assert!(tile_shows(&rt, "overview-preview-reply", "still streaming"));
}

#[test]
fn inbox_drops_the_previous_reply_and_edits_on_a_new_turn() {
    let mut rt = design_runtime("conversation-overview", (1280., 1000.));
    click(&mut rt, "overview-session-2");
    assert!(tile_shows(&rt, "overview-preview", "Edited files · 2"));
    rt.update(|s, _| {
        let conversation = &mut live_mut(s).app.sessions[2].conversation;
        conversation.entries.push(Entry::new(
            "next".into(),
            EntryKind::User,
            "Run the tests".into(),
            true,
        ));
        conversation.set_working(true);
    });
    advance(&mut rt, 0.3);
    assert!(tile_shows(&rt, "overview-preview", "Run the tests"));
    assert!(!tile_shows(&rt, "overview-preview", "Edited files"));
    assert!(rt.find("overview-preview-reply").is_none());
}

#[test]
fn inbox_shows_the_whole_queued_prompt_separately_from_the_last_exchange() {
    let mut rt = design_runtime("conversation-overview", (1280., 1000.));
    rt.update(|s, _| {
        let session = &mut live_mut(s).app.sessions[5];
        session.queue[0].text = "Compare build times.\n\nInclude a **cold** build.".into();
        session.conversation.entries.push(Entry::new(
            "earlier".into(),
            EntryKind::User,
            "List the build targets.".into(),
            true,
        ));
    });
    click(&mut rt, "overview-session-5");
    assert!(tile_shows(&rt, "overview-preview-queued", "build."));
    assert!(tile_shows(
        &rt,
        "overview-preview-prompt",
        "List the build targets."
    ));
}

#[test]
fn overview_does_not_pair_a_vm_prompt_with_an_earlier_reply() {
    use caelum_core::remote::{Line, Speaker, ToolState};
    let mut rt = design_runtime("", (1440., 900.));
    rt.update(|s, _| {
        crate::remote::scene(s, "remote-machine");
        let saved = &mut live_mut(s).app.remote.saved;
        let checkout = saved.checkouts.get_mut("checkout-example").unwrap();
        for (tool, state, path) in [
            ("Read", ToolState::Complete, "src/routes.rs"),
            ("Edit", ToolState::Complete, "src/server.rs"),
            ("Edit", ToolState::Complete, "src/server.rs"),
            ("Write", ToolState::Failed, "tests/health.rs"),
        ] {
            checkout.thread.lines.push(Line {
                tool_detail: Some(path.into()),
                ..Line::new(Speaker::Tool(state), tool)
            });
        }
    });
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    overview_shortcut(&mut rt);
    fill(&mut rt, "overview-search", "health check");
    assert!(tile_shows(
        &rt,
        "overview-preview",
        "I added a health check"
    ));
    assert!(tile_shows(&rt, "overview-preview", "Edited files · 1"));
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
    assert!(!tile_shows(&rt, "overview-preview", "Edited files"));
    assert!(!tile_shows(
        &rt,
        "conversation-overview",
        "I added a health check"
    ));
}

#[test]
fn usage_from_overview_fetches_limits_in_their_checkout_and_returns_to_the_filter() {
    use caelum_core::application::{Provider, Task};
    let mut rt = design_runtime("conversation-overview", (800., 620.));
    fill(&mut rt, "overview-search", "unchanged");
    click(&mut rt, "nav-usage");
    advance(&mut rt, 0.25);
    click(&mut rt, "usage-limits");
    let l = live_mut(&mut rt.state);
    assert_eq!(l.panels.overlay(), Some(Screen::Stats));
    assert_eq!(l.panels.modal(), None);
    assert!(l.app.commands().iter().any(|(_, c)| matches!(c,
        Command::Task(Task::Usage { project, provider: Provider::Antigravity }) if project == "/projects/rune"
    )));
    click(&mut rt, "stats-close");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Overview);
    assert_eq!(l.overview.search.text, "unchanged");
}

#[test]
fn stacked_overview_keeps_navigation_reachable_while_viewing_worktrees() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    rt.update(|s, _| crate::split::open_session(s, 3, crate::split::SplitOrientation::Horizontal));
    advance(&mut rt, 0.3);
    overview_shortcut(&mut rt);
    let search = element(&rt, "overview-search").rect;
    click(&mut rt, "overview-tab-worktrees");
    advance(&mut rt, 0.3);
    let tabs = element(&rt, "overview-tabs");
    assert!(tabs.visible[3] >= tabs.rect[3] - 1.);
    assert!(element(&rt, "overview-tab-worktrees").item_selected);
    click(&mut rt, "overview-tab-sessions");
    assert_eq!(element(&rt, "overview-search").rect, search);
    fill(&mut rt, "overview-search", "rune editor");
    assert!(rt.find("overview-worktrees").is_none());
    let hit = element(&rt, "overview-session-3");
    assert!(hit.visible[3] >= hit.rect[3] - 1.);
    assert!(hit.item_selected);
}

#[test]
fn wide_overview_starts_at_a_question_and_respects_an_explicit_close() {
    let mut rt = design_runtime("conversation-overview", (1280., 1000.));
    assert!(element(&rt, "overview-session-1").item_selected);
    assert!(tile_shows(
        &rt,
        "overview-preview",
        "Should a manual disconnect"
    ));
    assert!(tile_shows(&rt, "overview-preview", "Yes · No"));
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
    assert!(element(&rt, "overview-scroll").rect[2] > list.rect[2]);
    click(&mut rt, "overview-session-1");
    assert!(rt.find("overview-rail").is_some());
    click(&mut rt, "nav-pull-requests");
    fill(&mut rt, "overview-search", "rune #42");
    assert!(tile_shows(&rt, "overview-prs", "+124"));
    assert!(tile_shows(&rt, "overview-preview", "Desktop"));
    click(&mut rt, "overview-preview-open");
    assert_eq!(live(&rt.state).panels.screen, Screen::Review);
}

#[test]
fn session_preview_bounds_the_full_reply_and_marks_read_only_on_request() {
    let mut rt = design_runtime("conversation-overview", (1280., 1000.));
    let selected = live(&rt.state).app.selected;
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.questions.clear();
        app.approvals.clear();
        app.sessions[4].unread = false;
        let entries = &mut app.sessions[2].conversation.entries;
        let reply = entries.last_mut().unwrap();
        reply.text = format!("{}\n\n**Last line**", "A long paragraph.\n\n".repeat(40));
    });
    advance(&mut rt, 0.3);
    assert!(element(&rt, "overview-session-2").item_selected);
    let reply = element(&rt, "overview-preview-reply");
    assert!(reply.scroll_axes[1] && reply.rect[3] <= 320.);
    assert!(tile_shows(&rt, "overview-preview-reply", "Last line"));
    assert!(tile_shows(&rt, "overview-preview", "Edited files · 2"));
    assert!(live(&rt.state).app.sessions[2].unread);
    click(&mut rt, "overview-preview-mark-read");
    let l = live(&rt.state);
    assert!(!l.app.sessions[2].unread);
    assert_eq!(l.app.selected, selected);
    assert_eq!(l.panels.screen, Screen::Overview);
    assert!(rt.find("overview-rail").is_none());
}

#[test]
fn approval_detail_preserves_the_exact_request_and_scopes_the_grant_to_its_session() {
    use caelum_core::application::Reply;
    let mut rt = design_runtime("conversation-overview", (1280., 1000.));
    click(&mut rt, "overview-session-4");
    let prompt = live(&rt.state).app.approvals[0].clone();
    let owner = live(&rt.state).app.sessions[4].key().unwrap();
    assert!(tile_shows(&rt, "overview-preview", &prompt.description));
    assert!(
        element(&rt, "overview-approve-4")
            .path
            .contains("overview-preview")
    );
    assert!(
        element(&rt, "overview-deny-4")
            .path
            .contains("overview-preview")
    );
    click(&mut rt, "overview-allow-similar-4");
    assert!(!element(&rt, "overview-deny-4").focusable);
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let (request, _) = app.commands().into_iter().find(|(_, c)| {
            matches!(c, Command::Approve(p, caelum_protocol::ApprovalDecision::AllowOnce) if p == &prompt)
        }).unwrap();
        app.apply(Event::Approvals(vec![]));
        app.apply(Event::Completed(request, Ok(Reply::Done)));
        assert_eq!(app.approval_rules(&owner), prompt.repeatable.as_slice());
    });
    assert_eq!(live(&rt.state).panels.screen, Screen::Overview);
}

#[test]
fn sidebar_opens_a_full_height_pr_inbox_with_rendered_markdown_and_checks() {
    for size in [(900., 720.), (1120., 800.), (1280., 1000.), (1440., 1000.)] {
        let mut rt = design_runtime("pr-inbox-blocked", size);
        if size.0 == 900. {
            click(&mut rt, "sidebar-toggle");
            advance(&mut rt, 0.3);
        }
        click(&mut rt, "nav-pull-requests");
        advance(&mut rt, 0.4);
        let workspace = element(&rt, "pr-workspace").rect;
        let list = element(&rt, "pr-master").rect;
        let detail = element(&rt, "overview-preview").rect;
        assert!(
            (list[2] / workspace[2] - 0.37).abs() < 0.01,
            "{size:?} {list:?} {workspace:?}"
        );
        assert_eq!(detail[0] - (list[0] + list[2]), 1.);
        assert_eq!(list[3], detail[3]);
        assert_eq!(list[3], element(&rt, "conversation-overview").rect[3]);
        assert!(rt.find("overview-tabs").is_none());
        assert!(tile_shows(&rt, "workspace-titlebar", "Pull requests"));
        for id in [
            "pr-actions",
            "overview-preview-open",
            "overview-preview-session",
            "pr-more",
            "overview-preview-close",
        ] {
            let e = element(&rt, id);
            assert!(
                e.rect[0] + e.rect[2] <= detail[0] + detail[2] + 1.
                    && e.visible[2] >= e.rect[2] - 1.,
                "{size:?} {id}: {e:?}"
            );
        }
        let first = crate::code_view::source_key(
            "https://github.com/caelurium/caelum/pull/95",
            "pull-request",
        );
        assert!(element(&rt, &first).item_selected);
        for text in [
            "Open · 3",
            "Draft · 1",
            "1 failed",
            "4h ago",
            "+220",
            "−218",
        ] {
            assert!(tile_shows(&rt, "overview-prs", text), "{text}");
        }
        for text in [
            "Summary",
            "Files",
            "Checks",
            "1 check failed",
            "Changes requested",
            "desktop",
            "main ← feat/session-navigation",
            "12 files",
        ] {
            assert!(tile_shows(&rt, "overview-preview", text), "{text}");
        }
        assert!(element(&rt, "pr-tab-summary").item_selected);
        let description = element(&rt, "overview-preview-description");
        assert!(!description.scroll_axes[1] && description.rect[3] > 160.);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.path.starts_with(&description.path)
                    && e.text.as_deref() == Some("Session navigation"))
        );
        assert!(!tile_shows(&rt, "overview-preview-description", "**draft"));
        for text in ["Failed", "Running", "Cancelled", "Passed", "Previous build"] {
            assert!(tile_shows(&rt, "pr-checks", text), "{text}");
        }
        click(&mut rt, "pr-tab-checks");
        assert!(element(&rt, "pr-tab-checks").item_selected);
        assert!(rt.find("overview-preview-description").is_none());
        assert!(element(&rt, "check-logs-0").focusable);
        assert!(element(&rt, "check-fix-0").focusable);
        click(&mut rt, "pr-tab-files");
        assert!(element(&rt, "pr-tab-files").item_selected);
        assert!(rt.find("pr-checks").is_none());
        assert!(rt.find("pr-diff").is_some());
        click(&mut rt, "pr-tab-summary");
        assert!(rt.find("pr-diff").is_none());
        assert!(rt.find("overview-preview-description").is_some());
        assert_eq!(element(&rt, "pr-master").rect, list);
    }
}

#[test]
fn pr_filters_and_keyboard_navigation_follow_the_displayed_sort() {
    let mut rt = design_runtime("pr-inbox-blocked", (1280., 1000.));
    click(&mut rt, "nav-pull-requests");
    assert!(tile_shows(&rt, "pr-sort-trigger", "Updated"));
    assert!(tile_shows(&rt, "pr-status-trigger", "All"));
    let select = |rt: &mut Runtime<Workspace>, menu, option| {
        click(rt, menu);
        click(rt, option);
        advance(rt, 0.2);
    };
    select(&mut rt, "pr-sort-trigger", "option1");
    assert!(tile_shows(&rt, "pr-title", "Keep keyboard focus"));
    select(&mut rt, "pr-sort-trigger", "option2");
    assert!(tile_shows(&rt, "pr-title", "Make local builds"));
    click(&mut rt, "overview-search");
    key(&mut rt, Key::Down, Mods::default());
    assert!(tile_shows(&rt, "pr-title", "Restore session context"));
    select(&mut rt, "pr-status-trigger", "option1");
    assert!(!tile_shows(&rt, "overview-prs", "Draft"));
    select(&mut rt, "pr-status-trigger", "option2");
    assert!(tile_shows(&rt, "pr-title", "Ship the refreshed"));
    for option in ["option3", "option4"] {
        select(&mut rt, "pr-status-trigger", option);
        assert!(tile_shows(&rt, "overview-prs", "Open · 1"));
        assert!(tile_shows(&rt, "pr-title", "Restore session context"));
    }
    fill(&mut rt, "overview-search", "website");
    assert!(rt.find("overview-preview").is_none());
    assert!(tile_shows(&rt, "overview-scroll", "No matching"));
    click(&mut rt, "overview-search-clear");
    assert!(rt.find("overview-preview").is_some());
    click(&mut rt, "pr-more");
    let copy = menu_item(&rt, "pr-actions-menu", "Copy pull request URL");
    click(&mut rt, &copy.key.unwrap());
    assert!(!crate::context::is_open(&rt.state));
    click(&mut rt, "overview-preview-session");
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    assert_eq!(live(&rt.state).app.selected, Some(0));
}

#[test]
fn compact_pr_workspace_drills_into_a_single_detail_and_back() {
    let mut rt = design_runtime("vercel-pr-inbox", (800., 620.));
    click(&mut rt, "nav-pull-requests");
    advance(&mut rt, 0.3);
    let full = element(&rt, "pr-workspace").rect;
    assert_eq!(element(&rt, "pr-master").rect, full);
    assert!(rt.find("overview-preview").is_none());
    let first = crate::code_view::source_key(
        "https://github.com/caelurium/caelum/pull/95",
        "pull-request",
    );
    click(&mut rt, &first);
    advance(&mut rt, 0.3);
    assert!(rt.find("pr-master").is_none());
    assert_eq!(element(&rt, "overview-preview").rect, full);
    assert!(tile_shows(&rt, "overview-preview", "All checks passed"));
    for id in [
        "pr-actions",
        "overview-preview-open",
        "overview-preview-session",
        "pr-more",
        "overview-preview-close",
        "pr-metadata",
        "pr-tab-checks",
        "pr-branch",
    ] {
        let e = element(&rt, id);
        assert!(
            e.visible[2] >= e.rect[2] - 1. && e.visible[3] >= e.rect[3] - 1. && !e.text_cut,
            "{id}: {e:?}"
        );
    }
    click(&mut rt, "pr-tab-files");
    assert!(element(&rt, "pr-diff").visible[3] >= 200.);
    click(&mut rt, "overview-preview-file-src/composer.rs");
    assert_eq!(
        live(&rt.state).overview.prs.files.path(),
        Some("src/composer.rs")
    );
    click(&mut rt, "overview-preview-close");
    advance(&mut rt, 0.3);
    assert!(element(&rt, "overview-search").focused);
    assert!(rt.find("overview-preview").is_none());
    assert!(element(&rt, &first).item_selected);
    click(&mut rt, &first);
    assert!(element(&rt, "pr-tab-summary").item_selected);
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("overview-prs").is_some());
}

#[test]
fn worktree_inspector_tracks_the_filter_and_clears_with_it() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (1600., 950.));
    overview_shortcut(&mut rt);
    click(&mut rt, "overview-tab-worktrees");
    fill(&mut rt, "overview-search", "rune fix/ navigation");
    assert!(tile_shows(&rt, "overview-preview", "fix/key-navigation"));
    click(&mut rt, "overview-search-clear");
    assert!(rt.find("overview-rail").is_none());
}

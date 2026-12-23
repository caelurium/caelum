use super::*;

#[test]
fn a_second_review_from_overview_returns_to_the_original_vm_without_a_loop() {
    let mut rt = design_runtime("session-feed", (1280., 840.));
    rt.update(|s, _| crate::remote::scene(s, "remote-working"));
    advance(&mut rt, 0.3);
    fill(
        &mut rt,
        "remote-draft-checkout-example",
        "Keep the VM draft",
    );
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "rune #42");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(
        element(&rt, "back-to-session").label.as_deref(),
        Some("Back to session")
    );
    assert!(rt.find("review-split-right").is_none());
    let overview = |rt: &mut Runtime<Workspace>| {
        key(
            rt,
            Key::Command('j'),
            Mods {
                cmd: true,
                ..Default::default()
            },
        );
        advance(rt, 0.3);
    };
    overview(&mut rt);
    click(&mut rt, "overview-tab-prs");
    fill(&mut rt, "overview-search", "website #42");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(
        element(&rt, "back-to-session").label.as_deref(),
        Some("Back to Overview")
    );
    overview(&mut rt);
    assert_eq!(
        element(&rt, "overview-search").text.as_deref(),
        Some("website #42")
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(
        crate::live::live(&rt.state).panels.screen,
        crate::panels::Screen::Conversation
    );
    let draft = element(&rt, "remote-draft-checkout-example");
    assert!(draft.focused);
    assert_eq!(draft.text.as_deref(), Some("Keep the VM draft"));
}

#[test]
fn returning_from_review_keeps_the_clicked_result_and_overview_keyboard_focus() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    fill(&mut rt, "live-draft-0", "Back to this draft after Overview");
    click(&mut rt, "nav-overview");
    click(&mut rt, "overview-tab-prs");
    fill(&mut rt, "overview-search", "#42");
    let url = crate::live::live(&rt.state).app.open_pull_requests()[1]
        .1
        .url
        .clone();
    let row = crate::code_view::source_key(&url, "pull-request");
    assert!(!element(&rt, &row).item_selected);
    click(&mut rt, &row);
    assert!(rt.find("overview-prs").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, "overview-search").focused);
    click(&mut rt, &row);
    click(&mut rt, "overview-preview-open");
    for escape in [false, true] {
        advance(&mut rt, 0.2);
        assert_eq!(
            element(&rt, "back-to-session").label.as_deref(),
            Some("Back to Overview")
        );
        assert!(rt.find("review-split-right").is_none());
        if escape {
            key(&mut rt, Key::Escape, Mods::default());
        } else {
            click(&mut rt, "back-to-session");
        }
        advance(&mut rt, 0.3);
        assert!(element(&rt, "overview-search").focused);
        assert_eq!(element(&rt, "overview-search").text.as_deref(), Some("#42"));
        assert!(element(&rt, &row).item_selected);
        if !escape {
            key(&mut rt, Key::Enter, Mods::default());
        }
    }
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(
        element(&rt, "live-draft-0").text.as_deref(),
        Some("Back to this draft after Overview")
    );
}

#[test]
fn overview_can_browse_prs_in_one_column_and_return_after_expanding() {
    let mut rt = design_runtime("session-feed", (1280., 900.));
    click(&mut rt, "nav-overview");
    click(&mut rt, "overview-tab-prs");
    fill(&mut rt, "overview-search", "#42");
    let urls: Vec<_> = crate::live::live(&rt.state)
        .app
        .open_pull_requests()
        .into_iter()
        .map(|(_, pr)| pr.url.clone())
        .collect();
    let row = |i: usize| crate::code_view::source_key(&urls[i], "pull-request");
    key(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.3);
    assert!(element(&rt, &row(0)).item_selected);
    assert!(element(&rt, "review-header").rect[0] > element(&rt, "split-divider").rect[0]);
    click(&mut rt, &row(1));
    advance(&mut rt, 0.3);
    let l = crate::live::live(&rt.state);
    assert_eq!(l.panels.review.as_ref().unwrap().1, urls[1]);
    assert_eq!(l.split.deck.len(), 1);
    assert!(element(&rt, &row(1)).item_selected);
    click(&mut rt, "review-expand");
    advance(&mut rt, 0.2);
    assert!(rt.find("overview-search").is_none());
    click(&mut rt, "back-to-session");
    advance(&mut rt, 0.3);
    assert!(element(&rt, &row(1)).item_selected);
    assert!(rt.find("review-header").is_some());
    click(&mut rt, "split-close");
    advance(&mut rt, 0.3);
    assert!(element(&rt, "overview-search").focused);
    assert!(rt.find("review-header").is_none());
    secondary(&mut rt, &row(2));
    choose_context(&mut rt, "Open in split right");
    assert_eq!(
        crate::live::live(&rt.state)
            .panels
            .review
            .as_ref()
            .unwrap()
            .1,
        urls[2]
    );
    assert!(rt.find("split-right-pane").is_some());
}

#[test]
fn opening_a_pr_from_home_returns_to_the_unsent_home_draft() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    click(&mut rt, "nav-home");
    fill(&mut rt, "home-draft", "Start with these notes");
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "rune #42");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(
        element(&rt, "back-to-session").label.as_deref(),
        Some("Back to Home")
    );
    click(&mut rt, "back-to-session");
    advance(&mut rt, 0.3);
    let draft = element(&rt, "home-draft");
    assert!(draft.focused);
    assert_eq!(draft.text.as_deref(), Some("Start with these notes"));
    assert!(crate::live::live(&rt.state).app.selected.is_none());
}

#[test]
fn long_descriptions_leave_readiness_visible_and_checks_reachable_in_both_themes() {
    for dark in [false, true] {
        for size in [(800.0, 620.0), (1280.0, 1000.0)] {
            let app = spec();
            let mut state = crate::evaluation::design();
            crate::evaluation::scene(&mut state, "overview-long");
            let mut rt = Runtime::new(state, app.view, size, Env::new(dark, 1.0));
            rt.poll = app.poll;
            rt.on_key = app.on_key;
            advance(&mut rt, 0.5);
            assert!(element(&rt, "review-header").rect[3] < 170.0);
            assert!(
                element(&rt, "review-title").rect[3] <= 2. * crate::theme::page_title().line_height
            );
            for key in [
                "review-approval",
                "review-check-summary",
                "review-branch",
                "merge-controls",
            ] {
                let e = element(&rt, key);
                assert!(
                    e.visible[3] >= e.rect[3] - 1.0,
                    "{size:?} {key} is clipped: {e:?}"
                );
            }
            let readiness = element(&rt, "review-merge-box");
            let description = element(&rt, "review-description");
            assert!(
                description.visible[3] >= 150.,
                "the body should be readable immediately"
            );
            if size.0 == 800. {
                assert!(description.rect[1] >= readiness.rect[1] + readiness.rect[3]);
                assert!(rt.find("review-readiness-scroll").is_none());
            } else {
                assert!(description.rect[0] + description.rect[2] < readiness.rect[0]);
                let branch = element(&rt, "review-branch");
                assert!((description.rect[1] - branch.rect[1]).abs() < 4.);
                rt.update(|_, tx| tx.scroll_to_y("review-overview-scroll", 500.));
                advance(&mut rt, 0.3);
                assert!(element(&rt, "review-description").rect[1] < 0.);
                assert_eq!(element(&rt, "review-merge-box").rect, readiness.rect);
            }
            assert!(!element(&rt, "merge-pull-request").focusable);
            let failed_job = "Build native desktop / aarch64-apple-darwin";
            assert!(
                rt.elements().iter().any(|e| !e.exiting
                    && e.text.as_deref() == Some(failed_job)
                    && e.visible[3] > 0.)
            );
            click(&mut rt, "review-checks-toggle");
            assert_eq!(element(&rt, "review-checks-toggle").expanded, Some(true));
            assert_eq!(
                element(&rt, "check-name-0").text.as_deref(),
                Some(failed_job)
            );
            assert_eq!(
                element(&rt, "check-name-2").text.as_deref(),
                Some("Previous build")
            );
            for action in ["check-logs-0", "check-fix-0"] {
                let e = element(&rt, action);
                assert!(e.focusable && e.visible[2] >= e.rect[2] - 1., "{e:?}");
            }
            assert!(rt.find("check-logs-2").is_none());
            assert!(rt.find("check-fix-2").is_none());
            reveal(&mut rt, "merge-controls");
            click(&mut rt, "review-tab-1");
            let diff = rt
                .elements()
                .into_iter()
                .find(|e| e.path.ends_with("/diff/scroll") && !e.exiting)
                .unwrap();
            assert!(diff.visible[3] >= 240.0, "{size:?} code viewport: {diff:?}");
        }
    }
}

#[test]
fn a_cancelled_run_keeps_its_link_without_a_fix_or_a_missing_review_warning() {
    for width in [800., 1280.] {
        let mut rt = design_runtime("overview-image", (width, 720.));
        assert!(rt.find("review-approval").is_none());
        assert!(element(&rt, "merge-pull-request").focusable);
        assert_eq!(
            rt.elements()
                .iter()
                .filter(|e| !e.exiting && e.text.as_deref() == Some("Description"))
                .count(),
            1,
        );
        let preview = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.label.as_deref() == Some("Starry Columns background"))
            .unwrap();
        assert!(preview.focusable && preview.visible[3] > 80., "{preview:?}");
        assert!(
            element(&rt, "review-checks-toggle")
                .label
                .unwrap()
                .contains("1 cancelled · 2 passed")
        );
        click(&mut rt, "review-checks-toggle");
        assert_eq!(
            element(&rt, "check-name-0").text.as_deref(),
            Some("Previous build")
        );
        assert!(element(&rt, "check-0").focusable);
        assert!(rt.find("check-fix-0").is_none());
        assert!(rt.find("check-logs-0").is_none());
    }
}

#[test]
fn header_identity_refresh_and_back_follow_the_review_and_restore_its_session_draft() {
    use caelum_core::application::{Command, Provider, Scope, Task};

    let mut rt = design_runtime("overview", (800.0, 620.0));
    let target = (
        "/projects/caelum".to_owned(),
        "https://github.com/example/remote-repository/pull/42".to_owned(),
    );
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let previous = l.panels.review.take().unwrap();
        let mut review = l.app.services.reviews.remove(&previous).unwrap();
        let mut details = review.details().cloned().unwrap();
        details.pull_request.url = target.1.clone();
        details.pull_request.number = 42;
        details.pull_request.is_draft = true;
        details.state = "CLOSED".into();
        l.app.sessions[0].details = Some(caelum_protocol::SessionDetails {
            branch: Some("feature/follow-up".into()),
            branches: vec![details.head_ref_name.clone()],
            branch_is_current: false,
            changes: None,
        });
        review.set_details(details);
        l.drafts[0].replace_text("Continue the PR's café draft");
        l.drafts[0].set_selection(9, 17);
        l.app.services.reviews.insert(target.clone(), review);
        l.panels.review = Some(target.clone());
        l.app.projects.push(caelum_protocol::ProjectInfo {
            name: "Other".into(),
            path: "/projects/other".into(),
        });
        let index = l.app.new_session(Scope {
            project: "/projects/other".into(),
            provider: Provider::Codex,
        });
        l.app.sessions[index].draft = "Keep this other project's draft".into();
        l.sync_editors();
        l.app.services.revision += 1;
    });
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "review-repository").text.as_deref(),
        Some("example/remote-repository")
    );
    assert_eq!(element(&rt, "review-number").text.as_deref(), Some("#42"));
    assert_eq!(element(&rt, "review-state").text.as_deref(), Some("Closed"));
    assert!(rt.find("merge-pull-request").is_none());
    rt.state.live.as_mut().unwrap().app.commands();
    click(&mut rt, "review-refresh");
    let l = rt.state.live.as_mut().unwrap();
    assert!(l.app.commands().iter().any(|(_, c)| matches!(c, Command::Task(Task::Details { project, url }) if (project, url) == (&target.0, &target.1))));
    let index = l.app.selected.unwrap();
    assert_eq!(l.app.active_project.as_deref(), Some("/projects/other"));

    rt.update(|s, _| s.inspector.set_open(true));
    advance(&mut rt, 0.5);
    for key in [
        "back-to-session",
        "review-repository",
        "review-number",
        "review-state",
        "review-github",
        "review-refresh",
        "review-title",
    ] {
        let e = element(&rt, key);
        assert!(
            e.visible[2] > 0.0
                && e.visible[2] >= e.rect[2] - 1.0
                && e.visible[3] >= e.rect[3] - 1.0,
            "{key} is clipped: {e:?}"
        );
    }
    click(&mut rt, "back-to-session");
    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.app.active_project.as_deref(), Some("/projects/caelum"));
    assert_eq!(l.drafts[0].text, "Continue the PR's café draft");
    assert_eq!((l.drafts[0].anchor, l.drafts[0].focus), (9, 17));
    assert_eq!(l.drafts[index].text, "Keep this other project's draft");
    assert!(element(&rt, "live-draft-0").focused);
}

#[test]
fn loading_and_failed_reviews_keep_navigation_and_retained_content_accessible() {
    for scene in ["review-loading", "review-error", "overview-stale"] {
        let mut rt = design_runtime(scene, (800.0, 620.0));
        let selected = rt.state.live.as_ref().unwrap().app.selected;
        assert!(element(&rt, "review-number").visible[2] > 0.0);
        assert!(element(&rt, "review-refresh").focusable);
        if scene == "overview-stale" {
            reveal(&mut rt, "review-branch");
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.text.as_deref() == Some("Review request failed"))
            );
            click(&mut rt, "review-tab-1");
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.path.ends_with("/diff/scroll") && !e.exiting)
            );
        }
        click(&mut rt, "back-to-session");
        assert_eq!(
            rt.state.live.as_ref().unwrap().panels.screen,
            crate::panels::Screen::Conversation
        );
        assert_eq!(rt.state.live.as_ref().unwrap().app.selected, selected);
        assert!(element(&rt, &format!("live-draft-{}", selected.unwrap())).focused);
    }
}

#[test]
fn pull_request_rows_use_cached_lifecycle_state_for_merged_and_closed() {
    for (scene, label) in [("merge-merged", "Merged"), ("merge-closed", "Closed")] {
        for dark in [false, true] {
            let app = spec();
            let mut state = crate::evaluation::design();
            crate::evaluation::scene(&mut state, scene);
            let mut rt = Runtime::new(state, app.view, (1280.0, 1000.0), Env::new(dark, 1.0));
            rt.poll = app.poll;
            rt.on_key = app.on_key;
            rt.set_font_families(app.families.0, app.families.1);
            advance(&mut rt, 0.5);
            rt.update(crate::overview::open);
            advance(&mut rt, 0.3);
            click(&mut rt, "overview-tab-prs");
            let status = rt
                .elements()
                .into_iter()
                .find(|e| {
                    !e.exiting
                        && e.path.contains("overview-prs")
                        && e.label.as_deref() == Some(label)
                })
                .unwrap_or_else(|| panic!("missing {label} status for {scene} in {dark:?}"));
            let k = crate::theme::kit(dark);
            let expected = if label == "Merged" {
                crate::theme::merged_pull_request(&k)
            } else {
                k.c.danger.fg
            };
            assert_eq!(
                status.text_color,
                Some(expected),
                "{scene} must keep its lifecycle ink in the Overview list ({dark:?})"
            );
        }
    }
}

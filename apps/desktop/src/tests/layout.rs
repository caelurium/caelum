use super::*;

#[test]
fn resizing_across_the_activity_rail_breakpoint_keeps_one_navigation_surface() {
    let mut rt = design_runtime("messages", (1280., 900.));
    choose_workspace_action(&mut rt, "View local changes");
    for (width, wide) in [(1039., false), (1040., true), (1060., true), (800., false)] {
        rt.set_viewport((width, 900.), 1.);
        advance(&mut rt, 0.3);
        assert!(element(&rt, "main-pane").visible[2] >= 400.0, "{width}pt");
        for _ in 0..4 {
            rt.frame(1. / 60.);
            assert_eq!(rt.find("activity-rail").is_some(), wide, "{width}pt");
            let elements = rt.elements();
            for destination in ["Home", "Overview"] {
                let controls: Vec<_> = elements
                    .iter()
                    .filter(|e| {
                        !e.exiting
                            && e.focusable
                            && matches!(e.role, "button" | "tab" | "link")
                            && e.visible[2] > 0.
                            && e.visible[3] > 0.
                            && e.label.as_deref() == Some(destination)
                    })
                    .map(|e| &e.path)
                    .collect();
                assert_eq!(
                    controls.len(),
                    1,
                    "{destination} at {width}pt: {controls:?}"
                );
            }
        }
    }
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.3);
    assert!(rt.state.compact_sidebar.is_peeking());
    assert!(element(&rt, "nav-home").path.contains("compact-navigation"));
    assert_eq!(
        element(&rt, "sidebar-toggle").label.as_deref(),
        Some("Hide sidebar")
    );
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.3);
    assert!(!rt.state.compact_sidebar.is_peeking());
    assert!(element(&rt, "nav-home").path.contains("workspace-titlebar"));
    click(&mut rt, "close-inspector");
    advance(&mut rt, 0.3);
    assert!(rt.find("compact-navigation").is_some());
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.3);
    for (key, screen) in [
        ("nav-home", crate::panels::Screen::Home),
        ("nav-overview", crate::panels::Screen::Overview),
    ] {
        let button = element(&rt, key);
        assert!(button.path.contains("workspace-titlebar") && button.visible[2] >= 28.0);
        click(&mut rt, key);
        assert_eq!(crate::live::live(&rt.state).panels.screen, screen);
        assert!(!rt.state.sidebar.is_open());
    }
}

#[test]
fn reopening_the_inspector_does_not_reopen_a_temporary_sidebar() {
    for docked in [false, true] {
        let mut rt = design_runtime("changes-statuses", (800., 620.));
        rt.update(|s, _| {
            s.sidebar.set_open(docked);
            s.sidebar.set_width(310.);
        });
        assert!(rt.find("close-inspector").is_some());
        click(&mut rt, "sidebar-toggle");
        advance(&mut rt, 0.3);
        assert!(rt.find("live-session-0").is_some());
        let toggle = Mods {
            cmd: true,
            alt: true,
            ..Default::default()
        };
        key(&mut rt, Key::Command('i'), toggle);
        advance(&mut rt, 0.3);
        assert_eq!(rt.find("live-session-0").is_some(), docked);
        key(&mut rt, Key::Command('i'), toggle);
        advance(&mut rt, 0.3);
        assert!(rt.find("live-session-0").is_none());
        assert_eq!(rt.state.sidebar.is_open(), docked);
        assert_eq!(rt.state.sidebar.width(), 310.);
    }
}

#[test]
fn translucent_sidebar_follows_the_open_pane_only_on_macos() {
    let mut rt = design_runtime("messages", (800., 620.));
    assert!(rt.system_materials().is_empty());
    let opaque = element(&rt, "shell").fill;
    assert_eq!(opaque.a, 1.0);
    choose_workspace_action(&mut rt, "Settings…");
    advance(&mut rt, 0.3);
    reveal(&mut rt, "translucent-sidebar-switch");
    click(&mut rt, "translucent-sidebar-switch");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.4);
    if cfg!(target_os = "macos") {
        assert_eq!(element(&rt, "shell").fill.a, 0.0);
        assert_eq!(element(&rt, "main-pane").fill.a, 1.0);
        let pane = element(&rt, "sidebar-pane").rect;
        let draws = rt.system_materials();
        assert_eq!(draws.len(), 1);
        assert_eq!(draws[0].material, rune::SystemMaterial::Sidebar);
        let (bounds, _) = draws[0].points(rt.window_scale());
        assert!((bounds[0] - f64::from(pane[0])).abs() < 1.0);
        assert!((bounds[2] - f64::from(pane[2])).abs() < 1.0);
        assert!(bounds[1] >= f64::from(crate::ui::TITLEBAR_HEIGHT) - 1.0);
    } else {
        assert!(rt.system_materials().is_empty());
    }
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.4);
    assert!(rt.system_materials().is_empty());
    assert_eq!(element(&rt, "shell").fill, opaque);
}

#[test]
fn thread_rail_keeps_groups_and_on_demand_search_reachable_at_compact_and_wide() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("session-feed", size);
        let rail = size.0 >= 1040.0;
        assert_eq!(rt.find("compact-navigation").is_some(), !rail);
        assert!(rt.find("nav-overview").is_some());
        assert_eq!(rt.find("activity-rail").is_some(), rail);
        assert!(element(&rt, "sidebar-scroll").visible[3] >= 80.0);
        assert!(rt.elements().iter().any(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("thread-group-"))
        }));
        let row = element(&rt, "live-session-0");
        assert!(
            row.rect[3] <= crate::live::SESSION_ROW_HEIGHT + 1.0,
            "{row:?}"
        );
        assert!(rt.find("session-search").is_none());
        click(&mut rt, "search-sessions");
        assert!(element(&rt, "session-search").focused);
        fill(&mut rt, "session-search", "no result");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("No matching sessions"))
        );
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        assert!(rt.find("live-session-0").is_some());
        assert!(rt.find("session-search").is_none());
        key(
            &mut rt,
            Key::Command('f'),
            Mods {
                cmd: true,
                ..Default::default()
            },
        );
        advance(&mut rt, 0.2);
        assert!(element(&rt, "session-search").focused);
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        let group = rt
            .elements()
            .into_iter()
            .find_map(|element| element.key.filter(|key| key.starts_with("thread-group-")))
            .expect("temporal group");
        click(&mut rt, &group);
        assert_eq!(element(&rt, &group).expanded, Some(false));
        click(&mut rt, &group);
        assert_eq!(element(&rt, &group).expanded, Some(true));
        rt.update(|_, tx| tx.scroll_into_view("live-session-3"));
        advance(&mut rt, 0.2);
        click(&mut rt, "live-session-3");
        click(&mut rt, "search-sessions");
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        assert!(element(&rt, "live-session-3").focused);
        key(&mut rt, Key::Left, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(element(&rt, "thread-group-recent").expanded, Some(false));
        assert!(element(&rt, "thread-group-recent").focused);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(element(&rt, "thread-group-recent").expanded, Some(true));
    }
}

#[test]
fn compact_layout_keeps_the_composer_and_pane_controls_visible() {
    let mut rt = runtime((800.0, 620.0));
    click(&mut rt, "inspector-toggle");
    advance(&mut rt, 0.5);
    for key in [
        "draft-0",
        "send",
        "sidebar-toggle",
        "inspector-toggle",
        "close-inspector",
    ] {
        let e = element(&rt, key);
        assert!(
            e.rect[2] > 0.0 && e.rect[3] > 0.0,
            "{key} has a usable size"
        );
        for (actual, visible) in e.rect.into_iter().zip(e.visible) {
            assert!(
                (actual - visible).abs() < 1.0,
                "{key} is clipped: {:?} vs {:?}",
                e.rect,
                e.visible
            );
        }
    }
    click(&mut rt, "new-session");
    rt.paste("A new draft");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.selected, 2);
    assert_eq!(
        rt.state.active().draft.text,
        "A new draft",
        "new sessions focus their composer"
    );
}

#[test]
fn compact_live_inspector_and_modals_preserve_the_composer_and_focus() {
    let mut rt = live_runtime_size((800.0, 620.0));
    click(&mut rt, "live-draft-0");
    rt.paste("Keep this compact draft");
    choose_workspace_action(&mut rt, "View local changes");
    advance(&mut rt, 0.5);
    for screen in ["nav-files", "nav-changes"] {
        click(&mut rt, screen);
        for key in ["live-draft-0", "send", "close-inspector", "model-trigger"] {
            let e = element(&rt, key);
            assert!(e.rect[2] > 0.0 && e.rect[3] > 0.0);
            assert!(
                e.rect
                    .into_iter()
                    .zip(e.visible)
                    .all(|(a, b)| (a - b).abs() < 1.0),
                "{screen}: {key} is clipped: {:?} vs {:?}",
                e.rect,
                e.visible
            );
        }
    }
    click(&mut rt, "close-inspector");
    advance(&mut rt, 0.5);
    for screen in ["Settings…", "session-actions-0"] {
        if screen == "Settings…" {
            choose_workspace_action(&mut rt, screen);
        } else {
            click(&mut rt, screen);
        }
        let dialog = element(
            &rt,
            if screen == "session-actions-0" {
                "session-menu"
            } else if screen == "Settings…" {
                "settings-page"
            } else {
                "workspace-dialog"
            },
        );
        assert!(
            dialog
                .rect
                .into_iter()
                .zip(dialog.visible)
                .all(|(a, b)| (a - b).abs() < 1.0)
        );
        if screen == "Settings…" {
            assert!(rt.find("live-draft-0").is_none());
        } else {
            rt.paste("must not enter the background composer");
            assert_eq!(
                rt.state.live.as_ref().unwrap().drafts[0].text,
                "Keep this compact draft"
            );
            click(&mut rt, "live-draft-0");
            if rt.state.live.as_ref().unwrap().panels.overlay().is_some() {
                rt.paste("must not enter the background composer");
            }
        }
        assert_eq!(
            rt.state.live.as_ref().unwrap().drafts[0].text,
            "Keep this compact draft"
        );
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.4);
        assert!(rt.state.live.as_ref().unwrap().panels.overlay().is_none());
    }
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Keep this compact draft"
    );
}

#[test]
fn wide_overlays_clamp_to_narrow_windows() {
    let mut rt = live_runtime_size((600.0, 620.0));
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    let dialog = element(&rt, "workspace-dialog");
    assert!(
        dialog.rect[2] <= 600.0 - 24.0 + 0.5,
        "palette overflowed: {dialog:?}"
    );
    assert!(
        dialog
            .rect
            .into_iter()
            .zip(dialog.visible)
            .all(|(a, b)| (a - b).abs() < 1.0),
        "palette clipped: {dialog:?}"
    );
}

#[test]
fn two_thousand_entries_and_six_streams_keep_the_native_tree_bounded() {
    let app = spec();
    let mut rt = Runtime::new(
        crate::evaluation::workspace(),
        app.view,
        (1280.0, 1000.0),
        Env::new(true, 1.0),
    );
    rt.poll = app.poll;
    advance(&mut rt, 0.6);
    let mut times = Vec::new();
    for _ in 0..120 {
        let start = std::time::Instant::now();
        rt.frame(1.0 / 60.0);
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    let mounted = rt
        .elements()
        .iter()
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|key| key.starts_with("live-entry-"))
        })
        .count();
    assert!(
        mounted < 120,
        "history must be virtualized, mounted {mounted}"
    );
    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(live.app.sessions[0].conversation.entries.len(), 2001);
    assert!(live.app.sessions.iter().all(|s| s.working()));
    println!(
        "2,000 entries × 6 sessions: {mounted} mounted entries; CPU frame p50 {:.2} ms, p95 {:.2} ms (headless, not GPU presentation)",
        times[60], times[114]
    );
    click(&mut rt, "live-draft-0");
    rt.paste("Draft remains editable while six sessions stream");
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Draft remains editable while six sessions stream"
    );
}

#[test]
fn outer_resize_switches_rail_and_compact_navigation_below_the_titlebar() {
    let mut rt = live_runtime_size((1039.0, 800.0));
    for (width, rail) in [(1039.0, false), (1040.0, true), (1060.0, true)] {
        rt.set_viewport((width, 800.0), 1.0);
        advance(&mut rt, 0.4);
        assert_eq!(rt.find("activity-rail").is_some(), rail, "{width}");
        assert_eq!(rt.find("compact-navigation").is_some(), !rail, "{width}");
        assert!(rt.find("nav-overview").is_some(), "{width}");
        if rail {
            let titlebar = element(&rt, "workspace-titlebar");
            let rail = element(&rt, "activity-rail");
            let divider = element(&rt, "activity-rail-divider");
            assert!(rail.rect[1] >= titlebar.rect[3] - 1.0, "{width}");
            assert!(divider.rect[1] >= titlebar.rect[3] - 1.0, "{width}");
        }
    }
    for screen in [crate::panels::Screen::Files, crate::panels::Screen::Changes] {
        rt.update(|s, _| crate::panels::show(s, screen));
        advance(&mut rt, 0.4);
        assert!(element(&rt, "activity-rail").visible[2] >= 43.0);
        let titlebar = element(&rt, "workspace-titlebar");
        assert!(
            element(&rt, "activity-rail-divider").rect[1] >= titlebar.rect[3] - 1.0,
            "{screen:?}"
        );
    }
    rt.set_viewport((800.0, 620.0), 1.0);
    advance(&mut rt, 0.4);
    assert!(rt.find("activity-rail").is_none());
    assert!(
        element(&rt, "nav-overview")
            .path
            .contains("workspace-titlebar")
    );
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.4);
    assert!(rt.find("compact-navigation").is_some());
    assert!(rt.find("nav-home").is_some());
    assert!(rt.find("nav-overview").is_some());
    assert!(rt.find("nav-settings").is_some());
}

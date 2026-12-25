use super::*;

#[test]
fn compact_titlebar_keeps_the_thread_and_dock_controls_in_reach() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    assert!(rt.find("conversation-heading").is_none());
    assert!(rt.find("peaceful-mode-toggle").is_none());
    let project = element(&rt, "thread-project");
    let title = element(&rt, "group-title");
    assert_eq!(project.text.as_deref(), Some("caelum"));
    assert_eq!(title.text.as_deref(), Some("Refine the session workspace"));
    let mut right = title.rect[0] + title.rect[2];
    for key in [
        "thread-tabs-new",
        "files-toggle",
        "terminal-toggle",
        "workspace-trigger",
    ] {
        let button = element(&rt, key);
        assert!(
            button.rect[0] >= right && button.visible[2] >= 20.,
            "{button:?}"
        );
        right = button.rect[0] + button.rect[2];
    }
    click(&mut rt, "files-toggle");
    advance(&mut rt, 0.4);
    assert_eq!(element(&rt, "files-toggle").expanded, Some(true));
    click(&mut rt, "nav-changes");
    assert_eq!(element(&rt, "files-toggle").expanded, Some(false));
    click(&mut rt, "files-toggle");
    assert_eq!(
        crate::live::live(&rt.state).panels.inspector,
        crate::panels::Screen::Files
    );
    click(&mut rt, "files-toggle");
    advance(&mut rt, 0.4);
    assert!(!rt.state.inspector.is_open());
    click(&mut rt, "live-session-3");
    advance(&mut rt, 0.4);
    assert!(rt.find("thread-project").is_none());
    assert!(rt.find("t-local-0").is_some() && rt.find("t-local-3").is_some());
}

#[test]
fn resizing_with_an_inspector_keeps_one_navigation_surface() {
    let mut rt = design_runtime("messages", (1280., 900.));
    choose_workspace_action(&mut rt, "View local changes");
    for width in [1039., 1040., 1060., 800.] {
        rt.set_viewport((width, 900.), 1.);
        advance(&mut rt, 0.3);
        assert!(element(&rt, "main-pane").visible[2] >= 400.0, "{width}pt");
        for _ in 0..4 {
            rt.frame(1. / 60.);
            let elements = rt.elements();
            for destination in ["Home", "Pull requests"] {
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
    assert!(element(&rt, "nav-home").path.contains("sidebar-navigation"));
    assert_eq!(
        element(&rt, "sidebar-toggle").label.as_deref(),
        Some("Hide sidebar")
    );
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.3);
    assert!(!rt.state.compact_sidebar.is_peeking());
    assert!(element(&rt, "nav-home").path.contains("workspace-titlebar"));
    let (x, y) = rt.find("nav-home").unwrap();
    click(&mut rt, "nav-home");
    advance(&mut rt, 0.3);
    assert!(rt.find("close-inspector").is_none());
    let inbox = rt.find("nav-pull-requests").unwrap();
    click(&mut rt, "nav-pull-requests");
    assert_eq!(rt.find("nav-pull-requests"), Some(inbox));
    assert!(rt.find("rail-back").is_none());
    click(&mut rt, "nav-pull-requests");
    assert_eq!(rt.find("nav-home"), Some((x, y)));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    advance(&mut rt, 0.3);
    assert_eq!(rt.find("nav-home"), Some((x, y)));
    click(&mut rt, "close-inspector");
    advance(&mut rt, 0.3);
    assert!(rt.find("sidebar-navigation").is_some());
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.3);
    for (key, screen) in [
        ("nav-home", crate::panels::Screen::Home),
        ("nav-pull-requests", crate::panels::Screen::Overview),
    ] {
        let button = element(&rt, key);
        assert!(button.path.contains("workspace-titlebar") && button.visible[2] >= 28.0);
        click(&mut rt, key);
        assert_eq!(crate::live::live(&rt.state).panels.screen, screen);
        assert!(!rt.state.sidebar.is_open());
    }
}

#[test]
fn overview_parks_the_inspector_and_terminal_but_keeps_the_sidebar() {
    use crate::{
        live::live,
        panels::{self, Screen},
    };
    let mut rt = design_runtime("vercel-workspace", (1440., 950.));
    rt.update(|s, _| {
        s.inspector.set_width(316.);
        panels::show(s, Screen::Changes);
    });
    advance(&mut rt, 0.4);
    assert!(live(&rt.state).panels.terminal.is_open());
    let sidebar = element(&rt, "sidebar-pane").rect;
    overview_shortcut(&mut rt);
    assert_eq!(element(&rt, "sidebar-pane").rect, sidebar);
    assert!(rt.find("terminal-column").is_none());
    assert!(rt.find("inspector-panel").is_none());
    rt.update(|s, _| panels::show(s, Screen::Files));
    advance(&mut rt, 0.4);
    assert!(rt.find("file-search").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.5);
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    assert_eq!(live(&rt.state).panels.inspector, Screen::Changes);
    assert!(rt.state.inspector.is_open());
    assert_eq!(rt.state.inspector.width(), 316.);
    assert!(rt.state.sidebar_visible());
    assert!(rt.find("terminal-column").is_some());
}

#[test]
fn overview_keeps_compact_navigation_when_other_docks_are_parked() {
    for scene in ["vercel-workspace", "changes-statuses"] {
        let mut rt = design_runtime(scene, (800., 620.));
        let toggle = element(&rt, "sidebar-toggle").target;
        assert!(
            element(&rt, "nav-pull-requests")
                .path
                .contains("workspace-titlebar")
        );
        overview_shortcut(&mut rt);
        assert!(!rt.state.sidebar_visible());
        assert_eq!(element(&rt, "sidebar-toggle").rect, toggle);
        click(&mut rt, "sidebar-toggle");
        advance(&mut rt, 0.4);
        assert!(rt.state.compact_sidebar.is_peeking());
        assert!(rt.find("sidebar-navigation").is_some());
        click(&mut rt, "sidebar-toggle");
        advance(&mut rt, 0.4);
        click(&mut rt, "overview-back");
        advance(&mut rt, 0.4);
        assert_eq!(element(&rt, "sidebar-toggle").rect, toggle);
        assert!(!rt.state.sidebar_visible());
        assert!(rt.state.sidebar.is_open());
    }
}

#[test]
fn overview_shares_sidebar_visibility_and_width_with_conversations() {
    for (size, open) in [((800., 620.), false), ((1280., 1000.), true)] {
        let mut rt = design_runtime("session-feed", size);
        rt.update(|s, _| {
            s.sidebar.set_width(300.);
            s.sidebar.set_open(open);
        });
        advance(&mut rt, 0.4);
        let toggle = element(&rt, "sidebar-toggle").target;
        let main = element(&rt, "main-pane").target;
        overview_shortcut(&mut rt);
        assert_eq!(rt.state.sidebar_visible(), open);
        assert_eq!(rt.find("overview-back").is_some(), !open);
        assert_eq!(element(&rt, "sidebar-toggle").rect, toggle);
        assert_eq!(element(&rt, "main-pane").rect, main);
        if !open {
            click(&mut rt, "sidebar-toggle");
            advance(&mut rt, 0.4);
        }
        assert_eq!(element(&rt, "sidebar-pane").rect[2], 300.);
        let (x, y) = rt.find("sidebar-grip").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_move(x - 40., y);
        rt.pointer_up(x - 40., y);
        advance(&mut rt, 0.4);
        assert_eq!(element(&rt, "sidebar-pane").rect[2], 260.);
        assert_eq!(element(&rt, "workspace-canvas").rect[0], 260.);
        assert_eq!(element(&rt, "conversation-overview").rect[0], 261.);
        assert!(element(&rt, "overview-tab-sessions").visible[0] >= 260.);
        assert!(element(&rt, "overview-filter-unread").visible[0] >= 260.);
        let draft = if open {
            click(&mut rt, "sidebar-toggle");
            advance(&mut rt, 0.4);
            click(&mut rt, "overview-back");
            "live-draft-0"
        } else {
            click(&mut rt, "live-session-3");
            "live-draft-3"
        };
        advance(&mut rt, 0.4);
        assert_eq!(rt.state.sidebar_visible(), !open);
        assert_eq!(rt.state.sidebar.width(), 260.);
        assert!(element(&rt, draft).focused);
    }
}

#[test]
fn overview_swap_keeps_history_anchored_and_respects_reduced_motion() {
    for reduced in [false, true] {
        let mut rt = design_runtime("session-feed", (800., 620.));
        rt.set_system_reduced_motion(reduced);
        click(&mut rt, "live-session-3");
        assert_eq!(element(&rt, "conversation-pane").opacity, 1.);
        assert_eq!(element(&rt, "live-transcript-3").opacity, 1.);
        assert_eq!(element(&rt, "live-draft-3").opacity, 1.);
        advance(&mut rt, 0.4);
        let controls = [
            "sidebar-toggle",
            "rail-back",
            "rail-forward",
            "workspace-trigger",
        ];
        let positions =
            |rt: &Runtime<Workspace>| controls.map(|id| element(rt, id).rect.map(f32::round));
        let before = positions(&rt);
        for pane in ["overview-pane", "conversation-pane"] {
            key(
                &mut rt,
                Key::Command('j'),
                Mods {
                    cmd: true,
                    ..Default::default()
                },
            );
            assert_eq!(positions(&rt), before);
            assert_eq!(element(&rt, pane).opacity == 1., reduced);
            advance(&mut rt, 0.3);
            assert_eq!(element(&rt, pane).opacity, 1.);
            assert_eq!(positions(&rt), before);
        }
    }
}

#[test]
fn workspace_modes_fade_once_unless_motion_is_reduced() {
    for reduced in [false, true] {
        let mut rt = design_runtime("session-feed", (800., 620.));
        rt.set_system_reduced_motion(reduced);
        let mut swap = |pane: &str, open: fn(&mut Workspace)| {
            rt.update(|s, tx| {
                tx.animated();
                open(s);
            });
            advance(&mut rt, 0.05);
            let opacity = element(&rt, pane).opacity;
            assert!(
                opacity > 0. && (opacity == 1.) == reduced,
                "{pane}: {opacity}, reduced={reduced}"
            );
            advance(&mut rt, 0.12);
            assert_eq!(element(&rt, pane).opacity, 1., "{pane}");
        };
        swap("home-canvas", crate::home::open);
        swap("review-pane", |s| {
            crate::panels::open_review(
                s,
                "/projects/caelum".into(),
                "https://github.com/example/caelum/pull/1".into(),
            )
        });
        swap("settings-page", |s| {
            crate::panels::show(s, crate::panels::Screen::Settings)
        });
        key(&mut rt, Key::Escape, Mods::default());
        assert_eq!(element(&rt, "review-pane").opacity == 1., reduced);
        advance(&mut rt, 0.16);
        assert_eq!(element(&rt, "review-pane").opacity, 1.);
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
fn translucent_theme_covers_the_window_even_with_sidebar_hidden() {
    let mut rt = design_runtime("messages", (800., 620.));
    rt.update(|s, _| {
        let prefs = &mut s.live.as_mut().unwrap().app.preferences;
        prefs.translucent_sidebar = true;
        prefs.set_theme_family_for(true, "translucent");
    });
    advance(&mut rt, 0.3);
    for action in ["sidebar-toggle", "settings"] {
        if action == "settings" {
            choose_workspace_action(&mut rt, "Settings…");
        } else {
            click(&mut rt, action);
        }
        advance(&mut rt, 0.4);
        let draws = rt.system_materials();
        if cfg!(target_os = "macos") {
            assert_eq!(draws.len(), 1);
            let (bounds, _) = draws[0].points(rt.window_scale());
            assert!((bounds[2] - 800.).abs() < 1. && (bounds[3] - 620.).abs() < 1.);
        } else {
            assert!(draws.is_empty());
        }
    }
}

#[test]
fn translucent_sidebar_spans_the_shell_only_while_docked_on_macos() {
    let mut rt = design_runtime("messages", (800., 620.));
    assert!(rt.system_materials().is_empty());
    let opaque = element(&rt, "window-tint").fill;
    assert_eq!(opaque.a, 1.0);
    choose_workspace_action(&mut rt, "Settings…");
    advance(&mut rt, 0.3);
    reveal(&mut rt, "translucent-sidebar-switch");
    click(&mut rt, "translucent-sidebar-switch");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.4);
    if cfg!(target_os = "macos") {
        assert_eq!(element(&rt, "shell").fill.a, 0.0);
        assert_eq!(element(&rt, "workspace-canvas").fill.a, 1.0);
        let draws = rt.system_materials();
        assert_eq!(draws.len(), 1);
        assert_eq!(draws[0].material, rune::SystemMaterial::Sidebar);
        let (bounds, _) = draws[0].points(rt.window_scale());
        assert!(bounds[0].abs() < 1. && bounds[1].abs() < 1.);
        assert!((bounds[2] - 800.).abs() < 1. && (bounds[3] - 620.).abs() < 1.);
    } else {
        assert!(rt.system_materials().is_empty());
    }
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.4);
    assert!(rt.system_materials().is_empty());
    assert_eq!(element(&rt, "window-tint").fill, opaque);
}

#[test]
fn project_sidebar_keeps_groups_and_on_demand_search_reachable_at_compact_and_wide() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("session-feed", size);
        assert!(rt.find("sidebar-navigation").is_some());
        assert!(rt.find("nav-overview").is_none());
        assert!(rt.find("nav-pull-requests").is_some());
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
        let group = "thread-group-project-/projects/rune";
        click(&mut rt, group);
        assert_eq!(element(&rt, group).expanded, Some(false));
        assert!(rt.find("live-session-3").is_none());
        click(&mut rt, "search-sessions");
        fill(&mut rt, "session-search", "focus");
        assert!(rt.find("live-session-3").is_some());
        assert!(rt.find(group).is_none());
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(element(&rt, group).expanded, Some(false));
        click(&mut rt, "live-session-4");
        key(&mut rt, Key::Up, Mods::default());
        advance(&mut rt, 0.2);
        assert!(element(&rt, group).focused);
        key(&mut rt, Key::Right, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(element(&rt, group).expanded, Some(true));
        assert!(element(&rt, "live-session-3").focused);
        assert_eq!(crate::live::live(&rt.state).app.selected, Some(4));
        key(&mut rt, Key::Left, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(element(&rt, group).expanded, Some(false));
        assert!(element(&rt, "live-session-4").item_selected);
        key(&mut rt, Key::Right, Mods::default());
        advance(&mut rt, 0.2);
        click(&mut rt, "live-session-3");
        click(&mut rt, "search-sessions");
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        assert!(element(&rt, "live-session-3").focused);
        key(&mut rt, Key::Left, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(element(&rt, group).expanded, Some(false));
        assert!(element(&rt, group).focused);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(element(&rt, group).expanded, Some(true));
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
fn sidebar_footer_fits_five_icon_targets_and_moves_focus_horizontally() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    let destinations = [
        ("nav-home", "Home"),
        ("nav-pull-requests", "Pull requests"),
        ("nav-usage", "Usage"),
        ("nav-chats", "Chats"),
        ("nav-settings", "Settings"),
    ];
    for (width, size) in [
        (312., (1280., 1000.)),
        (220., (800., 620.)),
        (200., (800., 620.)),
    ] {
        rt.set_viewport(size, 1.);
        rt.update(|s, tx| {
            s.sidebar.set_width(width);
            tx.focus("nav-home", true);
        });
        advance(&mut rt, 0.4);
        let [x, y, w, h] = element(&rt, "sidebar-threads").rect;
        assert!((w - width).abs() < 1.);
        let header = element(&rt, "thread-actions").rect;
        assert!((header[1] - y).abs() < 1.);
        let nav = element(&rt, "sidebar-navigation").rect;
        assert!((nav[1] + nav[3] - y - h).abs() < 1.);
        let mut right = x;
        for (id, label) in destinations {
            let item = element(&rt, id);
            assert_eq!(item.label.as_deref(), Some(label));
            assert!(item.help.is_some() && item.focused, "{id}");
            assert_eq!(item.visible, item.rect, "{id} at {width}");
            let [left, top, width, height] = item.rect;
            assert!((28.0..=30.0).contains(&width) && (28.0..=30.0).contains(&height));
            assert!((top + height / 2. - nav[1] - nav[3] / 2.).abs() < 1.);
            assert!(left >= right + 2. && left + width <= x + w);
            if id != "nav-home" {
                assert!(left - right <= 4.);
            }
            right = left + width;
            key(&mut rt, Key::Right, Mods::default());
        }
        assert!(element(&rt, "nav-home").focused);
        for (id, _) in destinations.into_iter().rev() {
            key(&mut rt, Key::Left, Mods::default());
            assert!(element(&rt, id).focused, "{id}");
        }
        assert!(element(&rt, "live-session-0").item_selected);
    }
}

#[test]
fn active_destinations_return_to_the_draft_without_moving_the_pointer() {
    for size in [(800., 620.), (1280., 1000.)] {
        let mut rt = design_runtime("session-feed", size);
        fill(&mut rt, "live-draft-0", "Keep this draft");
        for (button, pane) in [
            ("nav-home", "home-draft"),
            ("nav-pull-requests", "pr-workspace"),
            ("nav-usage", "usage-tokens"),
            ("nav-settings", "settings-page"),
            ("nav-home", "home-draft"),
            ("nav-pull-requests", "pr-workspace"),
        ] {
            let (x, y) = rt.find(button).unwrap();
            click(&mut rt, button);
            advance(&mut rt, 0.3);
            assert!(rt.find(pane).is_some(), "{button} {size:?}");
            let back = element(&rt, button);
            assert!(back.item_selected, "{button} {size:?}");
            assert_eq!(back.help.as_deref(), Some("Back"));
            assert_eq!(back.label.as_deref(), Some("Back"));
            assert_eq!(rt.find(button), Some((x, y)), "{button} {size:?}");
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            advance(&mut rt, 0.4);
            assert!(rt.find(pane).is_none(), "{button} {size:?}");
            assert_eq!(
                element(&rt, "live-draft-0").text.as_deref(),
                Some("Keep this draft")
            );
            if button == "nav-settings" {
                click(&mut rt, "sidebar-toggle");
                advance(&mut rt, 0.3);
                assert!(rt.find("sidebar-navigation").is_none());
                assert!(rt.find("nav-overview").is_none());
            }
        }
    }
}

#[test]
fn usage_can_cover_the_inbox_and_return_to_its_search() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    click(&mut rt, "nav-pull-requests");
    fill(&mut rt, "overview-search", "rune");
    click(&mut rt, "nav-usage");
    assert!(element(&rt, "usage-tokens").item_selected);
    assert!(crate::live::live(&rt.state).commands.stats.target.is_some());
    assert!(!element(&rt, "nav-pull-requests").item_selected);
    click(&mut rt, "nav-usage");
    assert!(element(&rt, "nav-pull-requests").item_selected);
    assert_eq!(
        element(&rt, "overview-search").text.as_deref(),
        Some("rune")
    );
    click(&mut rt, "nav-usage");
    overview_shortcut(&mut rt);
    assert!(element(&rt, "overview-tab-sessions").item_selected);
    assert!(element(&rt, "overview-search").focused);
    assert!(crate::live::live(&rt.state).panels.route_screen().is_none());
}

#[test]
fn sidebar_owns_navigation_and_tabs_align_with_the_main_pane() {
    let mut rt = live_runtime_size((1039.0, 800.0));
    for width in [800.0, 1040.0, 1280.0] {
        rt.set_viewport((width, 800.0), 1.0);
        advance(&mut rt, 0.4);
        let navigation = element(&rt, "sidebar-navigation");
        let titlebar = element(&rt, "workspace-titlebar");
        assert!(navigation.rect[1] >= titlebar.rect[3] - 1.0, "{width}");
        let main = element(&rt, "main-pane");
        let tabs = element(&rt, "workspace-titlebar-tabs");
        assert!((tabs.rect[0] - main.rect[0]).abs() < 10., "{width}");
        assert!(navigation.rect[0] + navigation.rect[2] <= main.rect[0]);
    }
    for screen in [crate::panels::Screen::Files, crate::panels::Screen::Changes] {
        rt.update(|s, _| crate::panels::show(s, screen));
        advance(&mut rt, 0.4);
        assert!(element(&rt, "nav-pull-requests").visible[2] >= 28.);
        let titlebar = element(&rt, "workspace-titlebar");
        assert!(
            element(&rt, "sidebar-navigation").rect[1] >= titlebar.rect[3] - 1.0,
            "{screen:?}"
        );
    }
    rt.set_viewport((800.0, 620.0), 1.0);
    advance(&mut rt, 0.4);
    assert!(rt.find("activity-rail").is_none());
    assert!(
        element(&rt, "nav-pull-requests")
            .path
            .contains("workspace-titlebar")
    );
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.4);
    assert!(rt.find("sidebar-navigation").is_some());
    assert!(rt.find("nav-home").is_some());
    assert!(rt.find("nav-pull-requests").is_some());
    assert!(rt.find("nav-settings").is_some());
}

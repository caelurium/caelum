use super::*;
use caelum_core::application::{Command, Event, Provider, Reply, Scope};

#[test]
fn import_file_picker_belongs_to_the_settings_visit_that_opened_it() {
    use crate::{live::live_mut, panels};
    use caelum_core::application::Task;

    for reopen in [false, true] {
        let mut rt = design_runtime("about", (800., 620.));
        reveal(&mut rt, "import-settings");
        click(&mut rt, "import-settings");
        if reopen {
            rt.update(|s, tx| {
                panels::back(s, tx);
                panels::show(s, panels::Screen::Settings);
            });
        }
        rt.resolve_file_dialog(Some("/fixture/settings.json".into()))
            .unwrap();
        advance(&mut rt, 0.1);
        assert_eq!(
            live_mut(&mut rt.state)
                .app
                .commands()
                .iter()
                .any(|(_, cmd)| matches!(cmd,
                Command::Task(Task::ImportSettings { path }) if path == "/fixture/settings.json")),
            !reopen
        );
    }
}

fn settings_choices_request(rt: &mut Runtime<Workspace>, expected: &Scope) -> u64 {
    let app = &mut crate::live::live_mut(&mut rt.state).app;
    let mut requests = Vec::new();
    for (id, command) in app.commands() {
        match command {
            Command::Choices(scope) => {
                assert_eq!(&scope, expected);
                requests.push(id);
            }
            Command::Commands(_) => app.apply(Event::Completed(id, Ok(Reply::Commands(vec![])))),
            _ => {}
        }
    }
    let [id] = requests.as_slice() else {
        panic!("expected one Choices request for {expected:?}, got {requests:?}");
    };
    *id
}

#[test]
fn settings_provider_refresh_retries_the_selected_local_or_remote_scope() {
    for (scene, project, provider) in [
        (None, "/projects/caelum", Provider::OpenCode),
        (
            Some("remote-model-draft"),
            "boat://checkout/checkout-example",
            Provider::Codex,
        ),
    ] {
        let mut rt = design_runtime("", (800., 620.));
        if let Some(scene) = scene {
            rt.update(|s, _| crate::remote::scene(s, scene));
            advance(&mut rt, 0.2);
            let l = crate::live::live(&rt.state);
            assert!(l.managed_thread());
            assert!(l.app.active_project.is_none());
        }
        choose_workspace_action(&mut rt, "Settings…");
        click(&mut rt, "settings-providers");
        click(&mut rt, &format!("settings-provider-{}", provider.as_str()));
        let scope = Scope {
            project: project.into(),
            provider,
        };
        let first = settings_choices_request(&mut rt, &scope);
        rt.update(|s, _| {
            crate::live::live_mut(s).apply(Event::Completed(first, Err("Provider offline".into())))
        });
        advance(&mut rt, 0.2);
        assert!(rt.elements().iter().any(|e| {
            !e.exiting
                && e.path.contains("settings-scroll")
                && e.text.as_deref() == Some("Unavailable")
        }));

        click(&mut rt, "settings-provider-refresh");
        let retry = settings_choices_request(&mut rt, &scope);
        assert_ne!(retry, first);
    }
}

#[test]
fn vercel_theme_is_keyboard_selectable_and_retains_mode_and_accent_on_restore() {
    use caelum_core::application::{Event, Reply, Snapshot};
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("vercel-settings", size);
        click(&mut rt, "accent-violet");
        click(&mut rt, "Dark theme-trigger");
        click(&mut rt, "option0");
        rt.update(|_, tx| tx.focus("Dark theme-trigger", true));
        advance(&mut rt, 0.2);
        assert!(element(&rt, "Dark theme-trigger").focused);
        key(&mut rt, Key::Text(" ".into()), Mods::default());
        advance(&mut rt, 0.2);
        assert!(element(&rt, "option0").focused);
        key(&mut rt, Key::Down, Mods::default());
        advance(&mut rt, 0.1);
        assert!(element(&rt, "option1").focused);
        key(&mut rt, Key::Text(" ".into()), Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(
            rt.state.live.as_ref().unwrap().app.preferences.accent_color,
            "theme"
        );
        for mode in ["Light", "Dark"] {
            click(&mut rt, &format!("{mode} theme-trigger"));
            for (index, (_, family)) in crate::theme::FAMILIES.into_iter().enumerate() {
                let key = format!("option{index}");
                let card = element(&rt, &key);
                assert_eq!(card.label.as_deref(), Some(family));
                assert!(
                    card.rect
                        .iter()
                        .zip(card.visible)
                        .all(|(a, b)| (*a - b).abs() < 1.0),
                    "{card:?}"
                );
            }
            key(&mut rt, Key::Escape, Mods::default());
            advance(&mut rt, 0.2);
        }
        reveal(&mut rt, "accent-teal");
        click(&mut rt, "accent-teal");
        click(&mut rt, "Dark theme-trigger");
        click(&mut rt, "option1");
        rt.update(|_, tx| tx.scroll_to_y("settings-scroll", 0.0));
        advance(&mut rt, 0.3);
        for mode in ["light", "dark", "system"] {
            click(&mut rt, &format!("theme-{mode}"));
            advance(&mut rt, 0.3);
            let p = &rt.state.live.as_ref().unwrap().app.preferences;
            assert_eq!(p.theme, mode);
            assert_eq!(p.theme_family_for(true), "vercel");
            assert_eq!(p.accent_color, "teal");
        }
        let snapshot: Snapshot = serde_json::from_slice(
            &serde_json::to_vec(&rt.state.live.as_ref().unwrap().app.snapshot()).unwrap(),
        )
        .unwrap();
        let mut restored = caelum_core::application::Workspace::default();
        restored.enable_store("unused-fixture-state.json".into());
        let load = restored.commands().pop().unwrap().0;
        restored.apply(Event::Completed(
            load,
            Ok(Reply::Snapshot(Some(Box::new(snapshot)))),
        ));
        assert_eq!(restored.preferences.theme_family, "vercel");
        assert_eq!(restored.preferences.accent_color, "teal");
    }
    // rune::Color channels are already linear RGB.
    let luminance = |c: rune::Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    let ratio = |a: rune::Color, b: rune::Color| {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    };
    for dark in [false, true] {
        for (family, _) in crate::theme::FAMILIES {
            let k = crate::theme::appearance(dark, family, "theme");
            assert!(
                ratio(k.c.text_base, k.c.bg_base) >= 7.0,
                "unreadable {family} text: {dark}"
            );
            assert!(
                ratio(k.c.text_muted, k.c.bg_base) >= 4.5,
                "unreadable {family} muted text: {dark}"
            );
            assert!(
                ratio(k.c.text_faint, k.c.bg_base) >= 3.5,
                "unreadable {family} faint text: {dark}"
            );
            assert!(
                ratio(k.c.success.fg, k.c.bg_base) >= 4.5
                    && ratio(k.c.danger.fg, k.c.bg_base) >= 4.5
                    && ratio(k.c.warning.fg, k.c.bg_base) >= 4.5,
                "unreadable {family} semantic text: {dark}"
            );
            assert!(
                ratio(k.c.border_weak, k.c.layer_02) >= 1.09,
                "invisible {family} divider on layer_02: {dark}"
            );
            for accent in crate::theme::ACCENTS {
                let k = crate::theme::appearance(dark, family, accent);
                assert!(
                    ratio(k.c.submit_fg, k.c.bg_icon_button_contrast) >= 4.5,
                    "unreadable {family} submit control: {dark}, {accent}"
                );
                assert!(
                    ratio(k.c.text_contrast, k.c.bg_contrast) >= 4.5,
                    "unreadable {family} contrast control: {dark}, {accent}"
                );
            }
        }
    }
    let default_k = crate::theme::with_density(
        crate::theme::kit(true),
        caelum_core::application::TranscriptDensity::Comfortable,
    );
    let compact_k = crate::theme::with_density(
        crate::theme::kit(true),
        caelum_core::application::TranscriptDensity::Compact,
    );
    assert!(compact_k.ty.body.size < default_k.ty.body.size);
    assert!(compact_k.ty.body.line_height < default_k.ty.body.line_height);
    let high_k = crate::theme::with_contrast(crate::theme::kit(true), 1);
    assert_ne!(high_k.c.border_base, default_k.c.border_base);
    let mut prefs = caelum_core::application::Preferences::default();
    prefs.set_theme_family_for(true, "vercel");
    prefs.set_theme_family_for(false, "linear");
    assert_eq!(prefs.theme_family_for(true), "vercel");
    assert_eq!(prefs.theme_family_for(false), "linear");
    assert!(prefs.export_appearance_json().contains("\"vercel\""));
    prefs.reset_appearance();
    assert_eq!(prefs.theme_family_for(true), "caelum");
    assert_eq!(prefs.theme_family_for(false), "caelum");
    assert_eq!(prefs.contrast, 0);
}

#[test]
fn settings_pages_keep_controls_visible_and_reset_scrolling_on_navigation() {
    for size in [(704.0, 620.0), (800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("vercel-settings", size);
        assert!(rt.find("workspace-dialog").is_none());
        let surface = element(&rt, "settings-page");
        assert!(surface.rect[2] <= size.0 && surface.rect[3] <= size.1);
        let [x, y, w, h] = element(&rt, "settings-canvas").rect;
        assert_eq!(x + w, size.0 - 8.);
        assert_eq!(y + h, size.1 - 8.);
        if size.1 == 1000.0 {
            let last = element(&rt, "peaceful-mode-switch");
            assert!((last.visible[3] - last.rect[3]).abs() < 1.0, "{last:?}");
        }
        for page in crate::settings::Page::ALL {
            click(&mut rt, &page.key());
            advance(&mut rt, 0.3);
            assert_eq!(crate::live::live(&rt.state).panels.settings_page, page);
            for control in rt
                .elements()
                .into_iter()
                .filter(|e| !e.exiting && e.focusable && e.path.contains("settings-canvas"))
            {
                if control.visible[3] < control.rect[3] {
                    rt.update(|_, tx| {
                        tx.scroll_into_view(
                            control.key.clone().unwrap_or_else(|| control.path.clone()),
                        )
                    });
                    advance(&mut rt, 0.3);
                }
                let control = rt
                    .elements()
                    .into_iter()
                    .find(|e| e.path == control.path && !e.exiting)
                    .unwrap();
                assert!(
                    control
                        .rect
                        .iter()
                        .zip(control.visible)
                        .all(|(a, b)| (*a - b).abs() < 1.0),
                    "{page:?}: {control:?}"
                );
            }
        }
        click(&mut rt, "settings-notifications");
        key(&mut rt, Key::Down, Mods::default());
        assert!(element(&rt, "settings-providers").focused);
        key(&mut rt, Key::Text(" ".into()), Mods::default());
        assert!(element(&rt, "settings-providers").item_selected);
        assert!((element(&rt, "settings-model-trigger").rect[2] - 232.0).abs() < 1.0);
        rt.update(|s, _| {
            let app = &mut s.live.as_mut().unwrap().app;
            let scope = app.sessions[0].scope.clone();
            app.choices.get_mut(&scope).unwrap().models[0].name = "Friendly model name".into();
            app.preferences
                .providers
                .entry("codex".into())
                .or_default()
                .model = Some("Test model".into());
            app.notices
                .insert(scope, "Provider connection needs attention.\n".repeat(80));
        });
        advance(&mut rt, 0.3);
        assert!(element(&rt, "settings-page").rect[3] <= size.1);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.path.contains("settings-model-trigger")
                    && e.text.as_deref() == Some("Friendly model name"))
        );
        rt.update(|_, tx| tx.scroll_to_y("settings-scroll", 240.0));
        advance(&mut rt, 0.4);
        assert!(
            element(&rt, "settings-model-trigger").scrolled[1] > 100.0,
            "{size:?}"
        );
        click(&mut rt, "settings-appearance");
        click(&mut rt, "settings-providers");
        advance(&mut rt, 0.4);
        let control = element(&rt, "settings-model-trigger");
        assert!(control.scrolled[1].abs() < 1.0);
    }
}

#[test]
fn categorized_navigation_and_search_reach_every_page_in_sidebar_order() {
    use crate::settings::Page;
    let mut rt = design_runtime("settings", (800., 620.));
    rt.set_titlebar_inset(82.);
    advance(&mut rt, 0.3);
    let nav = element(&rt, "settings-navigation");
    let elements = rt.elements();
    let mut labels = Vec::new();
    for e in elements.iter().filter(|e| e.path.starts_with(&nav.path)) {
        assert!(!e.text_cut, "{e:?}");
        if matches!(e.role, "heading" | "tab") {
            assert_eq!(e.visible, e.rect);
            labels.push(e.text.as_deref().or(e.label.as_deref()).unwrap());
        }
    }
    assert_eq!(
        labels,
        [
            "Appearance",
            "Notifications",
            "Agents",
            "Providers",
            "Automations",
            "Code",
            "Worktrees",
            "Connections",
            "Remote machines",
            "About"
        ]
    );
    let footer = element(&rt, "settings-restore-defaults");
    assert_eq!(footer.rect, footer.visible);
    let navigation = element(&rt, "sidebar-navigation").rect;
    assert_eq!(footer.rect[1] + footer.rect[3] + 6., navigation[1]);
    assert_eq!(navigation[1] + navigation[3], 620.);
    let crumb = element(&rt, "settings-breadcrumb");
    assert_eq!(crumb.rect[0], element(&rt, "settings-canvas").rect[0]);
    let close = element(&rt, "workspace-back");
    assert_eq!(close.label.as_deref(), Some("Close Settings"));
    assert!(close.rect[0] > 740.);
    click(&mut rt, "settings-search");
    key(&mut rt, Key::Tab, Mods::default());
    for page in Page::ALL {
        if page != Page::Appearance {
            key(&mut rt, Key::Down, Mods::default());
        }
        assert!(element(&rt, &page.key()).focused);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.2);
        let elements = rt.elements();
        let title: Vec<_> = elements
            .iter()
            .filter(|e| !e.exiting && e.path.starts_with(&crumb.path))
            .filter_map(|e| e.text.as_deref())
            .collect();
        assert_eq!(title, ["Settings", "/", page.label()]);
    }
    key(&mut rt, Key::Up, Mods::default());
    assert!(element(&rt, "settings-remote machines").focused);
    let categories = [("Code", Page::Worktrees), ("Connections", Page::Remote)];
    for (query, page) in Page::ALL
        .map(|p| (p.label(), p))
        .into_iter()
        .chain(categories)
    {
        search_settings(&mut rt, query);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.2);
        assert!(element(&rt, &page.key()).focused);
        assert_eq!(crate::live::live(&rt.state).panels.settings_page, page);
    }
}

#[test]
fn wide_setting_controls_keep_their_width_and_wrap_below_the_label() {
    for (width, stacked) in [(500.0, false), (400.0, true)] {
        let mut rt = Runtime::new(
            (),
            |_, _| {
                crate::settings::setting_row(
                    "Setting",
                    "",
                    rune::row().w(296.0).h(32.0).key("control"),
                    &rune_kit::Kit::neutral(true),
                )
            },
            (width, 160.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let elements = rt.elements();
        let label = elements
            .iter()
            .find(|e| e.text.as_deref() == Some("Setting"))
            .unwrap();
        let control = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("control"))
            .unwrap();
        assert_eq!(control.rect[2], 296.0);
        if stacked {
            assert!(control.rect[1] >= label.rect[1] + label.rect[3]);
        } else {
            assert!(control.rect[0] >= label.rect[0] + label.rect[2]);
        }
    }
}

#[test]
fn settings_save_notice_keeps_retry_reachable_in_a_short_window() {
    use caelum_core::application::{Command, Event, Reply};
    let mut rt = design_runtime("vercel-settings", (660.0, 480.0));
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("settings.json");
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        app.enable_store(path.clone());
        let (load, _) = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Load(_)))
            .unwrap();
        app.apply(Event::Completed(load, Ok(Reply::Snapshot(None))));
        let (save, _) = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Save(..)))
            .unwrap();
        app.apply(Event::Completed(
            save,
            Err("Settings directory is read-only".into()),
        ));
    });
    advance(&mut rt, 0.3);
    let notice = element(&rt, "settings-save-error");
    assert_eq!(notice.role, "alert");
    assert!(rt.elements().iter().any(|e| {
        e.path.starts_with(&notice.path)
            && e.text.as_deref() == Some("Settings directory is read-only")
    }));
    assert!(
        element(&rt, "retry-settings-save")
            .path
            .starts_with(&notice.path)
    );
    reveal(&mut rt, "retry-settings-save");
    click(&mut rt, "retry-settings-save");
    assert!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .app
            .persistence_error()
            .is_none()
    );
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        let (id, store, snapshot) = app
            .commands()
            .into_iter()
            .find_map(|(id, command)| match command {
                Command::Save(store, snapshot) => Some((id, store, snapshot)),
                _ => None,
            })
            .expect("retry should schedule a new save");
        assert_eq!(store.0, path);
        store.save(&snapshot).unwrap();
        app.apply(Event::Completed(id, Ok(Reply::Done)));
        assert_eq!(
            store.load().unwrap().unwrap().preferences,
            snapshot.preferences
        );
    });
}

#[test]
fn about_update_checks_hide_stale_downloads_and_keep_errors_scoped() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    use caelum_protocol::{UpdateCheck, UpdateStatus};
    let mut rt = design_runtime("about", (800.0, 620.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    click(&mut rt, "copy-app-details");
    let details = clipboard.text().unwrap();
    for value in [
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        "MIT licence",
        caelum_core::updates::REPOSITORY_URL,
    ] {
        assert!(details.contains(value));
    }
    key(&mut rt, Key::Tab, Mods::default());
    assert!(element(&rt, "check-updates").focused);
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    advance(&mut rt, 0.2);
    let request = |rt: &mut Runtime<Workspace>| {
        rt.state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .into_iter()
            .find_map(|(id, command)| matches!(command, Command::Task(Task::Updates)).then_some(id))
            .unwrap()
    };
    let first = request(&mut rt);
    assert!(!element(&rt, "check-updates").focusable);
    let update = UpdateCheck {
        current_version: env!("CARGO_PKG_VERSION").into(),
        latest_version: "0.2.0".into(),
        status: UpdateStatus::Available,
        release_url: "https://github.com/caelurium/caelum/releases/tag/v0.2.0".into(),
        download_url: Some("https://github.com/caelurium/caelum/releases/download/v0.2.0/Caelum-v0.2.0-aarch64.dmg".into()),
    };
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.apply(Event::Completed(
            first,
            Ok(Reply::Task(TaskReply::Updates(update.clone()))),
        ))
    });
    advance(&mut rt, 0.3);
    assert!(element(&rt, "download-update").visible[3] >= 30.0);
    click(&mut rt, "check-updates");
    let retry = request(&mut rt);
    assert!(rt.find("download-update").is_none());
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        app.apply(Event::Completed(
            retry,
            Err("Update service is offline".into()),
        ));
        app.task(Task::ImportSettings {
            path: "old-settings.json".into(),
        });
        for (id, command) in app.commands() {
            if matches!(command, Command::Task(Task::ImportSettings { .. })) {
                app.apply(Event::Completed(id, Err("Invalid settings file".into())));
            }
        }
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("download-update").is_none());
    let status = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "status" && e.path.contains("about-updates"))
        .unwrap();
    assert!(
        status
            .label
            .as_ref()
            .unwrap()
            .contains("Update service is offline")
    );
    assert!(!status.label.unwrap().contains("Invalid settings file"));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Invalid settings file"))
    );
    click(&mut rt, "check-updates");
    let retry = request(&mut rt);
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.apply(Event::Completed(
            retry,
            Ok(Reply::Task(TaskReply::Updates(UpdateCheck {
                status: UpdateStatus::UpToDate,
                latest_version: env!("CARGO_PKG_VERSION").into(),
                ..update.clone()
            }))),
        ));
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("download-update").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("You’re up to date"))
    );
}

#[test]
fn about_release_states_fit_the_compact_dialog_and_offer_the_right_action() {
    for scene in [
        "about-checking",
        "about-current",
        "about-ahead",
        "about-release",
        "vercel-about-update",
    ] {
        let rt = design_runtime(scene, (800.0, 620.0));
        assert_eq!(
            rt.find("download-update").is_some(),
            scene == "vercel-about-update"
        );
        assert_eq!(rt.find("view-release").is_some(), scene == "about-release");
        for control in rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.focusable && e.path.contains("settings-scroll"))
        {
            assert!(
                control
                    .rect
                    .iter()
                    .zip(control.visible)
                    .all(|(a, b)| (*a - b).abs() < 1.0),
                "{scene}: {control:?}"
            );
        }
    }
}

#[test]
fn settings_dropdown_escape_dismisses_only_the_foremost_surface() {
    for dark in [false, true] {
        let app = spec();
        let mut state = crate::evaluation::design();
        crate::evaluation::scene(&mut state, "providers");
        state.live.as_mut().unwrap().app.sessions[0]
            .conversation
            .set_working(true);
        let mut rt = Runtime::new(state, app.view, (800.0, 620.0), Env::new(dark, 1.0));
        rt.poll = app.poll;
        rt.on_key = app.on_key;
        advance(&mut rt, 0.4);
        click(&mut rt, "Default effort-trigger");
        advance(&mut rt, 0.3);
        assert!(element(&rt, "option1").visible[3] > 20.0);
        click(&mut rt, "option1");
        assert_eq!(
            rt.state.live.as_ref().unwrap().app.preferences.providers["codex"]
                .effort
                .as_deref(),
            Some("Medium")
        );
        click(&mut rt, "Default effort-trigger");
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.3);
        assert!(
            rt.state
                .live
                .as_ref()
                .unwrap()
                .panels
                .settings_menu
                .is_none()
        );
        assert_eq!(
            rt.state.live.as_ref().unwrap().panels.overlay(),
            Some(crate::panels::Screen::Settings)
        );
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.3);
        assert!(rt.state.live.as_ref().unwrap().panels.overlay().is_none());
        assert!(!rt.state.live.as_ref().unwrap().app.sessions[0].stopping());
    }
}

#[test]
fn reopening_settings_after_external_dismissal_leaves_the_picker_closed() {
    let mut rt = design_runtime("providers", (800.0, 620.0));
    click(&mut rt, "Default effort-trigger");
    advance(&mut rt, 0.3);
    assert!(element(&rt, "option1").visible[3] > 0.0);
    rt.update(|s, _| crate::live::live_mut(s).panels.set_overlay(None));
    advance(&mut rt, 0.3);
    rt.update(|s, _| crate::panels::show(s, crate::panels::Screen::Settings));
    advance(&mut rt, 0.3);
    assert!(element(&rt, "Default effort-trigger").visible[3] > 0.0);
    assert!(rt.find("option1").is_none());
}

#[test]
fn settings_is_one_full_window_page_with_search_and_keyboard_results() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("", size);
        key(
            &mut rt,
            Key::Command(','),
            Mods {
                cmd: true,
                ..Default::default()
            },
        );
        advance(&mut rt, 0.3);
        assert_eq!(
            crate::live::live(&rt.state).panels.overlay(),
            Some(crate::panels::Screen::Settings)
        );
        assert!(rt.find("workspace-route-title").is_none());
        assert!(rt.find("activity-rail").is_none());
        assert!(rt.find("sidebar-toggle").is_none());
        let page = element(&rt, "settings-page");
        assert!(page.rect[2] <= size.0 && page.rect[3] <= size.1);

        search_settings(&mut rt, "contrast");
        let result = element(&rt, "settings-result-0");
        assert_eq!(result.label.as_deref(), Some("Contrast in Appearance"));
        assert!(result.item_selected);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        assert_eq!(
            crate::live::live(&rt.state).panels.settings_page,
            crate::settings::Page::Appearance
        );
        assert!(
            crate::live::live(&rt.state)
                .panels
                .settings_search
                .text
                .is_empty()
        );
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.3);
        assert!(crate::live::live(&rt.state).panels.overlay().is_none());
    }
}

#[test]
fn settings_search_matches_control_names_and_moves_through_results() {
    let mut rt = design_runtime("vercel-settings", (800.0, 620.0));
    search_settings(&mut rt, "copy");
    assert_eq!(
        element(&rt, "settings-result-0").label.as_deref(),
        Some("Copy JSON in Appearance")
    );
    key(&mut rt, Key::Down, Mods::default());
    advance(&mut rt, 0.2);
    let second = element(&rt, "settings-result-1");
    assert_eq!(second.label.as_deref(), Some("Copy app details in About"));
    assert!(second.item_selected);
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    let l = crate::live::live(&rt.state);
    assert_eq!(l.panels.settings_page, crate::settings::Page::About);
    assert!(l.panels.settings_search.text.is_empty());
}

#[test]
fn settings_restore_defaults_preserves_credentials_and_worktrees() {
    use caelum_core::application::Preferences;

    let mut rt = design_runtime("vercel-settings", (800.0, 620.0));
    rt.update(|s, _| {
        let p = &mut crate::live::live_mut(s).app.preferences;
        p.theme = "dark".into();
        p.accent_color = "rose".into();
        p.density = caelum_core::application::TranscriptDensity::Compact;
        p.contrast = 1;
        p.translucent_sidebar = true;
        p.notifications = false;
        p.notification_mode = "off".into();
        p.sound_volume = 0;
        p.background_shells = false;
        p.input_needed = false;
        p.worktree_idle_days = 30;
        p.weekly_worktree_cleanup = true;
        p.worktree_directory = "/tmp/keep-worktrees".into();
        p.trusted_worktree_setup
            .insert("/project".into(), "setup".into());
        p.providers.entry("codex".into()).or_default().model = Some("secret-model".into());
        p.favorite_models
            .entry("codex".into())
            .or_default()
            .push("secret-model".into());
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "settings-restore-defaults");
    advance(&mut rt, 0.3);
    let defaults = Preferences::default();
    let p = &crate::live::live(&rt.state).app.preferences;
    assert_eq!(p.theme, "system");
    assert_eq!(p.accent_color, "theme");
    assert_eq!(
        p.density,
        caelum_core::application::TranscriptDensity::Comfortable
    );
    assert_eq!(p.contrast, 0);
    assert!(!p.translucent_sidebar);
    assert!(p.notifications);
    assert_eq!(p.notification_mode, defaults.notification_mode);
    assert_eq!(p.sound_volume, defaults.sound_volume);
    assert!(p.background_shells);
    assert!(p.input_needed);
    assert_eq!(p.worktree_idle_days, defaults.worktree_idle_days);
    assert!(!p.weekly_worktree_cleanup);
    assert_eq!(p.worktree_directory, "/tmp/keep-worktrees");
    assert_eq!(
        p.trusted_worktree_setup.get("/project").map(String::as_str),
        Some("setup")
    );
    assert_eq!(p.providers["codex"].model.as_deref(), Some("secret-model"));
    assert_eq!(p.favorite_models["codex"], vec!["secret-model".to_string()]);
}

#[test]
fn settings_section_resets_only_touch_their_own_controls() {
    let mut rt = design_runtime("vercel-settings", (800.0, 620.0));
    click(&mut rt, "settings-worktrees");
    advance(&mut rt, 0.2);
    rt.update(|s, _| {
        let p = &mut crate::live::live_mut(s).app.preferences;
        p.worktree_idle_days = 30;
        p.weekly_worktree_cleanup = true;
        p.worktree_directory = "/tmp/keep-worktrees".into();
        p.accent_color = "rose".into();
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "reset-worktrees");
    advance(&mut rt, 0.2);
    let p = &crate::live::live(&rt.state).app.preferences;
    assert_eq!(p.worktree_idle_days, 7);
    assert!(!p.weekly_worktree_cleanup);
    assert_eq!(p.worktree_directory, "/tmp/keep-worktrees");
    assert_eq!(p.accent_color, "rose");

    click(&mut rt, "settings-notifications");
    advance(&mut rt, 0.2);
    rt.update(|s, _| {
        let p = &mut crate::live::live_mut(s).app.preferences;
        p.notifications = false;
        p.notification_mode = "off".into();
        p.sound_volume = 0;
        p.input_needed = false;
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "reset-notifications");
    advance(&mut rt, 0.2);
    let p = &crate::live::live(&rt.state).app.preferences;
    assert!(p.notifications);
    assert_eq!(p.notification_mode, "background");
    assert_eq!(p.sound_volume, 50);
    assert!(p.input_needed);
    assert_eq!(p.accent_color, "rose");
}

#[test]
fn settings_close_and_escape_restore_the_previous_focus() {
    for escape in [false, true] {
        let mut rt = design_runtime("", (1280.0, 1000.0));
        rt.update(|s, _| {
            crate::live::live_mut(s).focus_key = Some("workspace-trigger".into());
        });
        rt.update(|s, _| crate::settings::open(crate::live::live_mut(s)));
        advance(&mut rt, 0.3);
        assert_eq!(
            crate::live::live(&rt.state).panels.overlay(),
            Some(crate::panels::Screen::Settings)
        );
        if escape {
            key(&mut rt, Key::Escape, Mods::default());
        } else {
            click(&mut rt, "workspace-back");
        }
        advance(&mut rt, 0.3);
        let l = crate::live::live(&rt.state);
        assert!(l.panels.route_id().is_none());
        assert!(l.panels.overlay().is_none());
        assert!(element(&rt, "workspace-trigger").focused);
    }
}

#[test]
fn settings_search_reveals_a_below_fold_control_and_escape_restores_the_workflow() {
    let mut rt = design_runtime("", (800.0, 620.0));
    rt.update(|s, _| {
        crate::live::live_mut(s).focus_key = Some("workspace-trigger".into());
    });
    key(
        &mut rt,
        Key::Command(','),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.3);
    let before = element(&rt, "settings-row-peaceful-mode");
    assert!(
        before.visible[3] < before.rect[3] - 1.0,
        "Peaceful mode should start below the fold: {before:?}"
    );

    search_settings(&mut rt, "peaceful");
    assert_eq!(
        element(&rt, "settings-result-0").label.as_deref(),
        Some("Peaceful mode in Appearance")
    );
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.6);
    let row = element(&rt, "settings-row-peaceful-mode");
    assert!(
        row.rect
            .iter()
            .zip(row.visible)
            .all(|(a, b)| (*a - b).abs() < 1.0),
        "the searched row is not revealed: {row:?}"
    );
    let switch = element(&rt, "peaceful-mode-switch");
    assert!(switch.focused, "the searched control did not take focus");
    assert!(switch.visible[3] >= switch.rect[3] - 1.0);
    assert!(
        crate::live::live(&rt.state)
            .panels
            .settings_search
            .text
            .is_empty()
    );

    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.4);
    assert!(crate::live::live(&rt.state).panels.route_id().is_none());
    assert!(element(&rt, "workspace-trigger").focused);
}

#[test]
fn settings_search_arrow_keys_keep_the_highlighted_result_visible() {
    let mut rt = design_runtime("vercel-settings", (800.0, 620.0));
    search_settings(&mut rt, "appearance");
    for _ in 0..8 {
        key(&mut rt, Key::Down, Mods::default());
    }
    advance(&mut rt, 0.5);
    let result = element(&rt, "settings-result-8");
    assert!(result.item_selected);
    assert!(
        result
            .rect
            .iter()
            .zip(result.visible)
            .all(|(a, b)| (*a - b).abs() < 1.0),
        "the keyboard-highlighted result is out of view: {result:?}"
    );
}

#[test]
fn settings_search_focuses_a_group_for_a_setting_without_its_own_control() {
    let mut rt = design_runtime("vercel-settings", (800.0, 620.0));
    search_settings(&mut rt, "version");
    assert_eq!(
        element(&rt, "settings-result-0").label.as_deref(),
        Some("Version in About")
    );
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.5);
    let summary = element(&rt, "about-summary");
    assert!(summary.focused);
    assert!(summary.visible[3] >= summary.rect[3] - 1.0);
}

#[test]
fn settings_search_omits_controls_that_are_not_available_in_this_context() {
    let mut rt = design_runtime("vercel-settings", (800.0, 620.0));
    search_settings(&mut rt, "permissions");
    assert!(rt.find("settings-result-0").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("No matching settings"))
    );
}

#[test]
fn settings_search_reaches_the_active_theme_family() {
    let mut rt = design_runtime("vercel-settings", (800.0, 620.0));
    search_settings(&mut rt, "dark theme family");
    assert_eq!(
        element(&rt, "settings-result-0").label.as_deref(),
        Some("Dark theme family in Appearance")
    );
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.5);
    assert!(element(&rt, "Dark theme-trigger").focused);
}

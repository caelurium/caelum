use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{Provider, Scope};
use serde_json::json;

#[test]
fn antigravity_mode_defaults_are_scoped_and_applied_to_new_sessions() {
    let mut rt = design_runtime("antigravity-settings", (800., 620.));
    let trigger = element(&rt, "Default mode-trigger");
    assert_eq!(trigger.rect[2], 232.);
    click(&mut rt, "Default mode-trigger");
    click(&mut rt, "option2");
    let app = &mut live_mut(&mut rt.state).app;
    let mut scope = app.sessions[0].scope.clone();
    scope.provider = Provider::Antigravity;
    assert_eq!(
        app.project_options(&scope).agent.as_deref(),
        Some("accept-edits")
    );
    scope.provider = Provider::OpenCode;
    assert_eq!(app.project_options(&scope).agent.as_deref(), Some("build"));
}

#[test]
fn diagnostics_copy_only_statuses_and_clear_when_switching_providers() {
    let mut rt = design_runtime("provider-agents", (800., 620.));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    click(&mut rt, "provider-diagnose");
    click(&mut rt, "provider-copy-summary");
    assert_eq!(
        clipboard.text().unwrap().as_str(),
        "OpenCode · Local\nMachine: Ready\nCheckout: Ready\nProvider: Ready\nVersion: Ready\nAuthentication: Unsupported"
    );
    click(&mut rt, "settings-provider-codex");
    assert!(rt.find("provider-copy-summary").is_none());
    click(&mut rt, "settings-provider-opencode");
    assert!(rt.find("provider-copy-summary").is_none());
}

#[test]
fn missing_cli_supports_diagnostics_alongside_setup() {
    let mut rt = design_runtime("provider-error", (800., 620.));
    click(&mut rt, "provider-diagnose");
    assert!(rt.find("provider-copy-summary").is_some());
    assert!(rt.find("settings-provider-setup").is_some());
}

#[test]
fn missing_cli_setup_copies_the_command_and_refreshes_the_provider_in_scope() {
    use caelum_core::application::Command;
    let mut rt = design_runtime("provider-error", (800., 620.));
    let scope = live(&rt.state).app.sessions[0].scope.clone();
    assert_eq!(
        status_dot(&rt, "settings-providers"),
        Some(crate::theme::kit(true).c.danger.fg)
    );
    assert!(rt.find("settings-provider-setup").is_some());
    assert!(rt.elements().iter().any(|e| {
        e.text.as_deref() == Some("npm i -g @openai/codex && codex login") && !e.text_cut
    }));
    click(&mut rt, "settings-provider-copy");
    assert_eq!(
        element(&rt, "settings-provider-copy").label.as_deref(),
        Some("Copied")
    );
    live_mut(&mut rt.state).app.commands();
    click(&mut rt, "settings-provider-refresh");
    assert_eq!(status_dot(&rt, "settings-providers"), None);
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, c)| { matches!(c, Command::Choices(owner) if owner == &scope) })
    );
    rt.update(|s, _| {
        live_mut(s)
            .app
            .notices
            .insert(scope, "Client unavailable: sign in again".into());
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("settings-provider-setup").is_none());
    assert!(rt.elements().iter().any(
        |e| e.role == "alert" && e.text.as_deref() == Some("Client unavailable: sign in again")
    ));
}

#[test]
fn scope_changes_retarget_diagnostics_and_resets_without_switching_the_workspace() {
    for (scene, provider, location) in [
        (
            "ssh-opencode-v1",
            Provider::OpenCode,
            "Remote (SSH) · build-box · /srv/caelum",
        ),
        (
            "remote-model-draft",
            Provider::Codex,
            "Remote (VM) · dev-01 · /home/user/project",
        ),
    ] {
        let mut rt = design_runtime("", (800., 620.));
        rt.update(|s, _| crate::remote::scene(s, scene));
        advance(&mut rt, 0.2);
        choose_workspace_action(&mut rt, "Settings…");
        click(&mut rt, "settings-providers");
        let l = live(&rt.state);
        let selected = l.app.selected;
        let checkout = l.app.remote.saved.selected.clone();
        let remote = Scope {
            project: l.panels.settings_project.clone().unwrap(),
            provider,
        };
        let local = Scope {
            project: l.app.projects[0].path.clone(),
            provider: Provider::Codex,
        };
        rt.update(|s, _| {
            let app = &mut live_mut(s).app;
            app.set_focus_model(&remote, Some("remote-model".into()));
            app.set_focus_model(&local, Some("local-model".into()));
        });
        advance(&mut rt, 0.2);
        assert_eq!(status_dot(&rt, "settings-providers"), None);
        click(&mut rt, "provider-diagnose");
        assert!(rt.find("provider-diagnostics").is_some());
        click(&mut rt, "provider-scope-trigger");
        let popup = element(&rt, "provider-scope-content");
        assert_eq!(popup.visible, popup.rect);
        assert_eq!(
            element(&rt, "option0").label.as_deref(),
            Some("Local machine")
        );
        click(&mut rt, "option0");
        assert!(rt.find("provider-diagnostics").is_none());
        assert_eq!(
            live(&rt.state).panels.settings_project.as_ref(),
            Some(&local.project)
        );
        assert!(rt.find("default-provider-trigger").is_some());
        click(&mut rt, "provider-diagnose");
        assert!(rt.elements().iter().any(|e| !e.exiting
            && e.path.contains("provider-diagnostics")
            && e.text.as_ref() == Some(&local.project)));
        search_settings(&mut rt, "provider scope");
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        assert!(element(&rt, "provider-scope-trigger").focused);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(element(&rt, "option1").label.as_deref(), Some(location));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        assert!(rt.find("provider-diagnostics").is_none());
        assert!(rt.find("default-provider-trigger").is_none());
        assert_eq!(
            element(&rt, "settings-provider-location").text.as_deref(),
            Some(location)
        );
        click(&mut rt, "reset-provider-defaults");
        let l = live(&rt.state);
        assert_eq!(l.panels.settings_project.as_ref(), Some(&remote.project));
        assert_eq!(l.app.focus_model(&remote), None);
        assert_eq!(l.app.focus_model(&local), Some("local-model"));
        assert_eq!(l.app.selected, selected);
        assert_eq!(l.app.remote.saved.selected, checkout);
    }
}

#[test]
fn local_settings_load_the_saved_provider_lane_for_each_ssh_checkout() {
    use caelum_core::application::Command;
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-machines"));
    advance(&mut rt, 0.2);
    click(&mut rt, "settings-providers");
    assert_eq!(
        element(&rt, "settings-provider-location").text.as_deref(),
        Some("Local machine")
    );
    live_mut(&mut rt.state).app.commands();
    for (path, provider) in [
        ("/home/dev/webshop", Provider::OpenCode),
        ("/srv/caelum", Provider::Codex),
    ] {
        click(&mut rt, "provider-scope-trigger");
        let option = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.role == "option"
                    && e.label
                        .as_deref()
                        .is_some_and(|label| label.ends_with(path))
            })
            .unwrap();
        click(&mut rt, option.key.as_deref().unwrap());
        let l = live_mut(&mut rt.state);
        let project = l.panels.settings_project.clone().unwrap();
        assert_eq!(l.app.checkout_directory(&project), path);
        let expected = Scope { project, provider };
        assert!(l.app.commands().into_iter().any(|(_, command)| {
            matches!(command, Command::Choices(scope) if scope == expected)
        }));
    }
}

#[test]
fn provider_setup_is_reachable_before_opening_a_project() {
    let mut rt = design_runtime("home-empty", (800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.set_installed_providers(vec![Provider::Codex]);
        l.panels.settings_page = crate::settings::Page::Providers;
        crate::panels::show(s, crate::panels::Screen::Settings);
    });
    advance(&mut rt, 0.2);
    for (provider, text) in [
        ("opencode", "/connect"),
        ("antigravity", "agy not found on PATH"),
    ] {
        click(&mut rt, &format!("settings-provider-{provider}"));
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some(text))
        );
        assert!(rt.find("settings-provider-copy").is_some());
        assert!(rt.find("settings-provider-refresh").is_some());
    }
    assert_eq!(
        live(&rt.state).app.default_provider_for(None),
        Provider::Codex
    );
}

#[test]
fn background_model_picker_is_independent_of_chat_and_subagents() {
    let mut rt = design_runtime("provider-agents", (800., 620.));
    assert_eq!(
        element(&rt, "settings-provider-location").text.as_deref(),
        Some("Local machine")
    );
    let mut scope = live(&rt.state).app.sessions[0].scope.clone();
    scope.provider = Provider::OpenCode;
    let defaults = live(&rt.state).app.provider_options(&scope).cloned();
    let subagents = live(&rt.state).app.choices[&scope].subagents.clone();
    let trigger = "settings-focus-model-trigger";
    for (query, expected) in [
        ("DeepSeek", Some("deepseek/flash")),
        ("Provider titles", None),
    ] {
        click(&mut rt, trigger);
        fill(&mut rt, "model-search", query);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        let app = &live(&rt.state).app;
        assert_eq!(app.focus_model(&scope), expected);
        assert_eq!(app.provider_options(&scope), defaults.as_ref());
        assert!(element(&rt, trigger).focused);
        assert_eq!(app.choices[&scope].subagents, subagents);
    }
}

#[test]
fn provider_search_and_model_picker_keep_the_checkout_that_opened_settings() {
    let mut rt = design_runtime("", (1280., 900.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-opencode-v1"));
    advance(&mut rt, 0.2);
    let app = &live(&rt.state).app;
    let ssh = app.selected.unwrap();
    let remote = app.sessions[ssh].scope.clone();
    let mut local = app.sessions[0].scope.clone();
    local.provider = remote.provider;
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.notices.remove(&remote);
        app.choices.insert(
            remote.clone(),
            serde_json::from_value(json!({
                "models": [{"id":"deepseek/flash", "name":"DeepSeek Flash", "efforts":[]}],
                "agents": []
            }))
            .unwrap(),
        );
        app.select(0);
        // The secondary session uses OpenCode even though the saved lane is Codex.
        let id = caelum_core::remote::native::checkout_id(&remote.project).unwrap();
        app.remote
            .saved
            .ssh_providers
            .insert(id.into(), caelum_core::remote::VmProvider::Codex);
        crate::split::open_session(s, ssh, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert_eq!(crate::split::composer_target(live(&rt.state)), Some(ssh));
    click(&mut rt, "nav-settings");
    rt.set_viewport((800., 620.), 1.);
    search_settings(&mut rt, "session titles");
    let location = "Remote (SSH) · build-box · /srv/caelum";
    assert_eq!(
        element(&rt, "settings-result-0").description,
        Some(format!("Providers · {location}"))
    );
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    let heading = element(&rt, "settings-provider-location");
    assert_eq!(heading.text.as_deref(), Some(location));
    assert!(!heading.text_cut);
    click(&mut rt, "provider-scope-trigger");
    click(&mut rt, "option0");
    click(&mut rt, "provider-scope-trigger");
    click(&mut rt, "option1");
    assert_eq!(
        live(&rt.state).panels.settings_project.as_ref(),
        Some(&remote.project)
    );
    click(&mut rt, "settings-focus-model-trigger");
    assert_eq!(
        element(&rt, "model-settings-location").text.as_deref(),
        Some(location)
    );
    fill(&mut rt, "model-search", "DeepSeek");
    key(&mut rt, Key::Enter, Mods::default());
    let app = &live(&rt.state).app;
    assert_eq!(app.focus_model(&remote), Some("deepseek/flash"));
    assert_eq!(app.focus_model(&local), None);
}

#[test]
fn provider_settings_keep_main_and_subagent_choices_aligned_above_the_fold() {
    for size in [(704., 620.), (800., 620.), (1512., 982.)] {
        let mut rt = design_runtime("provider-agents", size);
        let agent = element(&rt, "Default agent-trigger").rect;
        let model = element(&rt, "settings-model-trigger").rect;
        let effort = element(&rt, "Default effort-trigger").rect;
        assert_eq!(agent[1], model[1]);
        assert_eq!(model[1], effort[1]);
        if size.0 >= 800. {
            assert_eq!(model[2], 232.);
        }
        for name in ["General", "Explore", "Orchestrator"] {
            let id = name.to_lowercase();
            let m = element(&rt, &format!("settings-subagent-{id}-trigger"));
            let e = element(&rt, &format!("settings-subagent-effort-{id}-trigger"));
            assert_eq!(m.label, Some(format!("{name} subagent model")));
            assert_eq!(e.label, Some(format!("{name} subagent effort")));
            assert_eq!(m.rect[1], e.rect[1]);
            assert_eq!(m.rect[0], model[0]);
            assert_eq!(e.rect[0], effort[0]);
            assert!(m.rect[0] + m.rect[2] <= e.rect[0]);
        }
        for control in rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.path.contains("settings-scroll"))
        {
            assert!(!control.text_cut, "{size:?}: {control:?}");
            if !control.focusable {
                continue;
            }
            assert!(
                control
                    .rect
                    .iter()
                    .zip(control.visible)
                    .all(|(a, b)| (*a - b).abs() < 1.),
                "{size:?}: {control:?}"
            );
        }
        click(&mut rt, "reset-provider-defaults");
        advance(&mut rt, 0.3);
        for control in rt
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.path.contains("settings-scroll"))
        {
            assert!(!control.text_cut, "After reset at {size:?}: {control:?}");
        }
    }
}

#[test]
fn provider_settings_subagent_pickers_return_focus_and_keep_the_row_stable() {
    let mut rt = design_runtime("provider-agents", (800., 620.));
    search_settings(&mut rt, "subagents");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, "settings-subagent-models").focused);

    let model_key = "settings-subagent-explore-trigger";
    let effort_key = "settings-subagent-effort-explore-trigger";
    let model = element(&rt, model_key).rect;
    click(&mut rt, model_key);
    let popup = element(&rt, "model-popover");
    assert!(popup.rect[1] + popup.rect[3] <= model[1]);
    assert!(element(&rt, "model-search").focused);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, model_key).focused);
    key(&mut rt, Key::Tab, Mods::default());
    assert!(element(&rt, effort_key).focused);
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    advance(&mut rt, 0.2);
    let popup = element(&rt, "settings-subagent-effort-explore-content");
    let [x, y, w, h] = element(&rt, effort_key).rect;
    let [left, top, width, height] = popup.rect;
    assert!(left < x + w && left + width > x);
    assert!(top >= y + h || top + height <= y);
    assert_eq!(popup.visible, popup.rect);
    assert!(popup.rect[0] + popup.rect[2] <= 800.);
    key(&mut rt, Key::Home, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, effort_key).focused);
    assert!(
        rt.elements()
            .iter()
            .any(|e| { e.path.contains(effort_key) && e.text.as_deref() == Some("Model default") })
    );

    click(&mut rt, model_key);
    fill(&mut rt, "model-search", "Inherit parent model");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, model_key).focused);
    assert_eq!(element(&rt, model_key).rect, model);
    assert!(rt.find(effort_key).is_none());
    assert!(
        rt.find("settings-subagent-effort-general-trigger")
            .is_some()
    );
}

#[test]
fn orchestrator_switch_keeps_keyboard_focus_and_its_place_when_toggled() {
    let mut rt = design_runtime("provider-agents", (704., 620.));
    search_settings(&mut rt, "orchestrator");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    let toggle = "settings-orchestrator-switch";
    let model = "settings-subagent-orchestrator-trigger";
    let effort = "settings-subagent-effort-orchestrator-trigger";
    let position = element(&rt, toggle).rect;
    let explore = element(&rt, "settings-subagent-explore-trigger").rect;
    assert!(element(&rt, toggle).focused);
    assert!(rt.find(effort).is_some());
    for enabled in [false, true] {
        key(&mut rt, Key::Text(" ".into()), Mods::default());
        advance(&mut rt, 0.3);
        let switch = element(&rt, toggle);
        assert!(switch.focused);
        assert_eq!(switch.rect, position);
        assert_eq!(
            element(&rt, "settings-subagent-explore-trigger").rect,
            explore
        );
        assert_eq!(rt.find(model).is_some(), enabled);
        assert!(rt.find(effort).is_none());
    }
    assert!(rt.elements().iter().any(|e| {
        e.path.contains(model) && e.text.as_deref() == Some("Inherit parent model") && !e.text_cut
    }));
}

#[test]
fn provider_settings_actions_follow_the_selected_tab_and_keep_the_new_session_default() {
    let mut rt = design_runtime("provider-agents", (800., 620.));
    click(&mut rt, "default-provider-trigger");
    click(&mut rt, "option1");
    assert!(element(&rt, "settings-provider-opencode").item_selected);
    click(&mut rt, "favorite-model");
    assert_eq!(
        element(&rt, "favorite-model").label.as_deref(),
        Some("Remove favourite")
    );
    click(&mut rt, "settings-provider-antigravity");
    assert!(rt.find("favorite-model").is_none());
    assert!(rt.find("settings-subagent-models").is_none());
    assert!(rt.elements().iter().any(|e| {
        e.role == "status" && e.label.as_deref() == Some("Antigravity: Not connected")
    }));
    click(&mut rt, "settings-provider-opencode");
    click(&mut rt, "favorite-model");
    click(&mut rt, "reset-provider-defaults");
    let app = &live(&rt.state).app;
    assert_eq!(app.preferences.default_provider, Provider::Antigravity);
    assert!(!app.preferences.providers.contains_key("opencode"));
    assert!(app.preferences.favorite_models["opencode"].is_empty());
    assert!(
        rt.find("settings-subagent-effort-general-trigger")
            .is_some()
    );
}

#[test]
fn empty_provider_settings_keep_the_global_default_editable() {
    let mut rt = design_runtime("home-empty", (800.0, 620.0));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.active_project = None;
        app.set_installed_providers(vec![Provider::Codex, Provider::OpenCode]);
        app.preferences.default_provider = Provider::Codex;
        live_mut(s).panels.settings_page = crate::settings::Page::Providers;
        crate::panels::show(s, crate::panels::Screen::Settings);
    });
    advance(&mut rt, 0.2);
    assert!(rt.elements().iter().any(|e| {
        e.text.as_deref() == Some("No project open") && !e.exiting && e.visible[3] > 0.0
    }));
    assert!(rt.find("settings-model-trigger").is_none());
    assert!(rt.find("settings-provider-refresh").is_none());
    click(&mut rt, "default-provider-trigger");
    click(&mut rt, "option1");
    assert_eq!(
        live(&rt.state).app.default_provider_for(None),
        Provider::OpenCode
    );
}

#[test]
fn refreshing_a_remote_provider_notice_uses_the_displayed_checkout() {
    let mut rt = design_runtime("patch-multi", (800.0, 620.0));
    let scope = Scope {
        project: caelum_core::remote::native::project_key("checkout-example"),
        provider: Provider::Codex,
    };
    rt.update(|s, _| {
        live_mut(s)
            .app
            .notices
            .insert(scope.clone(), "VM offline".into());
    });
    advance(&mut rt, 0.2);
    assert_eq!(
        status_dot(&rt, "nav-settings"),
        None,
        "notice for a different checkout"
    );
    rt.update(|s, _| crate::remote::scene(s, "remote-working"));
    advance(&mut rt, 0.2);
    assert_eq!(
        element(&rt, "nav-settings").help.as_deref(),
        Some("Codex unavailable · Settings → Providers")
    );
    assert_eq!(
        status_dot(&rt, "nav-settings"),
        Some(crate::theme::kit(true).c.danger.fg)
    );
    click(&mut rt, "nav-settings");
    advance(&mut rt, 0.2);
    let panels = &live(&rt.state).panels;
    assert_eq!(panels.settings_page, crate::settings::Page::Providers);
    assert_eq!(panels.settings_provider, scope.provider);
    assert_eq!(panels.settings_project.as_ref(), Some(&scope.project));
    assert!(rt.elements().iter().any(|e| {
        e.path.contains("settings-scroll") && e.text.as_deref() == Some("VM offline")
    }));
    click(&mut rt, "settings-provider-refresh");
    assert!(!live(&rt.state).app.notices.contains_key(&scope));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(status_dot(&rt, "nav-settings"), None);
}

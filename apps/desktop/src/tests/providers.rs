use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{Provider, Scope};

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
    let mut rt = design_runtime("", (800.0, 620.0));
    let scope = Scope {
        project: caelum_core::remote::native::project_key("checkout-example"),
        provider: Provider::Codex,
    };
    rt.update(|s, _| {
        crate::remote::scene(s, "remote-working");
        live_mut(s).panels.settings_page = crate::settings::Page::Providers;
        crate::panels::show(s, crate::panels::Screen::Settings);
        live_mut(s)
            .app
            .notices
            .insert(scope.clone(), "VM offline".into());
    });
    advance(&mut rt, 0.2);
    assert!(rt.elements().iter().any(|e| {
        e.path.contains("settings-scroll") && e.text.as_deref() == Some("VM offline")
    }));
    click(&mut rt, "settings-provider-refresh");
    assert!(!live(&rt.state).app.notices.contains_key(&scope));
}

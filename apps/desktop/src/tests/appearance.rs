use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{Provider, TranscriptDensity};
use serde_json::json;

fn settings_runtime() -> Runtime<Workspace> {
    design_runtime("settings", (800.0, 620.0))
}

fn entry_height(rt: &Runtime<Workspace>, key: &str) -> f32 {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
        .unwrap_or_else(|| panic!("missing {key}"))
        .rect[3]
}

fn choose_palette(rt: &mut Runtime<Workspace>, query: &str) {
    rt.update(|s, _| crate::palette::open(s));
    advance(rt, 0.2);
    fill(rt, "palette-search", query);
    key(rt, Key::Enter, Mods::default());
    advance(rt, 0.5);
}

#[test]
fn default_submit_is_monochrome_and_contrast_moves_tokens_in_both_modes() {
    let luminance = |color: rune::Color| {
        let linear = |value: f32| {
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    for dark in [false, true] {
        let default = crate::theme::appearance(dark, "caelum", "theme");
        assert_eq!(default.c.bg_icon_button_contrast, default.c.text_base);
        assert_eq!(default.c.bg_contrast, default.c.text_base);
        let foreground = luminance(default.c.submit_fg);
        let background = luminance(default.c.bg_icon_button_contrast);
        assert!(
            (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05) >= 4.5,
            "{dark}: unreadable monochrome submit"
        );
        let high = crate::theme::with_contrast(default.clone(), 1);
        let soft = crate::theme::with_contrast(default.clone(), -1);
        let separation = |kit: &rune_kit::Kit| {
            let background = luminance(kit.c.bg_base);
            let border = luminance(kit.c.border_base);
            (background - border).abs()
        };
        assert!(separation(&high) > separation(&default));
        assert!(separation(&soft) < separation(&default));
        let ratio = |foreground: f32, background: f32| {
            (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05)
        };
        let background = luminance(default.c.bg_base);
        assert!(
            ratio(luminance(high.c.text_muted), background)
                > ratio(luminance(default.c.text_muted), background)
        );
    }
    for (density, body, line) in [
        (TranscriptDensity::Compact, 13.0, 19.0),
        (TranscriptDensity::Comfortable, 14.0, 21.0),
        (TranscriptDensity::Relaxed, 15.0, 23.0),
    ] {
        let kit = crate::theme::with_density(crate::theme::kit(true), density);
        assert_eq!(kit.ty.body.size, body);
        assert_eq!(kit.ty.body.line_height, line);
        assert!(kit.ty.mono.size < kit.ty.body.size);
    }
    // Old saved preferences may hold any i8; rendering must not overflow.
    let extreme = caelum_core::application::Preferences {
        contrast: i8::MIN,
        ..Default::default()
    };
    let _ = crate::theme::active(&extreme, true);
    let loaded: caelum_core::application::Preferences =
        serde_json::from_value(json!({"contrast": -128})).unwrap();
    let _ = crate::theme::active(&loaded, false);
}

#[test]
fn density_controls_relayout_rows_and_apply_from_the_palette() {
    let mut rt = design_runtime("messages", (1280.0, 1000.0));
    let comfortable = entry_height(&rt, "live-entry-0-opencode-attachment");
    key(
        &mut rt,
        Key::Command(','),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.3);
    reveal(&mut rt, "density-compact");
    click(&mut rt, "density-compact");
    advance(&mut rt, 0.4);
    assert_eq!(
        live(&rt.state).app.preferences.density,
        TranscriptDensity::Compact
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    let compact = entry_height(&rt, "live-entry-0-opencode-attachment");
    assert!(compact < comfortable, "{compact} !< {comfortable}");

    key(
        &mut rt,
        Key::Command(','),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.3);
    reveal(&mut rt, "density-relaxed");
    click(&mut rt, "density-relaxed");
    advance(&mut rt, 0.3);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    let relaxed = entry_height(&rt, "live-entry-0-opencode-attachment");
    assert!(relaxed > comfortable, "{relaxed} !> {comfortable}");

    choose_palette(&mut rt, "Density: Compact");
    assert_eq!(
        live(&rt.state).app.preferences.density,
        TranscriptDensity::Compact
    );
    assert!(entry_height(&rt, "live-entry-0-opencode-attachment") < comfortable);
    assert!(rt.find("palette-list").is_none());

    choose_palette(&mut rt, "Density: Comfortable");
    assert_eq!(
        live(&rt.state).app.preferences.density,
        TranscriptDensity::Comfortable
    );
}

#[test]
fn density_changes_invalidate_virtual_rows_without_jumping_the_reader() {
    let mut rt = design_runtime("messages", (1280.0, 1000.0));
    rt.update(|s, _| {
        let session = &mut live_mut(s).app.sessions[0];
        session.conversation = Default::default();
        let mut messages = Vec::new();
        for index in 0..48 {
            messages.push(json!({"id":format!("user-{index}"),"type":"user","text":format!("Message {index}. Keep the reading position while the density changes.")}));
            messages.push(json!({"id":format!("answer-{index}"),"type":"assistant","content":[{"id":"text","type":"text","text":format!("Answer {index}.\n\nA second paragraph keeps the row tall enough to scroll.")}]}));
        }
        session
            .conversation
            .history(Provider::OpenCode, &messages, false);
    });
    advance(&mut rt, 0.5);
    rt.update(|_, tx| tx.scroll_to_y("live-transcript-0", 2000.0));
    advance(&mut rt, 0.4);
    let position = live(&rt.state).reading_position(0);
    let before = position.offset[1];
    assert!(before > 500.0, "{before}");
    assert!(
        before < position.max[1] - 100.0,
        "not far enough from the bottom: {before} / {}",
        position.max[1]
    );

    rt.update(|s, _| {
        live_mut(s).app.preferences.density = TranscriptDensity::Compact;
    });
    advance(&mut rt, 0.5);
    let after = live(&rt.state).reading_position(0).offset[1];
    assert!(
        (after - before).abs() < 500.0,
        "density jump: {before} -> {after}"
    );
    assert_eq!(
        live(&rt.state).app.preferences.density,
        TranscriptDensity::Compact
    );
}

#[test]
fn mode_families_and_previews_are_independent() {
    let mut rt = settings_runtime();
    reveal(&mut rt, "family-light-linear");
    click(&mut rt, "family-light-linear");
    reveal(&mut rt, "family-dark-vercel");
    click(&mut rt, "family-dark-vercel");
    advance(&mut rt, 0.3);
    let p = &live(&rt.state).app.preferences;
    assert_eq!(p.theme_family, "caelum");
    assert_eq!(p.theme_family_for(false), "linear");
    assert_eq!(p.theme_family_for(true), "vercel");
    assert_eq!(
        element(&rt, "theme-preview-system-light").fill,
        crate::theme::appearance(false, "linear", "theme").c.bg_base
    );
    assert_eq!(
        element(&rt, "theme-preview-system-dark").fill,
        crate::theme::appearance(true, "vercel", "theme").c.bg_base
    );
    let light = crate::theme::active(p, false);
    assert_eq!(
        light.c.bg_base,
        crate::theme::appearance(false, "linear", "theme").c.bg_base
    );
    let dark = crate::theme::active(p, true);
    assert_eq!(
        dark.c.bg_base,
        crate::theme::appearance(true, "vercel", "theme").c.bg_base
    );
}

#[test]
fn ui_and_code_fonts_apply_live_and_fall_back_when_missing() {
    let mut rt = settings_runtime();
    advance(&mut rt, 0.2);
    let defaults = {
        let families = rt.font_families();
        (families.0.to_owned(), families.1.to_owned())
    };
    assert!(defaults.0.contains("system-ui"));
    assert!(defaults.1.contains("ui-monospace"));

    reveal(&mut rt, "ui-font-field");
    fill(&mut rt, "ui-font-field", "Definitely Missing UI Font");
    reveal(&mut rt, "code-font-field");
    fill(&mut rt, "code-font-field", "Definitely Missing Code Font");
    reveal(&mut rt, "apply-fonts");
    click(&mut rt, "apply-fonts");
    advance(&mut rt, 0.4);
    let p = &live(&rt.state).app.preferences;
    assert_eq!(p.ui_font, "Definitely Missing UI Font");
    assert_eq!(p.code_font, "Definitely Missing Code Font");
    let applied = rt.font_families();
    assert!(applied.0.starts_with("Definitely Missing UI Font"));
    assert!(applied.0.contains("system-ui"));
    assert!(applied.1.starts_with("Definitely Missing Code Font"));
    assert!(applied.1.contains("ui-monospace"));
    assert!(element(&rt, "settings-page").visible[3] > 100.0);

    click(&mut rt, "density-compact");
    click(&mut rt, "accent-rose");
    rt.update(|s, _| {
        let p = &mut live_mut(s).app.preferences;
        p.contrast = 1;
        p.home_background = "aurora".into();
        p.peaceful_mode = true;
        p.dim_inactive_split = false;
        p.set_theme_family_for(false, "linear");
        p.set_theme_family_for(true, "vercel");
        p.providers.entry("codex".into()).or_default().model = Some("saved".into());
    });
    advance(&mut rt, 0.2);
    reveal(&mut rt, "appearance-reset");
    click(&mut rt, "appearance-reset");
    advance(&mut rt, 0.4);
    let p = &live(&rt.state).app.preferences;
    assert_eq!(p.theme, "system");
    assert_eq!(p.theme_family, "caelum");
    assert_eq!(p.accent_color, "theme");
    assert_eq!(p.density, TranscriptDensity::Comfortable);
    assert_eq!(p.contrast, 0);
    assert!(p.ui_font.is_empty());
    assert!(p.code_font.is_empty());
    assert_eq!(p.home_background, "default");
    assert!(!p.peaceful_mode);
    assert!(p.dim_inactive_split);
    assert_eq!(p.providers["codex"].model.as_deref(), Some("saved"));
    let reset = {
        let families = rt.font_families();
        (families.0.to_owned(), families.1.to_owned())
    };
    assert_eq!(reset, defaults);
    assert_eq!(element(&rt, "ui-font-field").text.as_deref(), Some(""));
}

#[test]
fn appearance_json_copies_and_imports_without_touching_other_preferences() {
    let mut rt = settings_runtime();
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    reveal(&mut rt, "accent-teal");
    click(&mut rt, "accent-teal");
    reveal(&mut rt, "density-relaxed");
    click(&mut rt, "density-relaxed");
    rt.update(|s, _| {
        let p = &mut live_mut(s).app.preferences;
        p.set_theme_family_for(false, "linear");
        p.set_theme_family_for(true, "vercel");
        p.ui_font = "Inter".into();
        p.code_font = "MonoLisa".into();
        p.providers.entry("codex".into()).or_default().model = Some("saved".into());
        p.worktree_directory = "/saved".into();
    });
    advance(&mut rt, 0.2);
    reveal(&mut rt, "appearance-copy");
    click(&mut rt, "appearance-copy");
    advance(&mut rt, 0.2);
    let json = clipboard.text().unwrap();
    assert!(json.contains("\"version\": 1"));
    assert!(json.contains("\"linear\""));
    assert!(json.contains("\"relaxed\""));
    assert!(json.contains("\"uiFont\": \"Inter\""));

    let path = std::env::temp_dir().join(format!("caelum-appearance-{}.json", std::process::id()));
    std::fs::write(&path, json).unwrap();
    rt.update(|s, _| {
        let p = &mut live_mut(s).app.preferences;
        p.accent_color = "blue".into();
        p.density = TranscriptDensity::Compact;
        p.ui_font.clear();
        p.code_font.clear();
        p.set_theme_family_for(false, "nord");
        p.set_theme_family_for(true, "nord");
        p.providers.entry("codex".into()).or_default().model = Some("keep".into());
        p.worktree_directory = "/keep".into();
    });
    advance(&mut rt, 0.2);
    reveal(&mut rt, "appearance-import");
    click(&mut rt, "appearance-import");
    rt.resolve_file_dialog(Some(path.clone())).unwrap();
    advance(&mut rt, 0.4);
    let p = &live(&rt.state).app.preferences;
    assert_eq!(p.accent_color, "teal");
    assert_eq!(p.density, TranscriptDensity::Relaxed);
    assert_eq!(p.theme_family_for(false), "linear");
    assert_eq!(p.theme_family_for(true), "vercel");
    assert_eq!(p.ui_font, "Inter");
    assert_eq!(p.code_font, "MonoLisa");
    assert_eq!(p.providers["codex"].model.as_deref(), Some("keep"));
    assert_eq!(p.worktree_directory, "/keep");
    assert!(rt.find("appearance-import-error").is_none());
    let fonts = rt.font_families();
    assert!(fonts.0.starts_with("Inter"));
    assert!(fonts.0.contains("system-ui"));
    assert!(fonts.1.starts_with("MonoLisa"));

    std::fs::write(&path, r#"{"density": "dense"}"#).unwrap();
    click(&mut rt, "appearance-import");
    rt.resolve_file_dialog(Some(path.clone())).unwrap();
    advance(&mut rt, 0.3);
    assert!(rt.find("appearance-import-error").is_some());
    assert_eq!(
        live(&rt.state).app.preferences.density,
        TranscriptDensity::Relaxed
    );
    assert_eq!(live(&rt.state).app.preferences.ui_font, "Inter");
    std::fs::remove_file(path).unwrap();
}

fn search(rt: &mut Runtime<Workspace>, query: &str) {
    key(
        rt,
        Key::Command('f'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(rt, 0.2);
    rt.paste(query);
    advance(rt, 0.2);
}

fn choose_search(rt: &mut Runtime<Workspace>, query: &str, label: &str, control_key: &str) {
    search(rt, query);
    assert_eq!(
        element(rt, "settings-result-0").label.as_deref(),
        Some(label)
    );
    key(rt, Key::Enter, Mods::default());
    advance(rt, 0.6);
    let control = element(rt, control_key);
    assert!(
        control.focused,
        "{control_key} did not take focus: {control:?}"
    );
    assert!(
        control
            .rect
            .iter()
            .zip(control.visible)
            .all(|(a, b)| (*a - b).abs() < 1.0),
        "{control_key} was not scrolled fully into view: {control:?}"
    );
}

#[test]
fn settings_search_reveals_each_density_and_the_legacy_default_term() {
    let mut rt = settings_runtime();
    for (query, label, key) in [
        (
            "compact",
            "Compact density in Appearance",
            "density-compact",
        ),
        (
            "comfortable",
            "Comfortable density in Appearance",
            "density-comfortable",
        ),
        (
            "density default",
            "Comfortable density in Appearance",
            "density-comfortable",
        ),
        (
            "relaxed",
            "Relaxed density in Appearance",
            "density-relaxed",
        ),
    ] {
        choose_search(&mut rt, query, label, key);
    }
}

#[test]
fn settings_search_reaches_fonts_theme_json_and_section_resets() {
    let mut rt = settings_runtime();
    for (query, label, key) in [
        ("ui font", "UI font in Appearance", "ui-font-field"),
        ("code font", "Code font in Appearance", "code-font-field"),
        (
            "translucent",
            "Translucent sidebar in Appearance",
            "translucent-sidebar-switch",
        ),
        (
            "import theme",
            "Import theme JSON in Appearance",
            "appearance-import",
        ),
        ("copy json", "Copy JSON in Appearance", "appearance-copy"),
        (
            "reset appearance",
            "Reset appearance in Appearance",
            "appearance-reset",
        ),
        (
            "reset worktrees",
            "Reset worktrees in Worktrees",
            "reset-worktrees",
        ),
        (
            "reset notifications",
            "Reset notifications in Notifications",
            "reset-notifications",
        ),
        (
            "restore defaults",
            "Restore settings defaults in Appearance",
            "settings-restore-defaults",
        ),
    ] {
        choose_search(&mut rt, query, label, key);
    }
}

#[test]
fn settings_search_reaches_each_modes_active_family_control() {
    let mut rt = settings_runtime();
    rt.update(|s, _| {
        let p = &mut live_mut(s).app.preferences;
        p.set_theme_family_for(false, "linear");
        p.set_theme_family_for(true, "nord");
    });
    advance(&mut rt, 0.2);
    choose_search(
        &mut rt,
        "light theme family",
        "Light theme family in Appearance",
        "family-light-linear",
    );
    choose_search(
        &mut rt,
        "dark theme family",
        "Dark theme family in Appearance",
        "family-dark-nord",
    );
}

#[test]
fn focused_settings_font_fields_allow_find_and_escape_back_to_the_workspace() {
    let mut rt = settings_runtime();
    choose_search(
        &mut rt,
        "code font",
        "Code font in Appearance",
        "code-font-field",
    );
    choose_search(&mut rt, "ui font", "UI font in Appearance", "ui-font-field");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.4);
    assert!(rt.find("settings-page").is_none());
    assert!(rt.find("live-draft-0").is_some());
}

use super::*;
use crate::application::{Provider, SessionScope};
use serde_json::json;

fn unrelated(preferences: &mut Preferences) {
    preferences
        .providers
        .entry("codex".into())
        .or_default()
        .model = Some("saved-model".into());
    preferences
        .favorite_models
        .insert("opencode".into(), vec!["fast".into()]);
    preferences.worktree_directory = "/saved/worktrees".into();
    preferences.notifications = false;
    preferences.sound_volume = 25;
    preferences
        .trusted_worktree_setup
        .insert("/project".into(), "trusted".into());
}

fn appearance(preferences: &Preferences) -> Preferences {
    let mut copy = Preferences::default();
    copy.files.clear();
    copy.theme = preferences.theme.clone();
    copy.theme_family = preferences.theme_family.clone();
    copy.mode_themes = preferences.mode_themes.clone();
    copy.accent_color = preferences.accent_color.clone();
    copy.density = preferences.density;
    copy.contrast = preferences.contrast;
    copy.translucent_sidebar = preferences.translucent_sidebar;
    copy.ui_font = preferences.ui_font.clone();
    copy.code_font = preferences.code_font.clone();
    copy.home_background = preferences.home_background.clone();
    copy.group_tool_calls = preferences.group_tool_calls;
    copy.peaceful_mode = preferences.peaceful_mode;
    copy.dim_inactive_split = preferences.dim_inactive_split;
    copy
}

#[test]
fn density_defaults_to_comfortable_and_migrates_the_legacy_name() {
    for (value, expected) in [
        (json!("compact"), TranscriptDensity::Compact),
        (json!("comfortable"), TranscriptDensity::Comfortable),
        (json!("default"), TranscriptDensity::Comfortable),
        (json!("relaxed"), TranscriptDensity::Relaxed),
        (json!("future-density"), TranscriptDensity::Comfortable),
    ] {
        let preferences: Preferences = serde_json::from_value(json!({"density": value})).unwrap();
        assert_eq!(preferences.density, expected);
    }
    let missing: Preferences = serde_json::from_value(json!({})).unwrap();
    assert_eq!(missing.density, TranscriptDensity::Comfortable);
    assert_eq!(
        serde_json::to_value(TranscriptDensity::Comfortable).unwrap(),
        json!("comfortable")
    );
    assert_eq!(
        serde_json::from_value::<Preferences>(json!({"density": "default"}))
            .unwrap()
            .export_appearance_json(),
        Preferences::default().export_appearance_json()
    );
}

#[test]
fn independent_mode_families_do_not_rewrite_the_other_mode_or_legacy_family() {
    assert_eq!(Preferences::default().theme_family, "caelum");
    let mut preferences: Preferences =
        serde_json::from_value(json!({"themeFamily": "vercel"})).unwrap();
    assert_eq!(preferences.theme_family_for(true), "vercel");
    assert_eq!(preferences.theme_family_for(false), "vercel");

    preferences.set_theme_family_for(false, "linear");
    assert_eq!(preferences.theme_family, "vercel");
    assert_eq!(preferences.theme_family_for(false), "linear");
    assert_eq!(preferences.theme_family_for(true), "vercel");

    preferences.set_theme_family_for(true, "caelum");
    assert_eq!(preferences.theme_family, "vercel");
    assert_eq!(preferences.theme_family_for(false), "linear");
    assert_eq!(preferences.theme_family_for(true), "caelum");
}

#[test]
fn appearance_json_round_trips_and_preserves_unrelated_preferences() {
    let mut source = Preferences {
        theme: "dark".into(),
        theme_family: "nord".into(),
        accent_color: "teal".into(),
        density: TranscriptDensity::Compact,
        contrast: 1,
        translucent_sidebar: true,
        ui_font: "Inter".into(),
        code_font: "IBM Plex Mono".into(),
        ..Default::default()
    };
    source.set_theme_family_for(false, "linear");
    source.set_theme_family_for(true, "vercel");
    unrelated(&mut source);

    let json = source.export_appearance_json();
    let mut target = Preferences::default();
    target.providers.entry("opencode".into()).or_default().model = Some("keep-me".into());
    target.favorite_models.clear();
    target.worktree_directory = "/elsewhere".into();
    target.notifications = true;
    target.sound_volume = 80;
    target
        .trusted_worktree_setup
        .insert("/elsewhere".into(), "other".into());
    target.apply_appearance_json(&json).unwrap();

    assert_eq!(appearance(&target), appearance(&source));
    assert_eq!(
        target.providers["opencode"].model.as_deref(),
        Some("keep-me")
    );
    assert!(target.favorite_models.is_empty());
    assert_eq!(target.worktree_directory, "/elsewhere");
    assert!(target.notifications);
    assert_eq!(target.sound_volume, 80);
    assert_eq!(
        target.trusted_worktree_setup["/elsewhere"].as_str(),
        "other"
    );
    assert_eq!(target.export_appearance_json(), json);
}

#[test]
fn appearance_import_accepts_flat_legacy_json_and_clears_explicit_nulls() {
    let mut preferences = Preferences::default();
    preferences.set_theme_family_for(false, "catppuccin");
    preferences.set_theme_family_for(true, "nord");
    preferences
        .apply_appearance_json(
            &json!({
                "theme": "light",
                "themeFamily": "linear",
                "lightThemeFamily": null,
                "darkThemeFamily": "tokyo-night",
                "accentColor": "rose",
                "density": "default",
                "contrast": -1,
                        "uiFont": "  Galileo  ",
                "codeFont": "MonoLisa"
            })
            .to_string(),
        )
        .unwrap();
    assert_eq!(preferences.theme, "light");
    assert_eq!(preferences.theme_family, "linear");
    assert_eq!(preferences.mode_themes.light_theme_family, None);
    assert_eq!(
        preferences.mode_themes.dark_theme_family.as_deref(),
        Some("tokyo-night")
    );
    assert_eq!(preferences.accent_color, "rose");
    assert_eq!(preferences.density, TranscriptDensity::Comfortable);
    assert_eq!(preferences.contrast, -1);
    assert_eq!(preferences.ui_font, "Galileo");
    assert_eq!(preferences.code_font, "MonoLisa");
}

#[test]
fn invalid_appearance_json_leaves_every_preference_untouched() {
    let mut preferences = Preferences {
        theme_family: "nord".into(),
        accent_color: "blue".into(),
        density: TranscriptDensity::Relaxed,
        ..Default::default()
    };
    unrelated(&mut preferences);
    let original = preferences.clone();
    for text in [
        "{}",
        "[]",
        &json!({"version": 2, "appearance": {}}).to_string(),
        &json!({"theme": "sepia"}).to_string(),
        &json!({"themeFamily": "unknown"}).to_string(),
        &json!({"accentColor": "pink"}).to_string(),
        &json!({"density": "dense"}).to_string(),
        &json!({"contrast": 3}).to_string(),
        &json!({"translucentSidebar": "yes"}).to_string(),
        &json!({"uiFont": "Bad\nFont"}).to_string(),
        &json!({"codeFont": 13}).to_string(),
        "not json",
    ] {
        assert!(
            preferences.apply_appearance_json(text).is_err(),
            "{text} should be rejected"
        );
        assert_eq!(preferences, original, "{text} mutated preferences");
    }
}

#[test]
fn appearance_reset_restores_every_appearance_value_and_keeps_unrelated_preferences() {
    let mut preferences = Preferences {
        theme: "dark".into(),
        theme_family: "vercel".into(),
        accent_color: "amber".into(),
        density: TranscriptDensity::Relaxed,
        contrast: 2,
        translucent_sidebar: true,
        ui_font: "Inter".into(),
        code_font: "MonoLisa".into(),
        home_background: "aurora".into(),
        group_tool_calls: false,
        peaceful_mode: true,
        dim_inactive_split: false,
        session_scope: SessionScope::CurrentProject,
        ..Default::default()
    };
    preferences.set_theme_family_for(false, "linear");
    preferences.set_theme_family_for(true, "nord");
    unrelated(&mut preferences);

    preferences.reset_appearance();

    let default = Preferences::default();
    assert_eq!(preferences.theme, default.theme);
    assert_eq!(preferences.theme_family, default.theme_family);
    assert_eq!(preferences.mode_themes, default.mode_themes);
    assert_eq!(preferences.accent_color, default.accent_color);
    assert_eq!(preferences.density, default.density);
    assert_eq!(preferences.contrast, default.contrast);
    assert!(!preferences.translucent_sidebar);
    assert_eq!(preferences.ui_font, default.ui_font);
    assert_eq!(preferences.code_font, default.code_font);
    assert_eq!(preferences.home_background, default.home_background);
    assert_eq!(preferences.group_tool_calls, default.group_tool_calls);
    assert_eq!(preferences.peaceful_mode, default.peaceful_mode);
    assert_eq!(preferences.dim_inactive_split, default.dim_inactive_split);
    assert_eq!(preferences.session_scope, SessionScope::CurrentProject);
    assert_eq!(
        preferences.providers["codex"].model.as_deref(),
        Some("saved-model")
    );
    assert_eq!(preferences.worktree_directory, "/saved/worktrees");
    assert!(!preferences.notifications);
    assert_eq!(preferences.sound_volume, 25);
    assert_eq!(preferences.trusted_worktree_setup["/project"], "trusted");
}

#[test]
fn legacy_saved_preferences_without_new_fields_load_with_defaults() {
    let preferences: Preferences = serde_json::from_value(json!({
        "theme": "light",
        "themeFamily": "vercel",
        "accentColor": "theme",
        "density": "default",
        "notifications": false
    }))
    .unwrap();
    assert_eq!(preferences.density, TranscriptDensity::Comfortable);
    assert!(preferences.group_tool_calls);
    assert_eq!(preferences.ui_font, "");
    assert_eq!(preferences.code_font, "");
    assert_eq!(preferences.contrast, 0);
    assert_eq!(preferences.theme_family_for(false), "vercel");
    assert_eq!(preferences.theme_family_for(true), "vercel");
    assert_eq!(Provider::Codex, Preferences::default().default_provider);
}

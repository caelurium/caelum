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
fn monitor_shortcuts_and_menu_share_one_dock_and_restore_section_choices() {
    use caelum_core::application::MonitorKind;
    let mut rt = design_runtime("messages", (800., 620.));
    let mods = Mods {
        cmd: true,
        shift: true,
        ..Default::default()
    };
    fill(&mut rt, "live-draft-0", "keep this draft");
    key(&mut rt, Key::Command('m'), mods);
    advance(&mut rt, 0.3);
    assert!(rt.find("monitor-dock").is_some());
    click(&mut rt, "monitor-trigger");
    click(&mut rt, "monitor-Tokens");
    assert!(
        live(&rt.state)
            .app
            .preferences
            .monitor
            .hidden_sections
            .contains("Tokens")
    );
    click(&mut rt, "monitor-trigger");
    click(&mut rt, "monitor-Performance");
    assert!(rt.state.performance.active());
    assert!(rt.find("monitor-dock").is_none());
    key(&mut rt, Key::Command(']'), mods);
    advance(&mut rt, 0.3);
    assert!(!rt.state.performance.active());
    assert_eq!(
        live(&rt.state).app.preferences.monitor.selected,
        MonitorKind::Session
    );
    key(&mut rt, Key::Command('['), mods);
    advance(&mut rt, 0.3);
    assert!(rt.state.performance.active());
    choose_palette(&mut rt, "Toggle workspace monitor");
    assert!(rt.find("monitor-overview").is_some());
    assert!(!rt.state.performance.active());
    click(&mut rt, "monitor-close");
    choose_palette(&mut rt, "Toggle monitor");
    assert!(rt.find("monitor-overview").is_some());
    choose_palette(&mut rt, "Toggle delivery monitor");
    assert!(rt.find("monitor-changes").is_some());
    choose_palette(&mut rt, "Toggle delivery monitor");
    assert!(rt.find("monitor-dock").is_none());
    assert_eq!(live(&rt.state).drafts[0].text, "keep this draft");
}

#[test]
fn workspace_monitor_only_opens_sessions_from_the_title() {
    for size in [(800., 620.), (1280., 900.)] {
        let mut rt = design_runtime("conversation-overview", size);
        choose_palette(&mut rt, "Toggle workspace monitor");
        let [left, _, width, _] = element(&rt, "monitor-session-0").rect;
        let [activity, _, _, _] = element(&rt, "monitor-activity-0").rect;
        assert!(left + width <= activity);
        let (x, y) = rt.find("monitor-activity-0").unwrap();
        for x in [left + width + 3., x] {
            rt.pointer_move(x, y);
            advance(&mut rt, 1.);
            assert!(rt.help_tooltip().is_none());
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            advance(&mut rt, 0.2);
            assert_eq!(
                live(&rt.state).panels.screen,
                crate::panels::Screen::Overview
            );
        }
        click(&mut rt, "monitor-session-0");
        assert_eq!(
            live(&rt.state).panels.screen,
            crate::panels::Screen::Conversation
        );
    }
}

#[test]
fn wide_delivery_keeps_a_clean_branch_close_to_the_pull_request() {
    let mut rt = design_runtime("session-review-feedback", (1512., 950.));
    choose_palette(&mut rt, "Toggle delivery monitor");
    rt.update(|s, _| {
        let checkout = live_mut(s)
            .app
            .services
            .checkouts
            .get_mut("/projects/caelum")
            .unwrap();
        let git = checkout.git.as_mut().unwrap();
        git.branch = Some("feat/session-navigation".into());
        git.changes.clear();
    });
    advance(&mut rt, 0.3);
    let [branch, _, width, _] = element(&rt, "monitor-changes").rect;
    let [pr, _, _, _] = element(&rt, "monitor-pr").rect;
    assert!(width > 100. && pr >= branch + width && pr - branch < 220.);
}

#[test]
fn restored_monitor_uses_current_checkout_and_releases_performance_sampling() {
    use caelum_core::application::{MonitorKind, Preferences};
    let mut rt = design_runtime("session-review-feedback", (1280., 900.));
    let mut prefs = Preferences::default();
    prefs.monitor.selected = MonitorKind::Performance;
    prefs.monitor.visible = true;
    prefs.monitor.hidden_sections.insert("Stages".into());
    let saved = serde_json::to_value(&prefs).unwrap();
    rt.update(|s, _| live_mut(s).app.preferences = serde_json::from_value(saved).unwrap());
    advance(&mut rt, 0.3);
    assert!(rt.state.performance.active());
    assert!(
        live(&rt.state)
            .app
            .preferences
            .monitor
            .hidden_sections
            .contains("Stages")
    );
    choose_palette(&mut rt, "Toggle delivery monitor");
    assert!(!rt.state.performance.active());
    assert!(rt.find("monitor-pr").is_none());
    rt.update(|s, _| {
        let l = live_mut(s);
        let checkout = l
            .app
            .services
            .checkouts
            .get_mut("/projects/caelum")
            .unwrap();
        checkout.git.as_mut().unwrap().branch = Some("feat/session-navigation".into());
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("monitor-pr").is_some());
    click(&mut rt, "monitor-pr");
    assert!(
        live(&rt.state)
            .panels
            .review
            .as_ref()
            .unwrap()
            .1
            .ends_with("/95")
    );
}

#[test]
fn performance_monitor_docks_below_the_draft_and_copies_only_metrics() {
    for size in [(800., 620.), (1280., 1000.)] {
        let mut rt = design_runtime("messages", size);
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        assert!(rt.find("performance-monitor").is_none());
        choose_palette(&mut rt, "Toggle performance monitor");
        let dock = element(&rt, "performance-monitor").rect;
        let draft = element(&rt, "live-draft-0").rect;
        assert!(draft[1] + draft[3] <= dock[1]);
        assert!((dock[1] + dock[3] - size.1).abs() < 1.);
        fill(&mut rt, "live-draft-0", "private draft");
        click(&mut rt, "perf-pause");
        click(&mut rt, "perf-copy");
        let snapshot = clipboard.text().unwrap();
        assert!(snapshot.contains("RSS") && snapshot.contains("p99"));
        assert!(!snapshot.contains("private draft"));
        #[cfg(target_os = "macos")]
        {
            assert!(snapshot.contains("GPU and pacing events: off"));
            assert!(!snapshot.contains("drain 0"));
            click(&mut rt, "perf-pause");
            click(&mut rt, "perf-gpu");
            click(&mut rt, "perf-pause");
            click(&mut rt, "perf-copy");
            assert!(clipboard.text().unwrap().contains("GPU work p95"));
        }
        click(&mut rt, "perf-reset");
        click(&mut rt, "perf-pause");
        click(&mut rt, "perf-close");
        assert!(rt.find("performance-monitor").is_none());
    }
}

fn contrast(fg: rune::Color, bg: rune::Color) -> f32 {
    let foreground = rune_kit::over(fg, bg).luminance();
    let background = bg.luminance();
    (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05)
}

#[test]
fn vercel_keeps_neutral_layers_and_a_true_black_dark_canvas() {
    let dark = crate::theme::appearance(true, "vercel", "theme").c;
    let light = crate::theme::appearance(false, "vercel", "theme").c;
    assert_eq!(dark.surface_base, rune::Color::BLACK);
    assert_eq!(light.surface_base, rune::Color::WHITE);
    for family in ["caelum", "translucent"] {
        let lifted = crate::theme::appearance(true, family, "theme").c;
        assert_ne!(dark.surface_base, lifted.surface_base, "{family}");
    }
    for c in [dark, light] {
        for color in [c.bg_deep, c.layer_01, c.layer_02, c.layer_03] {
            assert!(color.r == color.g && color.g == color.b, "{}", color.hex());
        }
        for ink in [c.success.fg, c.danger.fg, c.warning.fg] {
            assert!(contrast(ink, c.layer_01) >= 4.5, "{}", ink.hex());
        }
    }
}

#[test]
fn switching_to_vercel_separates_the_composer_from_user_bubbles() {
    let mut rt = design_runtime("patch-multi", (800., 620.));
    let caelum = crate::theme::kit(true).c;
    assert_eq!(
        element(&rt, "workspace-canvas").fill,
        rune::color::hex("#0a0a0b").unwrap()
    );
    assert_eq!(element(&rt, "message-composer").fill, caelum.layer_02);

    let mut switch = |family: &str| {
        rt.update(|s, _| {
            live_mut(s)
                .app
                .preferences
                .set_theme_family_for(true, family);
        });
        advance(&mut rt, 0.4);
        element(&rt, "message-composer")
    };
    let glass = crate::theme::appearance(true, "translucent", "theme").c;
    let composer = switch("translucent");
    assert_eq!(composer.fill, glass.layer_02);
    assert_eq!(composer.border_color, Some(glass.border_base));

    let vercel = crate::theme::appearance(true, "vercel", "theme").c;
    let composer = switch("vercel");
    assert_eq!(composer.fill, vercel.layer_01);
    assert_eq!(composer.border_color, Some(vercel.border_weak));
    let bubble = element(&rt, "user-bubble-0-opencode-prompt");
    assert_eq!(bubble.fill, vercel.layer_02);
}

#[test]
fn syntax_stays_legible_on_code_blocks_and_the_canvas() {
    use rune_kit::syntax::Syntax;
    for dark in [false, true] {
        for (family, _) in crate::theme::FAMILIES {
            let k = crate::theme::appearance(dark, family, "theme");
            let theme = crate::theme::syntax(&k);
            for token in [
                Syntax::Keyword,
                Syntax::Type,
                Syntax::Function,
                Syntax::String,
                Syntax::Number,
                Syntax::Property,
                Syntax::Attribute,
                Syntax::Comment,
            ] {
                for bg in [k.c.layer_01, k.c.surface_base] {
                    assert!(
                        contrast(theme.color(token), bg) >= 4.5,
                        "{family} {token:?} on {}",
                        bg.hex()
                    );
                }
            }
        }
    }
}

#[test]
fn focus_stands_out_from_hover_on_light_and_dark_surfaces() {
    for dark in [false, true] {
        for (family, _) in crate::theme::FAMILIES {
            for accent in crate::theme::ACCENTS {
                let k = crate::theme::appearance(dark, family, accent);
                let high = crate::theme::with_contrast(k.clone(), 1);
                let c = &k.c;
                assert!(c.border_focus.a < 1.0);
                for bg in [c.bg_base, c.bg_deep, c.layer_01, c.layer_02, c.layer_03] {
                    let focus = contrast(c.border_focus, bg);
                    assert!(
                        focus >= 3.0 && focus > contrast(c.border_hover, bg),
                        "{family} {accent} on {}: focus contrast {focus}",
                        bg.hex()
                    );
                    assert!(contrast(high.c.border_focus, bg) > focus);
                }
            }
        }
    }
}

#[test]
fn default_submit_is_monochrome_and_contrast_moves_tokens_in_both_modes() {
    for dark in [false, true] {
        for family in ["vercel", "caelum", "translucent"] {
            let c = crate::theme::appearance(dark, family, "theme").c;
            assert_eq!(c.bg_icon_button_contrast, c.bg_accent);
            assert_eq!(c.bg_contrast, c.bg_accent);
            if dark {
                assert!(c.bg_accent.luminance() < c.text_base.luminance());
            } else {
                assert_eq!(c.bg_accent, c.text_base);
            }
            assert!(contrast(c.submit_fg, c.bg_accent) >= 4.5);
        }
        let default = crate::theme::kit(dark);
        let high = crate::theme::with_contrast(default.clone(), 1);
        let soft = crate::theme::with_contrast(default.clone(), -1);
        let bg = default.c.bg_base;
        for kit in [&soft, &default, &high] {
            assert_eq!(kit.c.border_hover, kit.c.border_strong);
            assert_eq!(kit.c.border_active, kit.c.border_focus);
        }
        assert!(contrast(high.c.border_base, bg) > contrast(default.c.border_base, bg));
        assert!(contrast(soft.c.border_base, bg) < contrast(default.c.border_base, bg));
        assert!(contrast(high.c.text_muted, bg) > contrast(default.c.text_muted, bg));
    }
    for (density, body, line) in [
        (TranscriptDensity::Compact, 13.0, 19.0),
        (TranscriptDensity::Comfortable, 14.0, 22.0),
        (TranscriptDensity::Relaxed, 16.0, 25.0),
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

fn long_density_conversation(index: usize) -> Vec<serde_json::Value> {
    let mut messages = Vec::new();
    for turn in 0..52 {
        messages.push(json!({
            "id": format!("density-user-{index}-{turn}"),
            "type": "user",
            "text": format!("Turn {turn} in session {index}. Read this while the transcript density changes."),
        }));
        messages.push(json!({
            "id": format!("density-answer-{index}-{turn}"),
            "type": "assistant",
            "content": [{"id": "text", "type": "text", "text": format!(
                "Answer {turn}.\n\nA second paragraph makes this row tall enough to preserve a visible reading anchor."
            )}],
        }));
    }
    messages
}

/// Mirrors `reading_bookmark_for`: the visible entry nearest the top is the row the density
/// re-anchor captures, not any arbitrary visible probe.
fn nearest_reading_entry(rt: &Runtime<Workspace>, prefix: &str, index: usize) -> (String, f32) {
    let viewport = element(rt, &format!("{prefix}-transcript-{index}")).rect;
    rt.elements()
        .into_iter()
        .filter(|element| !element.exiting)
        .filter(|element| {
            element.key.as_deref().is_some_and(|key| {
                key.starts_with(&format!("{prefix}-entry-{index}-"))
                    && element.rect[3] > 0.0
                    && element.rect[1] < viewport[1] + viewport[3]
                    && element.rect[1] + element.rect[3] > viewport[1]
            })
        })
        .min_by(|a, b| {
            (a.rect[1] - viewport[1])
                .abs()
                .total_cmp(&(b.rect[1] - viewport[1]).abs())
        })
        .map(|element| (element.key.unwrap(), element.rect[1] - viewport[1]))
        .unwrap_or_else(|| panic!("no visible {prefix} entry"))
}

fn reading_entry_inset(rt: &Runtime<Workspace>, prefix: &str, index: usize, key: &str) -> f32 {
    let viewport = element(rt, &format!("{prefix}-transcript-{index}")).rect;
    element(rt, key).rect[1] - viewport[1]
}

fn density_from_palette(rt: &mut Runtime<Workspace>, density: &str) {
    key(
        rt,
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(rt, 0.2);
    fill(rt, "palette-search", &format!("Density: {density}"));
    key(rt, Key::Enter, Mods::default());
    advance(rt, 0.4);
}

#[test]
fn swapping_rotating_and_hiding_the_split_preserve_the_visible_message() {
    use crate::split::{self, SplitOrientation::Vertical};
    let mut rt = design_runtime("messages", (1280., 1000.));
    rt.update(|s, _| {
        live_mut(s).app.sessions[1].conversation.history(
            Provider::OpenCode,
            &long_density_conversation(1),
            false,
        );
        split::open_session(s, 1, Vertical);
        live_mut(s).split.ratio = 0.65;
    });
    advance(&mut rt, 0.4);
    rt.update(|_, tx| tx.scroll_to_y("split-transcript-1", 7600.));
    advance(&mut rt, 0.5);
    let (key, inset) = nearest_reading_entry(&rt, "split", 1);
    let check = |rt: &Runtime<Workspace>, prefix: &str, stage: &str| {
        let row = key.replacen("split-", &format!("{prefix}-"), 1);
        let current = nearest_reading_entry(rt, prefix, 1);
        assert_eq!(
            current.0, row,
            "{stage}: nearest message is {current:?}, expected {row} at {inset}"
        );
        let after = reading_entry_inset(rt, prefix, 1, &row);
        assert!(
            (after - inset).abs() < 24.,
            "{row} moved {inset} -> {after}"
        );
    };
    click(&mut rt, "split-swap");
    advance(&mut rt, 0.4);
    check(&rt, "live", "swap");
    rt.update(|s, _| split::open_session(s, 2, Vertical));
    advance(&mut rt, 0.4);
    assert!(rt.find("live-transcript-1").is_none());
    rt.update(|s, _| split::rotate_forward(s));
    advance(&mut rt, 0.4);
    check(&rt, "split", "rotate");
    rt.set_viewport((800., 620.), 1.);
    advance(&mut rt, 0.4);
    assert!(rt.find("split-transcript-1").is_none());
    rt.set_viewport((1280., 1000.), 1.);
    advance(&mut rt, 0.4);
    check(&rt, "split", "resize");
}

#[test]
fn density_settings_and_palette_keep_primary_and_split_reading_anchors() {
    // One compact line of tolerance absorbs measured line-height rounding.
    const LINE: f32 = 24.0;
    let mut rt = design_runtime("messages", (1280.0, 1000.0));
    rt.update(|s, _| {
        let l = live_mut(s);
        for index in [0, 1] {
            l.app.sessions[index].conversation.history(
                Provider::OpenCode,
                &long_density_conversation(index),
                false,
            );
        }
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.6);
    click(&mut rt, "live-draft-1");
    rt.paste("Keep this split draft");
    rt.update(|s, _| live_mut(s).drafts[1].set_selection(5, 10));
    advance(&mut rt, 0.2);
    let draft = live(&rt.state).drafts[1].text.clone();
    let selection = live(&rt.state).drafts[1].selected().to_owned();

    rt.update(|_, tx| {
        tx.scroll_to_y("live-transcript-0", 6000.0);
        tx.scroll_to_y("split-transcript-1", 8000.0);
    });
    advance(&mut rt, 0.5);
    let (primary_key, primary_before) = nearest_reading_entry(&rt, "live", 0);
    let (split_key, split_before) = nearest_reading_entry(&rt, "split", 1);
    let primary_rows = |rt: &Runtime<Workspace>| {
        let l = live(&rt.state);
        l.caches
            .rows
            .borrow_mut()
            .get_or_build(0, &l.app.sessions[0], l.app.preferences.peaceful_mode)
            .0
    };
    let original_rows = primary_rows(&rt);
    assert!(live(&rt.state).reading_position(0).max[1] > 7000.0);
    assert!(live(&rt.state).reading_position(1).max[1] > 9000.0);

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
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.6);

    assert_eq!(
        live(&rt.state).app.preferences.density,
        TranscriptDensity::Compact
    );
    assert!(std::rc::Rc::ptr_eq(&original_rows, &primary_rows(&rt)));
    let primary_after = reading_entry_inset(&rt, "live", 0, &primary_key);
    let split_after = reading_entry_inset(&rt, "split", 1, &split_key);
    assert!(
        (primary_after - primary_before).abs() < LINE,
        "Settings primary row moved {primary_before} -> {primary_after}"
    );
    assert!(
        (split_after - split_before).abs() < LINE,
        "Settings split row moved {split_before} -> {split_after}"
    );
    assert_eq!(live(&rt.state).drafts[1].text, draft);
    assert_eq!(live(&rt.state).drafts[1].selected(), selection);
    assert_eq!(
        live(&rt.state).split.active,
        crate::split::ActivePane::Secondary
    );
    assert!(live(&rt.state).drafts[1].focused);

    rt.update(|_, tx| {
        tx.scroll_to_y("live-transcript-0", 7000.0);
        tx.scroll_to_bottom_instant("split-transcript-1");
    });
    advance(&mut rt, 0.5);
    let (primary_key, primary_before) = nearest_reading_entry(&rt, "live", 0);
    density_from_palette(&mut rt, "Relaxed");
    let primary_after = reading_entry_inset(&rt, "live", 0, &primary_key);
    assert_eq!(
        live(&rt.state).app.preferences.density,
        TranscriptDensity::Relaxed
    );
    assert!(
        (primary_after - primary_before).abs() < LINE,
        "palette primary row moved {primary_before} -> {primary_after}"
    );
    assert!(
        live(&rt.state).reading_position(1).offset[1]
            >= live(&rt.state).reading_position(1).max[1] - 1.0,
        "the split transcript follows the bottom"
    );
    assert_eq!(live(&rt.state).drafts[1].text, draft);
    assert_eq!(live(&rt.state).drafts[1].selected(), selection);
    assert_eq!(
        live(&rt.state).split.active,
        crate::split::ActivePane::Secondary
    );
    assert!(live(&rt.state).drafts[1].focused);
}

#[test]
fn mode_families_and_previews_are_independent() {
    let mut rt = settings_runtime();
    for key in ["Light theme-trigger", "Dark theme-trigger"] {
        let field = element(&rt, key);
        assert_eq!(field.rect[2], 232.);
        assert_eq!(field.rect, field.visible);
    }
    let density = element(&rt, "density-comfortable");
    assert_eq!(density.rect, density.visible);
    let field = element(&rt, "code-font-field").rect;
    let apply = element(&rt, "apply-fonts").rect;
    assert!((field[1] + field[3] - apply[1] - apply[3]).abs() < 1.);
    click(&mut rt, "Light theme-trigger");
    click(&mut rt, "option2");
    click(&mut rt, "Dark theme-trigger");
    click(&mut rt, "option1");
    advance(&mut rt, 0.3);
    let p = &live(&rt.state).app.preferences;
    assert_eq!(p.theme_family, "caelum");
    assert_eq!(p.theme_family_for(false), "linear");
    assert_eq!(p.theme_family_for(true), "vercel");
    assert_eq!(
        element(&rt, "theme-preview-light").fill,
        crate::theme::appearance(false, "linear", "theme").c.bg_base
    );
    assert_eq!(
        element(&rt, "theme-preview-dark").fill,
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
    assert_eq!(defaults.1, "ui-monospace, 'OpenMono Nerd'");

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
    assert_eq!(
        applied.1,
        format!("Definitely Missing Code Font, {}", defaults.1)
    );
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
    reveal(&mut rt, "appearance-actions-trigger");
    click(&mut rt, "appearance-actions-trigger");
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
fn inline_patch_code_uses_the_code_font_at_every_density() {
    use rune::text::{TextLayout, TextSystem, resolved_family_of};

    let mut rt = design_runtime("patch-multi", (800.0, 620.0));
    let code = "restore_owned_draft();";
    let mut fonts = TextSystem::new(spec().fonts, rt.font_families());
    let mono = rune::TextStyle::new(13.0, 400.0).mono().lh(20.0);
    let layout = fonts.layout_rich(code, &[], mono, 1.0, None);
    let expected = resolved_family_of(&TextLayout::Single(layout)).unwrap();

    for density in [
        TranscriptDensity::Comfortable,
        TranscriptDensity::Compact,
        TranscriptDensity::Relaxed,
    ] {
        rt.update(|s, _| live_mut(s).app.preferences.density = density);
        advance(&mut rt, 0.4);
        let style = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.text.as_deref() == Some(code))
            .unwrap()
            .text_style
            .unwrap();
        assert_eq!(style.family.as_ref(), Some(&expected), "{density:?}");
        assert_eq!(
            (style.size, style.line_height),
            (mono.size, mono.line_height)
        );
    }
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
    click(&mut rt, "appearance-actions-trigger");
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
    click(&mut rt, "appearance-actions-trigger");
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
    click(&mut rt, "appearance-actions-trigger");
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

fn choose_search(rt: &mut Runtime<Workspace>, query: &str, label: &str, control_key: &str) {
    search_settings(rt, query);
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
        if key.starts_with("appearance-") {
            super::key(&mut rt, Key::Escape, Mods::default());
            advance(&mut rt, 0.2);
            assert!(element(&rt, "appearance-actions-trigger").focused);
        }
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
        "Light theme-trigger",
    );
    choose_search(
        &mut rt,
        "dark theme family",
        "Dark theme family in Appearance",
        "Dark theme-trigger",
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

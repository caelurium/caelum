use rune::{El, col, row};
use rune_kit::{ButtonVariant, Kit, Switch};

use crate::live::{live, live_mut};
use crate::{Workspace, theme, ui};

fn mode_preview(mode: &str, family: &str) -> El {
    let mini_pane = |dark: bool, grow: bool| {
        let p = theme::appearance(dark, family, "theme");
        let mut pane = row()
            .h_full()
            .fill(p.c.bg_base)
            .child(rune::el().w(18.0).h_full().fill(p.c.bg_deep))
            .child(
                col()
                    .grow(1.0)
                    .padding(6.0)
                    .gap(4.0)
                    .child(rune::el().w(28.0).h(4.0).radius(2.0).fill(p.c.text_base))
                    .child(
                        rune::el()
                            .w(42.0)
                            .h(3.0)
                            .radius(1.5)
                            .fill(p.c.border_strong),
                    )
                    .child(rune::el().w(34.0).h(3.0).radius(1.5).fill(p.c.border_base)),
            );
        if grow {
            pane = pane.grow(1.0).min_w(0.0);
        }
        pane
    };
    let frame = row().w_full().h(52.0).radius(6.0);
    match mode {
        "system" => frame
            .child(mini_pane(false, true))
            .child(mini_pane(true, true)),
        "light" => frame.child(mini_pane(false, true)),
        _ => frame.child(mini_pane(true, true)),
    }
}

fn swatch_card(name: &str, min_width: f32, preview: El, selected: bool, k: &Kit) -> El {
    let mut card = ui::card(k)
        .w(min_width)
        .min_w(min_width)
        .grow(1.0)
        .gap(6.0)
        .padding(8.0);
    if selected {
        card = card
            .fill(k.alpha(k.c.text_accent, 0.10))
            .border(1.0, k.alpha(k.c.text_accent, 0.45));
    }
    let label = if selected {
        ui::caption(name, k)
            .font(k.ty.small_medium)
            .color(k.c.text_base)
    } else {
        ui::caption(name, k)
    };
    k.interactive(card.child(preview).child(label))
        .role("button")
        .label(name)
        .focusable(true)
        .focus_ring(1.5, 2.0, k.c.border_focus)
}

pub(crate) fn appearance_settings(s: &Workspace, k: &Kit) -> El {
    let preferences = &live(s).app.preferences;
    let active_family = preferences.theme_family_for(k.dark);
    let header = row()
        .w_full()
        .flex_wrap()
        .center_y()
        .justify_between()
        .gap(8.0)
        .pb(4.0)
        .child(
            rune::text("Appearance")
                .font(rune::TextStyle::new(17.0, 600.0).lh(22.0))
                .color(k.c.text_base),
        )
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(
                    ui::Button::new("Copy JSON")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press_tx(|s, tx| {
                            let json = live(s).app.preferences.export_appearance_json();
                            crate::copy_feedback::text(s, tx, "appearance-copy", json);
                        })
                        .build(k)
                        .h(26.0)
                        .px(8.0)
                        .key("appearance-copy"),
                )
                .child(
                    ui::Button::new("Reset")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(|s| live_mut(s).app.preferences.reset_appearance())
                        .build(k)
                        .h(26.0)
                        .px(8.0)
                        .key("appearance-reset"),
                ),
        );
    let mut content = col().w_full().gap(8.0).child(header);
    let mut mode_cards = row().w_full().gap(8.0);
    for (mode, name) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] {
        mode_cards = mode_cards.child(
            swatch_card(
                name,
                96.0,
                mode_preview(mode, active_family),
                preferences.theme == mode,
                k,
            )
            .on_press(move |s: &mut Workspace| live_mut(s).app.preferences.theme = mode.into())
            .key(format!("theme-{mode}")),
        );
    }
    let family_label = if k.dark { "Dark theme" } else { "Light theme" };
    content = content
        .child(mode_cards)
        .child(ui::divider(k).mt(6.0))
        .child(ui::caption(family_label, k).pt(4.0));
    let mut families = row().w_full().flex_wrap().gap(8.0);
    for (id, name) in theme::FAMILIES {
        let palette = theme::appearance(k.dark, id, "theme");
        let preview = row()
            .w_full()
            .h(30.0)
            .radius(5.0)
            .fill(palette.c.bg_base)
            .child(rune::el().w(22.0).h_full().fill(palette.c.bg_deep))
            .child(
                rune::el()
                    .w(30.0)
                    .h(5.0)
                    .ml(8.0)
                    .mt(12.0)
                    .radius(2.0)
                    .fill(palette.c.text_accent),
            );
        let dark = k.dark;
        families = families.child(
            swatch_card(name, 84.0, preview, active_family == id, k)
                .on_press(move |s: &mut Workspace| {
                    let p = &mut live_mut(s).app.preferences;
                    if id == "vercel" && p.theme_family_for(dark) != id {
                        p.accent_color = "theme".into();
                    }
                    p.set_theme_family_for(dark, id);
                })
                .key(format!("family-{id}")),
        );
    }
    content = content.child(families).child(ui::divider(k).mt(8.0));
    let mut accents = row().flex_wrap().gap(6.0).center_y();
    for accent in theme::ACCENTS {
        let palette = theme::appearance(k.dark, active_family, accent);
        let dot = rune::el().size(26.0, 26.0).radius(13.0);
        let swatch = if preferences.accent_color == accent {
            dot.center()
                .fill(k.c.bg_base)
                .border(1.5, k.c.text_base)
                .child(
                    rune::el()
                        .size(18.0, 18.0)
                        .radius(9.0)
                        .fill(palette.c.text_accent),
                )
        } else {
            dot.fill(palette.c.text_accent)
        };
        accents = accents.child(
            k.interactive(swatch)
                .role("button")
                .label(format!("{accent} accent"))
                .focusable(true)
                .focus_ring(1.5, 2.0, k.c.border_focus)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.preferences.accent_color = accent.into()
                })
                .key(format!("accent-{accent}")),
        );
    }
    content = content.child(crate::settings::setting_row(
        "Accent colour",
        "",
        accents,
        k,
    ));
    let mut densities = ui::segmented_track();
    for (mode, label) in [("default", "Default"), ("compact", "Compact")] {
        let active = (mode == "compact" && preferences.density == "compact")
            || (mode == "default" && preferences.density != "compact");
        densities = densities.child(
            ui::segment(label, active, k)
                .key(format!("density-{mode}"))
                .grow(1.0)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.preferences.density = mode.into();
                }),
        );
    }
    let mut contrasts = ui::segmented_track();
    for (level, key, label) in [
        (-1i8, "soft", "Soft"),
        (0, "default", "Default"),
        (1, "high", "High"),
    ] {
        contrasts = contrasts.child(
            ui::segment(label, preferences.contrast == level, k)
                .key(format!("contrast-{key}"))
                .grow(1.0)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.preferences.contrast = level;
                }),
        );
    }
    let translucent = row().justify_end().child(
        Switch::new(preferences.translucent_sidebar)
            .label("Translucent sidebar")
            .hide_label()
            .on_toggle(|s: &mut Workspace| {
                let p = &mut live_mut(s).app.preferences;
                p.translucent_sidebar = !p.translucent_sidebar;
            })
            .build(k)
            .key("translucent-sidebar-switch"),
    );
    content = content
        .child(ui::divider(k))
        .child(crate::settings::setting_row("Density", "", densities, k))
        .child(ui::divider(k))
        .child(crate::settings::setting_row("Contrast", "", contrasts, k))
        .child(ui::divider(k))
        .child(crate::settings::setting_row(
            "Translucent sidebar",
            "",
            translucent,
            k,
        ));
    let mut scopes = ui::segmented_track();
    for (scope, key, label) in [
        (
            caelum_core::application::SessionScope::AllProjects,
            "all",
            "All projects",
        ),
        (
            caelum_core::application::SessionScope::CurrentProject,
            "current",
            "Current project",
        ),
    ] {
        scopes = scopes.child(
            ui::segment(label, preferences.session_scope == scope, k)
                .key(format!("session-scope-{key}"))
                .grow(1.0)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.preferences.session_scope = scope;
                }),
        );
    }
    let mut backgrounds = row().w_full().flex_wrap().gap(8.0);
    let selected_bg = crate::home::backgrounds::normalized(&preferences.home_background);
    for preset in crate::home::backgrounds::PRESETS {
        let top = rune::color::hex(preset.swatch[0]).unwrap();
        let bottom = rune::color::hex(preset.swatch[1]).unwrap();
        let id = preset.id;
        let preview = rune::el()
            .w_full()
            .h(30.0)
            .radius(5.0)
            .gradient(top, bottom);
        backgrounds = backgrounds.child(
            swatch_card(preset.name, 120.0, preview, selected_bg == id, k)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.preferences.home_background = id.into();
                })
                .key(format!("home-bg-{id}")),
        );
    }
    backgrounds = backgrounds.child(rune::el().w(120.0).min_w(120.0).grow(1.0).a11y_hidden());
    let peaceful = row().justify_end().child(
        Switch::new(preferences.peaceful_mode)
            .label("Peaceful mode")
            .hide_label()
            .on_toggle(|s: &mut Workspace| {
                let p = &mut live_mut(s).app.preferences;
                p.peaceful_mode = !p.peaceful_mode;
            })
            .build(k)
            .key("peaceful-mode-switch"),
    );
    let dim_split = row().justify_end().child(
        Switch::new(preferences.dim_inactive_split)
            .label("Dim inactive split pane")
            .hide_label()
            .on_toggle(|s: &mut Workspace| {
                let p = &mut live_mut(s).app.preferences;
                p.dim_inactive_split = !p.dim_inactive_split;
            })
            .build(k)
            .key("dim-inactive-split-switch"),
    );
    content
        .child(ui::divider(k).mt(8.0))
        .child(ui::caption("Home background", k).pt(8.0))
        .child(backgrounds)
        .child(ui::divider(k).mt(8.0))
        .child(crate::settings::setting_row(
            "Sidebar sessions",
            "",
            scopes,
            k,
        ))
        .child(ui::divider(k))
        .child(crate::settings::setting_row(
            "Peaceful mode",
            "Hide tool calls and reasoning in conversations.",
            peaceful,
            k,
        ))
        .child(ui::divider(k))
        .child(crate::settings::setting_row(
            "Dim inactive split pane",
            "Fade the unfocused pane while working in split view.",
            dim_split,
            k,
        ))
}

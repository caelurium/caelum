use caelum_core::application::{Preferences, TranscriptDensity};
use rune::{El, FileDialogOptions, TextEdit, col, row, text};
use rune_kit::{ButtonVariant, Kit, Switch};

use crate::live::{live, live_mut};
use crate::panels::Screen;
use crate::{Workspace, theme, ui};

#[derive(Default)]
pub(crate) struct State {
    pub(crate) ui_font: TextEdit,
    pub(crate) code_font: TextEdit,
    loaded: Option<(String, String)>,
    pub(crate) error: Option<String>,
}

impl State {
    pub(crate) fn sync(editors: &mut Self, preferences: &Preferences) {
        let next = (preferences.ui_font.clone(), preferences.code_font.clone());
        if editors.loaded.as_ref() == Some(&next) {
            return;
        }
        if !editors.ui_font.focused {
            editors.ui_font = TextEdit::new(&preferences.ui_font);
        }
        if !editors.code_font.focused {
            editors.code_font = TextEdit::new(&preferences.code_font);
        }
        editors.loaded = Some(next);
    }

    pub(crate) fn reload(&mut self, preferences: &Preferences) {
        self.ui_font = TextEdit::new(&preferences.ui_font);
        self.code_font = TextEdit::new(&preferences.code_font);
        self.loaded = Some((preferences.ui_font.clone(), preferences.code_font.clone()));
        self.error = None;
    }

    pub(crate) fn apply(&mut self, preferences: &mut Preferences) {
        let ui = self.ui_font.text.trim().to_owned();
        let code = self.code_font.text.trim().to_owned();
        if self.ui_font.text != ui {
            self.ui_font = TextEdit::new(&ui);
        }
        if self.code_font.text != code {
            self.code_font = TextEdit::new(&code);
        }
        preferences.ui_font = ui.clone();
        preferences.code_font = code.clone();
        self.loaded = Some((ui, code));
        self.error = None;
    }

    fn dirty(&self, preferences: &Preferences) -> bool {
        self.ui_font.text.trim() != preferences.ui_font.as_str()
            || self.code_font.text.trim() != preferences.code_font.as_str()
    }
}

pub(crate) fn sync(editors: &mut State, preferences: &Preferences) {
    State::sync(editors, preferences);
}

fn apply_fonts(s: &mut Workspace) {
    let l = live_mut(s);
    l.panels.appearance.apply(&mut l.app.preferences);
}

fn reset_appearance(s: &mut Workspace) {
    let l = live_mut(s);
    l.app.preferences.reset_appearance();
    l.panels.appearance.reload(&l.app.preferences);
}

fn appearance_owner(s: &Workspace, route: Option<u64>) -> bool {
    let p = &live(s).panels;
    p.route_id() == route
        && p.overlay() == Some(Screen::Settings)
        && p.settings_page == crate::settings::Page::Appearance
}

fn mode_preview(mode: &str, light_family: &str, dark_family: &str) -> El {
    let mini_pane = |dark: bool, grow: bool| {
        let p = theme::appearance(dark, if dark { dark_family } else { light_family }, "theme");
        let mut pane = row()
            .key(format!(
                "theme-preview-{mode}-{}",
                if dark { "dark" } else { "light" }
            ))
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
    let frame = row().w_full().h(46.0).radius(6.0);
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

fn family_row(preferences: &Preferences, dark: bool, k: &Kit) -> El {
    let active = preferences.theme_family_for(dark);
    let mut families = row().w_full().flex_wrap().gap(6.0);
    for (id, name) in theme::FAMILIES {
        let palette = theme::appearance(dark, id, "theme");
        let selected = active == id;
        let chip = row()
            .h(26.0)
            .min_w(76.0)
            .grow(1.0)
            .px(6.0)
            .center_y()
            .radius(6.0)
            .fill(palette.c.bg_base)
            .border(
                1.0,
                if selected {
                    palette.c.text_accent
                } else {
                    k.c.border_base
                },
            )
            .child(
                text(name)
                    .font(if selected {
                        k.ty.small_medium
                    } else {
                        k.ty.small
                    })
                    .color(palette.c.text_base)
                    .truncate()
                    .min_w(0.0),
            );
        families = families.child(
            k.interactive(chip)
                .role("button")
                .label(name)
                .focusable(true)
                .focus_ring(1.5, 1.0, k.c.border_focus)
                .on_press(move |s: &mut Workspace| {
                    let p = &mut live_mut(s).app.preferences;
                    if id == "vercel" && p.theme_family_for(dark) != id {
                        p.accent_color = "theme".into();
                    }
                    p.set_theme_family_for(dark, id);
                })
                .key(format!(
                    "family-{}-{id}",
                    if dark { "dark" } else { "light" }
                )),
        );
    }
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(if dark { "Dark" } else { "Light" })
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .w(34.0),
        )
        .child(families.grow(1.0).min_w(0.0))
}

fn font_fields(s: &Workspace, preferences: &Preferences, k: &Kit) -> El {
    let editors = &live(s).panels.appearance;
    let ui_font = ui::field(&editors.ui_font, "UI font", "System", k)
        .key("ui-font-field")
        .on_edit(|s: &mut Workspace| &mut live_mut(s).panels.appearance.ui_font)
        .on_submit(|s: &mut Workspace, _| apply_fonts(s));
    let code_font = ui::field(&editors.code_font, "Code font", "System mono", k)
        .key("code-font-field")
        .on_edit(|s: &mut Workspace| &mut live_mut(s).panels.appearance.code_font)
        .on_submit(|s: &mut Workspace, _| apply_fonts(s));
    let apply = ui::Button::new("Apply")
        .variant(ButtonVariant::Neutral)
        .disabled(!editors.dirty(preferences))
        .on_press(apply_fonts)
        .build(k)
        .key("apply-fonts");
    row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(ui_font.grow(1.0).min_w(0.0))
        .child(code_font.grow(1.0).min_w(0.0))
        .child(apply)
}

pub(crate) fn appearance_settings(s: &Workspace, k: &Kit) -> El {
    let preferences = &live(s).app.preferences;
    let active_family = preferences.theme_family_for(k.dark);
    let light_family = preferences.theme_family_for(false);
    let dark_family = preferences.theme_family_for(true);
    let header = row()
        .w_full()
        .flex_wrap()
        .center_y()
        .justify_between()
        .gap(8.0)
        .pb(4.0)
        .child(
            text("Appearance")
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
                    ui::Button::new("Import…")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press_tx(|s: &mut Workspace, tx| {
                            let route = live(s).panels.route_id();
                            tx.open_file(
                                FileDialogOptions {
                                    title: "Import appearance JSON".into(),
                                    ..Default::default()
                                }
                                .filter("JSON", &["json"]),
                                move |s: &mut Workspace, result, _| {
                                    if !appearance_owner(s, route) {
                                        return;
                                    }
                                    match result {
                                        Ok(Some(path)) => {
                                            match std::fs::read_to_string(&path)
                                                .map_err(|error| error.to_string())
                                                .and_then(|text| {
                                                    live_mut(s)
                                                        .app
                                                        .preferences
                                                        .apply_appearance_json(&text)
                                                }) {
                                                Ok(()) => {
                                                    let l = live_mut(s);
                                                    l.panels.appearance.reload(&l.app.preferences);
                                                }
                                                Err(error) => {
                                                    live_mut(s).panels.appearance.error =
                                                        Some(error);
                                                }
                                            }
                                        }
                                        Err(error) => {
                                            live_mut(s).panels.appearance.error =
                                                Some(error.to_string());
                                        }
                                        _ => {}
                                    }
                                },
                            )
                        })
                        .build(k)
                        .h(26.0)
                        .px(8.0)
                        .key("appearance-import"),
                )
                .child(
                    ui::Button::new("Reset")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(reset_appearance)
                        .build(k)
                        .h(26.0)
                        .px(8.0)
                        .key("appearance-reset"),
                ),
        );
    let mut content = col().w_full().gap(8.0).child(header);
    if let Some(error) = &live(s).panels.appearance.error {
        content = content.child(
            text(error.clone())
                .font(k.ty.small)
                .color(k.c.danger.fg)
                .wrap()
                .role("alert")
                .key("appearance-import-error"),
        );
    }
    let mut mode_cards = row().w_full().gap(8.0);
    for (mode, name) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] {
        mode_cards = mode_cards.child(
            swatch_card(
                name,
                96.0,
                mode_preview(mode, light_family, dark_family),
                preferences.theme == mode,
                k,
            )
            .on_press(move |s: &mut Workspace| live_mut(s).app.preferences.theme = mode.into())
            .key(format!("theme-{mode}")),
        );
    }
    content = content
        .child(mode_cards)
        .child(ui::divider(k).mt(6.0))
        .child(family_row(preferences, false, k))
        .child(family_row(preferences, true, k))
        .child(ui::divider(k).mt(8.0));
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
    for density in TranscriptDensity::ALL {
        densities = densities.child(
            ui::segment(density.label(), preferences.density == density, k)
                .key(format!("density-{}", density.as_str()))
                .grow(1.0)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.preferences.density = density;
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
            "Fonts",
            "",
            font_fields(s, preferences, k),
            k,
        ))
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

use caelum_core::application::{Preferences, TranscriptDensity};
use rune::{El, FileDialogOptions, TextEdit, col, row, text};
use rune_kit::{ButtonVariant, Kit, Menu, MenuItem, Placement, Switch};

use crate::live::{live, live_mut};
use crate::panels::Screen;
use crate::settings::{CONTROL_WIDTH, Page, group, heading, setting_row};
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

fn family_row(s: &Workspace, dark: bool, k: &Kit, layers: &mut Vec<El>) -> El {
    let preferences = &live(s).app.preferences;
    let label = if dark { "Dark theme" } else { "Light theme" };
    let active = theme::FAMILIES
        .iter()
        .find(|(id, _)| *id == preferences.theme_family_for(dark))
        .unwrap_or(&theme::FAMILIES[0])
        .1;
    let picker = crate::settings::picker(
        s,
        k,
        layers,
        label,
        &theme::FAMILIES.map(|(_, name)| name.to_owned()),
        active,
        move |s, value| {
            let Some((id, _)) = theme::FAMILIES.into_iter().find(|(_, name)| *name == value) else {
                return;
            };
            let p = &mut live_mut(s).app.preferences;
            if matches!(id, "vercel" | "translucent") && p.theme_family_for(dark) != id {
                p.accent_color = "theme".into();
            }
            p.set_theme_family_for(dark, id);
        },
    );
    let palette = theme::active(preferences, dark);
    let c = &palette.c;
    let is_translucent = preferences.theme_family_for(dark) == "translucent";
    let preview_bg = if is_translucent {
        c.bg_base.mix(c.border_base, if dark { 0.45 } else { 0.25 })
    } else {
        c.bg_base
    };
    let preview_sidebar = if is_translucent {
        c.bg_deep
            .mix(c.border_strong, if dark { 0.35 } else { 0.2 })
    } else {
        c.bg_deep
    };
    let preview = row()
        .key(if dark {
            "theme-preview-dark"
        } else {
            "theme-preview-light"
        })
        .size(76.0, 44.0)
        .radius(k.radius.md)
        .clip_rounded(k.radius.md)
        .fill(preview_bg)
        .border(1.0, k.c.border_base)
        .a11y_hidden()
        .child(
            col()
                .w(20.)
                .h_full()
                .fill(preview_sidebar)
                .px(3.)
                .pt(6.)
                .gap(4.)
                .child(rune::el().w_full().h(5.).radius(1.).fill(c.pressed))
                .child(rune::el().w(10.).h(2.).fill(c.border_strong)),
        )
        .child(rune::el().w(1.).h_full().fill(c.border_weak))
        .child(
            col()
                .padding(5.)
                .grow(1.)
                .gap(3.)
                .child(
                    rune::el()
                        .self_end()
                        .w(26.)
                        .h(7.)
                        .radius(2.)
                        .fill(c.layer_02),
                )
                .child(rune::el().w(30.).h(2.).fill(c.text_base))
                .child(rune::el().w(20.).h(2.).fill(c.text_muted))
                .child(
                    col()
                        .mt(3.)
                        .w_full()
                        .h(10.)
                        .padding(2.)
                        .radius(2.)
                        .fill(c.layer_01)
                        .child(
                            rune::el()
                                .self_end()
                                .size(6., 6.)
                                .radius(1.)
                                .fill(c.bg_accent),
                        ),
                ),
        );
    row()
        .w_full()
        .center_y()
        .flex_wrap()
        .gap(12.)
        .py(8.)
        .child(preview)
        .child(
            text(label)
                .font(theme::row_title(k))
                .color(k.c.text_base)
                .grow(1.)
                .min_w(80.),
        )
        .child(picker)
}

fn font_fields(s: &Workspace, preferences: &Preferences, k: &Kit) -> El {
    let editors = &live(s).panels.appearance;
    let ui_font = ui::field(&editors.ui_font, "UI font", "Inter", k)
        .key("ui-font-field")
        .on_edit(|s: &mut Workspace| &mut live_mut(s).panels.appearance.ui_font)
        .on_submit(|s: &mut Workspace, _| apply_fonts(s));
    let code_font = ui::field(&editors.code_font, "Code font", "System monospace", k)
        .key("code-font-field")
        .on_edit(|s: &mut Workspace| &mut live_mut(s).panels.appearance.code_font)
        .on_submit(|s: &mut Workspace, _| apply_fonts(s));
    let apply = ui::Button::new("Apply")
        .variant(ButtonVariant::Neutral)
        .disabled(!editors.dirty(preferences))
        .on_press(apply_fonts)
        .build(k)
        .key("apply-fonts");
    let inline = rune::memo::window_layout("settings-page").is_some_and(|r| r[2] >= 1024.);
    let field = |name: &str, input: El| {
        if inline {
            row()
                .center_y()
                .gap(8.)
                .child(text(name).font(theme::row_title(k)).color(k.c.text_base))
                .child(input.w(CONTROL_WIDTH))
        } else {
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(ui::caption(name, k))
                .child(input)
        }
    };
    row()
        .w_full()
        .py(12.)
        .gap(8.)
        .justify_between()
        .child(field("UI font", ui_font))
        .child(field("Code font", code_font))
        .child(apply.self_end())
}

fn import_appearance(s: &mut Workspace, tx: &mut rune::Tx) {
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
            let l = live_mut(s);
            let result = match result {
                Ok(Some(path)) => std::fs::read_to_string(path)
                    .map_err(|error| error.to_string())
                    .and_then(|text| l.app.preferences.apply_appearance_json(&text)),
                Ok(None) => return,
                Err(error) => Err(error.to_string()),
            };
            match result {
                Ok(()) => l.panels.appearance.reload(&l.app.preferences),
                Err(error) => l.panels.appearance.error = Some(error),
            }
        },
    )
}

fn actions(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let close = |s: &mut Workspace| live_mut(s).panels.settings_menu = None;
    let open = live(s).panels.settings_menu.as_deref() == Some("appearance-actions");
    Menu::new("appearance-actions")
        .label("Appearance actions")
        .placement(Placement::BottomEnd)
        .min_width(200.0)
        .open(open)
        .on_close(close)
        .item(
            MenuItem::new("Copy JSON")
                .key("appearance-copy")
                .on_select_tx(move |s: &mut Workspace, tx| {
                    close(s);
                    let json = live(s).app.preferences.export_appearance_json();
                    crate::copy_feedback::text(s, tx, "appearance-actions-trigger", json);
                }),
        )
        .item(
            MenuItem::new("Import theme JSON…")
                .key("appearance-import")
                .on_select_tx(move |s: &mut Workspace, tx| {
                    close(s);
                    import_appearance(s, tx);
                }),
        )
        .separator()
        .item(
            MenuItem::new("Reset appearance")
                .key("appearance-reset")
                .on_select(move |s: &mut Workspace| {
                    close(s);
                    reset_appearance(s);
                }),
        )
        .build(k, layers);
    // Anchor to the focusable button itself so Escape also returns here from search.
    let trigger = if s
        .copy_feedback
        .is_active("appearance-actions-trigger", s.clock)
    {
        crate::quiet_button(&rune_kit::glyphs::CHECK, "Copied")
    } else {
        crate::quiet_button(&ui::MORE, "Appearance actions")
    };
    trigger
        .expanded(open)
        .on_press(|s: &mut Workspace| {
            live_mut(s).panels.settings_menu = Some("appearance-actions".into());
        })
        .build(k)
        .has_popup(rune::HasPopup::Menu)
        .controls("appearance-actions-menu")
        .key("appearance-actions-trigger")
}

fn switch_row(
    title: &str,
    detail: &str,
    key: &str,
    enabled: bool,
    toggle: fn(&mut Preferences),
    k: &Kit,
) -> El {
    let control = Switch::new(enabled)
        .label(title)
        .hide_label()
        .on_toggle(move |s: &mut Workspace| toggle(&mut live_mut(s).app.preferences))
        .build(k)
        .key(key);
    setting_row(title, detail, row().justify_end().child(control), k)
}

pub(crate) fn appearance_settings(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let preferences = &live(s).app.preferences;
    let active_family = preferences.theme_family_for(k.dark);
    let header = heading(Page::Appearance, k).child(actions(s, k, layers));
    let mut content = col().w_full().gap(16.).child(header);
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
    let mut modes = ui::segmented_track().label("Mode");
    for (mode, name) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] {
        modes = modes.child(
            ui::segment(name, preferences.theme == mode, k)
                .grow(1.0)
                .on_press(move |s: &mut Workspace| live_mut(s).app.preferences.theme = mode.into())
                .key(format!("theme-{mode}")),
        );
    }
    let mut accents = row()
        .role("radiogroup")
        .label("Accent colour")
        .focus_group()
        .flex_wrap()
        .gap(10.0)
        .center_y()
        .justify_end();
    for accent in theme::ACCENTS {
        let palette = theme::appearance(k.dark, active_family, accent);
        let dot = rune::el().size(22.0, 22.0).radius(11.0);
        let swatch = if preferences.accent_color == accent {
            dot.center()
                .fill(k.c.bg_base)
                .border(1.5, k.c.text_base)
                .child(
                    rune::el()
                        .size(14.0, 14.0)
                        .radius(7.0)
                        .fill(palette.c.text_accent),
                )
        } else {
            dot.fill(palette.c.text_accent)
        };
        accents = accents.child(
            k.interactive(swatch)
                .role("radio")
                .label(format!("{accent} accent"))
                .checked(preferences.accent_color == accent)
                .focus_selected(preferences.accent_color == accent)
                .focusable(true)
                .focus_ring(1.5, 2.0, k.c.border_focus)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.preferences.accent_color = accent.into()
                })
                .key(format!("accent-{accent}")),
        );
    }
    let mut densities = ui::segmented_track().label("Density");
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
    let mut contrasts = ui::segmented_track().label("Contrast");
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
    content = content
        .child(group(
            "Theme",
            [
                setting_row("Mode", "", modes, k),
                family_row(s, false, k, layers),
                family_row(s, true, k, layers),
                setting_row("Accent colour", "", accents, k),
                setting_row("Contrast", "", contrasts, k),
            ],
            k,
        ))
        .child(group(
            "Typography",
            [
                font_fields(s, preferences, k),
                setting_row("Density", "", densities, k),
            ],
            k,
        ));
    let glass = preferences.theme_family_for(k.dark) == "translucent";
    let translucent_switch = Switch::new(glass || preferences.translucent_sidebar)
        .disabled(glass)
        .label("Translucent sidebar")
        .hide_label()
        .on_toggle(|s: &mut Workspace| {
            let p = &mut live_mut(s).app.preferences;
            p.translucent_sidebar = !p.translucent_sidebar;
        })
        .build(k)
        .key("translucent-sidebar-switch");
    let mut scopes = ui::segmented_track().label("Sidebar sessions");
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
    let mut backgrounds = row().w_full().gap(6.0).pt(8.0);
    let selected_bg = crate::home::backgrounds::normalized(&preferences.home_background);
    let mut selected_name = "";
    for preset in crate::home::backgrounds::PRESETS {
        let id = preset.id;
        let image = live(s).media.home_thumbnail(preset, k.dark);
        if selected_bg == id {
            selected_name = preset.name;
        }
        let preview = rune::el()
            .w_full()
            .h(44.0)
            .radius(k.radius.md)
            .clip_rounded(k.radius.md)
            .pixels_fit(image.pixels(), rune::SurfaceFit::Fill);
        backgrounds = backgrounds.child(
            k.interactive(
                col()
                    .min_w(0.)
                    .grow(1.)
                    .padding(3.)
                    .radius(k.radius.md)
                    .border(
                        1.,
                        if selected_bg == id {
                            k.c.text_accent
                        } else {
                            rune::Color::TRANSPARENT
                        },
                    )
                    .child(preview),
            )
            .role("button")
            .label(preset.name)
            .help(preset.name)
            .focusable(true)
            .focus_selected(selected_bg == id)
            .focus_ring(1.5, 1.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| {
                live_mut(s).app.preferences.home_background = id.into();
            })
            .key(format!("home-bg-{id}")),
        );
    }
    let background = col()
        .w_full()
        .py(10.)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(
                    text("Home background")
                        .font(theme::row_title(k))
                        .color(k.c.text_base),
                )
                .child(ui::caption(selected_name, k)),
        )
        .child(backgrounds);
    content
        .child(group(
            "Workspace",
            [
                setting_row(
                    "Translucent sidebar",
                    "",
                    row().justify_end().child(translucent_switch),
                    k,
                ),
                setting_row("Sidebar sessions", "", scopes, k),
                background,
            ],
            k,
        ))
        .child(group(
            "Behavior",
            [
                switch_row(
                    "Group tool calls and thoughts",
                    "",
                    "group-tool-calls-switch",
                    preferences.group_tool_calls,
                    |p| p.group_tool_calls = !p.group_tool_calls,
                    k,
                ),
                switch_row(
                    "Peaceful mode",
                    "",
                    "peaceful-mode-switch",
                    preferences.peaceful_mode,
                    |p| p.peaceful_mode = !p.peaceful_mode,
                    k,
                ),
                switch_row(
                    "Dim inactive split pane",
                    "",
                    "dim-inactive-split-switch",
                    preferences.dim_inactive_split,
                    |p| p.dim_inactive_split = !p.dim_inactive_split,
                    k,
                ),
            ],
            k,
        ))
}

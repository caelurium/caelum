//! Setting pages shared by the full-window Settings view.
use super::{Page, heading, picker_owner, setting_row};
use crate::context::EditMenu;
use crate::ui::Button;
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use caelum_core::{
    application::{Preferences, Task},
    updates,
};
use rune::{El, FileDialogOptions, TextStyle, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, Switch, glyphs};

fn reset_notifications(s: &mut Workspace) {
    let defaults = Preferences::default();
    let p = &mut live_mut(s).app.preferences;
    p.notifications = defaults.notifications;
    p.notification_mode = defaults.notification_mode;
    p.sound_volume = defaults.sound_volume;
    p.background_shells = defaults.background_shells;
    p.input_needed = defaults.input_needed;
}

fn reset_worktrees(s: &mut Workspace) {
    let defaults = Preferences::default();
    let p = &mut live_mut(s).app.preferences;
    p.worktree_idle_days = defaults.worktree_idle_days;
    p.weekly_worktree_cleanup = defaults.weekly_worktree_cleanup;
}

fn reset_button(key: &'static str, action: impl Fn(&mut Workspace) + 'static, k: &Kit) -> El {
    Button::new("Reset")
        .variant(ButtonVariant::GhostMuted)
        .on_press(action)
        .build(k)
        .h(26.0)
        .px(8.0)
        .key(key)
        .self_center()
}

pub(super) fn worktrees(s: &Workspace, k: &Kit) -> El {
    let idle_days = live(s).app.worktree_idle_days();
    let weekly = live(s).app.weekly_worktree_cleanup();
    let mut thresholds = ui::segmented_track();
    for days in [7u32, 14, 30] {
        thresholds = thresholds.child(
            ui::segment(&format!("{days} days"), idle_days == days, k)
                .on_press(move |s: &mut Workspace| {
                    live_mut(s).app.set_worktree_idle_days(days);
                })
                .key(format!("worktree-idle-{days}")),
        );
    }
    col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(heading("Worktrees", "", k).grow(1.0).min_w(0.0))
                .child(reset_button("reset-worktrees", reset_worktrees, k)),
        )
        .child(ui::caption("Storage directory", k))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    ui::field(
                        &live(s).panels.directory,
                        "Worktree storage directory",
                        "~/.caelum/worktrees",
                        k,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .key("worktree-directory-field")
                    .edit_menu("worktree-directory", |s| {
                        Some(&mut live_mut(s).panels.directory)
                    }),
                )
                .child(
                    Button::new("Browse…")
                        .variant(ButtonVariant::Neutral)
                        .on_press_tx(|s: &mut Workspace, tx| {
                            let route = live(s).panels.route_id();
                            tx.open_folder(
                                FileDialogOptions::default(),
                                move |s: &mut Workspace, result, _| {
                                    if !picker_owner(s, route, Page::Worktrees) {
                                        return;
                                    }
                                    match result {
                                        Ok(Some(path)) => live_mut(s)
                                            .panels
                                            .directory
                                            .replace_text(path.to_string_lossy().into_owned()),
                                        Err(error) => live_mut(s).app.error = Some(error.to_string()),
                                        _ => {}
                                    }
                                },
                            )
                        })
                        .build(k)
                        .key("worktree-browse")
                        .self_center(),
                ),
        )
        .children({
            let dirty =
                live(s).panels.directory.text != live(s).app.preferences.worktree_directory;
            let custom = !live(s).app.preferences.worktree_directory.is_empty()
                || !live(s).panels.directory.text.is_empty();
            (dirty || custom).then(|| {
                row()
                    .w_full()
                    .flex_wrap()
                    .gap(8.0)
                    .center_y()
                    .children(custom.then(|| {
                        Button::new("Use default location")
                            .variant(ButtonVariant::Neutral)
                            .on_press(|s: &mut Workspace| {
                                let l = live_mut(s);
                                l.panels.directory.clear();
                                l.app.preferences.worktree_directory.clear();
                            })
                            .build(k)
                    }))
                    .child(rune::el().grow(1.0))
                    .children(dirty.then(|| {
                        Button::new("Save directory")
                            .variant(ButtonVariant::Contrast)
                            .on_press(|s: &mut Workspace| {
                                let l = live_mut(s);
                                l.app.preferences.worktree_directory =
                                    l.panels.directory.text.clone();
                            })
                            .build(k)
                    }))
            })
        })
        .child(ui::divider(k))
        .child(setting_row(
            "Stale threshold",
            "Clean worktrees with no recent session activity are badged as stale after this many days.",
            thresholds,
            k,
        ))
        .child(ui::divider(k))
        .child(setting_row(
            "Weekly cleanup",
            "While Caelum is open, remove clean worktrees whose pull request was merged. Branches and commits are kept; dirty, unpushed, ignored or busy worktrees are skipped.",
            row().justify_end().child(
                Switch::new(weekly)
                    .label("Weekly worktree cleanup")
                    .hide_label()
                    .on_toggle(|s: &mut Workspace| {
                        let l = live_mut(s);
                        let enabled = l.app.weekly_worktree_cleanup();
                        l.app.set_weekly_worktree_cleanup(!enabled);
                    })
                    .build(k)
                    .key("weekly-worktree-cleanup"),
            ),
            k,
        ))
}

pub(super) fn notifications(s: &Workspace, k: &Kit) -> El {
    let p = &live(s).app.preferences;
    let mut body = col().w_full().child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(heading("Notifications", "", k).grow(1.0).min_w(0.0))
            .child(reset_button("reset-notifications", reset_notifications, k)),
    );
    let mut modes = ui::segmented_track();
    for (name, detail, mode) in [
        ("Off", "Keep the workspace quiet", "off"),
        (
            "Background",
            "Notify when the response isn’t visible",
            "background",
        ),
        ("Always", "Notify whenever work finishes", "always"),
    ] {
        modes = modes.child(
            ui::segment(
                name,
                (p.notifications && p.notification_mode == mode)
                    || (!p.notifications && mode == "off"),
                k,
            )
            .help(detail)
            .grow(1.0)
            .on_press(move |s: &mut Workspace| {
                let p = &mut live_mut(s).app.preferences;
                p.notification_mode = mode.into();
                p.notifications = mode != "off";
            })
            .key(format!("notification-{mode}")),
        );
    }
    body = body
        .child(setting_row(
            "When to notify",
            "Background: only when the response isn't visible.",
            modes,
            k,
        ))
        .child(ui::divider(k));
    const VOLUME_STOPS: [(u8, &str); 5] = [
        (0, "Mute"),
        (25, "25%"),
        (50, "50%"),
        (75, "75%"),
        (100, "100%"),
    ];
    let stops: Vec<ui::slider::Stop> = VOLUME_STOPS
        .iter()
        .map(|(v, label)| ui::slider::Stop {
            key: format!("notification-volume-{v}"),
            label,
            description: None,
        })
        .collect();
    let position = ui::slider::Position::Explicit(((p.sound_volume as usize + 12) / 25).min(4));
    let volume_slider = ui::slider::stepped_slider(
        "Volume",
        &format!("{}%", p.sound_volume),
        "notification-volume-slider",
        &stops,
        position,
        |s, idx| {
            if let Some(&(value, _)) = idx.and_then(|i| VOLUME_STOPS.get(i)) {
                live_mut(s).app.preferences.sound_volume = value;
            }
        },
        k,
    );
    body = body
        .child(
            col()
                .w_full()
                .py(12.0)
                .gap(10.0)
                .role("group")
                .label("Notification volume")
                .key("settings-notification-volume")
                .child(volume_slider)
                .child(
                    row().w_full().justify_end().child(
                        Button::new("Test sound")
                            .variant(ButtonVariant::Neutral)
                            .disabled(p.sound_volume == 0)
                            .on_press(|s: &mut Workspace| live_mut(s).app.test_sound())
                            .build(k)
                            .key("test-sound"),
                    ),
                ),
        )
        .child(ui::divider(k));
    for (name, shell) in [
        ("Background shell completions", true),
        ("Approvals and questions needing input", false),
    ] {
        let enabled = if shell {
            p.background_shells
        } else {
            p.input_needed
        };
        body = body.child(setting_row(
            name,
            "",
            row().justify_end().child(
                Switch::new(enabled)
                    .label(name)
                    .hide_label()
                    .on_toggle(move |s: &mut Workspace| {
                        let p = &mut live_mut(s).app.preferences;
                        if shell {
                            p.background_shells = !p.background_shells;
                        } else {
                            p.input_needed = !p.input_needed;
                        }
                    })
                    .build(k)
                    .key(if shell {
                        "background-shells-switch"
                    } else {
                        "input-needed-switch"
                    }),
            ),
            k,
        ));
    }
    body
}

pub(super) fn about(s: &Workspace, k: &Kit) -> El {
    let details = format!(
        "Caelum {}\n{} · {}\nMIT licence\n{}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        updates::REPOSITORY_URL
    );
    let platform = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    let architecture = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "Apple silicon",
        ("macos", "x86_64") => "Intel",
        (_, "aarch64") => "ARM64",
        (_, "x86_64") => "x64",
        (_, other) => other,
    };
    let mut body = col().w_full().gap(16.0).child(
        row()
            .w_full()
            .gap(16.0)
            .center_y()
            .py(8.0)
            .role("group")
            .label("Caelum version")
            .focusable(true)
            .focus_ring(1.0, 0.0, k.c.border_focus)
            .key("about-summary")
            .child(
                row()
                    .size(64.0, 64.0)
                    .center()
                    .radius(14.0)
                    .fill(k.c.layer_01)
                    .border(1.0, k.c.border_base)
                    .child(icon(&crate::ORBIT, 34.0).color(k.c.text_accent)),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        text("Caelum")
                            .font(TextStyle::new(24.0, 600.0).lh(30.0))
                            .color(k.c.text_base),
                    )
                    .child(ui::caption("A native home for AI coding agents.", k))
                    .child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(
                                ui::caption(format!("Version {}", env!("CARGO_PKG_VERSION")), k)
                                    .selectable(true),
                            )
                            .child(ui::caption("·", k))
                            .child(ui::caption(format!("{platform} · {architecture}"), k)),
                    ),
            )
            .child(
                crate::quiet_button(&glyphs::COPY, "Copy app details")
                    .on_press_tx(move |_: &mut Workspace, tx| tx.copy(details.clone()))
                    .build(k)
                    .key("copy-app-details"),
            ),
    );
    body = body.child(crate::updates::view(s, k));
    let mut links = row().w_full().gap(8.0);
    for (name, url, key) in [
        ("Source code", updates::REPOSITORY_URL, "about-repository"),
        ("Release notes", updates::RELEASES_URL, "about-releases"),
        ("MIT licence", updates::LICENSE_URL, "about-licence"),
    ] {
        links = links.child(
            k.interactive(
                row()
                    .grow(1.0)
                    .min_w(0.0)
                    .h(32.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(6.0)
                    .child(text(name).font(k.ty.ui).color(k.c.text_base).grow(1.0))
                    .child(icon(&ui::EXTERNAL, 13.0).color(k.c.icon_muted)),
            )
            .role("link")
            .label(name)
            .help("Open in browser")
            .focusable(true)
            .focus_ring(1.0, 0.0, k.c.border_focus)
            .on_press_tx(move |_: &mut Workspace, tx| {
                let _ = tx.open_url(url);
            })
            .key(key),
        );
    }
    body = body.child(links).child(ui::divider(k));
    body = body.child(setting_row(
        "Import preferences",
        "From a legacy Caelum settings file.",
        row().justify_end().child(
            Button::new("Import JSON…")
                .variant(ButtonVariant::Neutral)
                .on_press_tx(|s: &mut Workspace, tx| {
                    let route = live(s).panels.route_id();
                    tx.open_file(
                        FileDialogOptions::default(),
                        move |s: &mut Workspace, result, _| {
                            if !picker_owner(s, route, Page::About) {
                                return;
                            }
                            match result {
                                Ok(Some(path)) => live_mut(s).app.task(Task::ImportSettings {
                                    path: path.to_string_lossy().into_owned(),
                                }),
                                Err(error) => live_mut(s).app.error = Some(error.to_string()),
                                _ => {}
                            }
                        },
                    )
                })
                .build(k)
                .key("import-settings"),
        ),
        k,
    ));
    if let Some(error) = live(s).app.services.error(&Task::ImportSettings {
        path: String::new(),
    }) {
        body = body.child(ui::caption(error, k).color(k.c.danger.fg).selectable(true));
    }
    body
}

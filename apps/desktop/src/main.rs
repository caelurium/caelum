mod activity;
mod app;
mod checkouts;
mod code_view;
mod commands;
mod completion;
mod composer;
mod context;
mod copy_feedback;
mod diagrams;
mod evaluation;
mod home;
mod keys;
use keys::on_key;
mod latency;
mod lifecycle;
mod live;
mod media;
mod merge;
mod models;
mod notifications;
mod overview;
mod palette;
mod panels;
mod questions;
mod remote;
mod runner;
mod select;
mod settings;
mod shells;
mod split;
mod starters;
mod state;
mod subagents;
mod terminal;
mod theme;
mod ui;
mod updates;
mod worktree;

#[cfg(test)]
mod tests;

use app::spec;
use rune::{
    Cx, El, Icon, Key, KeyEvent, ScrollSpec, Spring, TextStyle, Tx, col, icon, row, text,
    text_input,
};
use rune_kit::diff::{DiffMode, DiffView};
use rune_kit::shell::{
    self, PaneMotion, RowStatus, Sidebar, SidebarHeader, SidebarToggle, SplitView, Toolbar,
};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, Markdown, glyphs,
};
use state::Workspace;

static PLUS: Icon = Icon {
    name: "plus",
    view: 16.0,
    body: r#"<path d="M8 3v10M3 8h10" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#,
};
static ORBIT: Icon = Icon {
    name: "orbit",
    view: 24.0,

    body: r#"<path d="M20.341 6.484A10 10 0 0 1 10.266 21.85M3.659 17.516A10 10 0 0 1 13.74 2.152" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="12" r="3" fill="none" stroke="currentColor" stroke-width="2"/><circle cx="19" cy="5" r="2" fill="none" stroke="currentColor" stroke-width="2"/><circle cx="5" cy="19" r="2" fill="none" stroke="currentColor" stroke-width="2"/>"#,
};
static SEND: Icon = Icon {
    name: "send",
    view: 16.0,
    body: r#"<path d="M8 13V3m-5 5 5-5 5 5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static STOP: Icon = Icon {
    name: "stop",
    view: 16.0,
    body: r#"<rect x="4" y="4" width="8" height="8" rx="1" fill="currentColor"/>"#,
};
static APPEARANCE: Icon = Icon {
    name: "appearance",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M8 2.5a5.5 5.5 0 0 1 0 11Z" fill="currentColor"/>"#,
};

fn quiet_button(glyph: &'static Icon, label: &str) -> IconButton {
    IconButton::new(glyph)
        .variant(IconButtonVariant::GhostMuted)
        .label(ui::shortcut(label))
        .control_size(ControlSize::Regular)
}

fn sidebar(s: &Workspace, k: &Kit, translucent: bool) -> El {
    if s.live.is_some() {
        return live::sidebar(s, k, translucent);
    }
    let mut sidebar = Sidebar::new()
        .label("Sessions")
        .inset(0.0)
        .row_gap(5.0)
        .header_gap(12.0)
        .header_padding(12.0, 12.0)
        .header(
            SidebarHeader::new("Projects")
                .action(row().children(ui::sidebar_collapse(s, k)))
                .build(k),
        )
        .header(
            col()
                .w_full()
                .padding(12.0)
                .gap(5.0)
                .radius(10.0)
                .fill(k.c.layer_02)
                .border(1.0, k.c.border_base)
                .child(text("caelum").font(k.ty.ui_medium).color(k.c.text_base))
                .child(
                    text("main  ·  1 changed file")
                        .font(k.ty.small)
                        .color(k.c.text_muted),
                ),
        )
        .header(
            Button::new("New session")
                .icon(&PLUS)
                .variant(ButtonVariant::Neutral)
                .on_press(|s: &mut Workspace| s.new_session())
                .build(k)
                .key("new-session")
                .w_full(),
        )
        .header(
            SidebarHeader::new("Sessions")
                .count(s.sessions.len())
                .build(k),
        )
        .footer(
            col()
                .gap(6.0)
                .px(8.0)
                .py(8.0)
                .child(
                    text("Offline fixture")
                        .font(k.ty.small_medium)
                        .color(k.c.text_accent),
                )
                .child(
                    text("Local sample · simulated replies")
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .wrap(),
                ),
        );
    for (i, session) in s.sessions.iter().enumerate() {
        let mut item = ui::session_row(
            &session.title,
            if session.working() {
                "Generating sample reply…"
            } else {
                "caelum  /  main"
            },
            s.selected == i,
            k,
        )
        .on_select(move |s: &mut Workspace, _| s.selected = i);
        if session.working() {
            item = item.status(RowStatus::Other(ui::busy_icon(&ui::CLOCK, 12.0, k)));
        }
        let item = ui::selected_row(
            item.build(k).key(format!("session-{i}")),
            s.selected == i,
            k,
        );
        sidebar = sidebar.child(item);
    }
    sidebar.build(k)
}

fn transcript(
    s: &Workspace,
    k: &Kit,
    reduced_motion: bool,
    padding: f32,
    layers: &mut Vec<El>,
) -> El {
    if s.live.is_some() {
        return live::transcript(s, k, reduced_motion, padding, layers);
    }
    let mut content = col()
        .w_full()
        .max_w(840.0)
        .px(padding)
        .pt(28.0)
        .pb(28.0 + composer::clearance())
        .gap(28.0);
    if s.active().turns.is_empty() {
        content = content.child(
            col()
                .w_full()
                .py(64.0)
                .gap(10.0)
                .items_center()
                .child(icon(&ORBIT, 32.0).color(k.c.text_accent))
                .child(
                    text("A little room to think")
                        .font(TextStyle::new(22.0, 550.0))
                        .color(k.c.text_base)
                        .wrap(),
                )
                .child(
                    text("Send a message to try the simulated stream.")
                        .font(k.ty.ui)
                        .color(k.c.text_muted)
                        .wrap(),
                ),
        );
    }
    for (i, turn) in s.active().turns.iter().enumerate() {
        let user = ui::user_message(&turn.prompt, k);
        let mut entry = col()
            .key(format!("turn-{i}"))
            .w_full()
            .gap(22.0)
            .child(user);
        if turn.tool.is_some() {
            let toggle = Button::new(format!("Run {}", s.sample.command))
                .icon(if turn.expanded() {
                    &glyphs::CHEVRON_DOWN
                } else {
                    &glyphs::CARET_RIGHT
                })
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| {
                    let turn = &mut s.active_mut().turns[i];
                    turn.toggle_tool();
                })
                .build(k)
                .key(format!("tool-{i}"))
                .expanded(turn.expanded());
            let mut tool = col().w_full().gap(8.0).child(toggle.self_start());
            if turn.expanded() {
                tool = tool.child(
                    text(s.sample.output.clone())
                        .font(k.ty.mono)
                        .color(k.c.text_muted)
                        .wrap()
                        .selectable(true)
                        .padding(12.0)
                        .fill(k.c.layer_01)
                        .radius(8.0),
                );
            }
            entry = entry.child(tool);
        }
        let working = turn.working();
        let copy_key = format!("copy-{i}");
        let feedback_key = copy_key.clone();
        let answer = col()
            .w_full()
            .gap(10.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_between()
                    .child(
                        text(if working {
                            "Rune · generating sample…"
                        } else if turn.stopped() {
                            "Rune · stopped"
                        } else {
                            "Rune · sample response"
                        })
                        .font(k.ty.small)
                        .color(k.c.text_muted),
                    )
                    .child(
                        crate::copy_feedback::button(s, &copy_key, "Copy response")
                            .on_press_tx(move |s: &mut Workspace, tx| {
                                let text = s.active().turns[i].response().to_owned();
                                crate::copy_feedback::text(s, tx, feedback_key.clone(), text);
                            })
                            .build(k)
                            .key(copy_key),
                    ),
            )
            .child(
                Markdown::new(turn.response())
                    .selectable(true)
                    .streaming(working)
                    .reveal(if reduced_motion { 0.0 } else { 0.12 })
                    .render(&theme::markdown(k))
                    .key(format!("answer-{i}")),
            );
        content = content.child(entry.child(answer));
    }
    col()
        .key(format!("transcript-{}", s.selected))
        .role("region")
        .label("Conversation")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .child(content)
}

fn composer(s: &Workspace, k: &Kit, padding: f32, wide: bool, layers: &mut Vec<El>) -> El {
    if s.live.is_some() {
        return live::composer(s, k, padding, wide, layers);
    }
    let session = s.active();
    let input = text_input(&session.draft, TextStyle::new(14.0, 400.0).lh(23.0))
        .key(format!("draft-{}", s.selected))
        .label("Message")
        .placeholder("Message the sample workspace…", k.c.text_muted)
        .color(k.c.text_base)
        .selection_color(k.selection())
        .w_full()
        .on_edit(|s: &mut Workspace| &mut s.active_mut().draft)
        .on_input_key(on_key)
        .on_submit(Workspace::send);
    let submit = ui::Button::new("Send")
        .icon(&SEND)
        .variant(ButtonVariant::Contrast)
        .disabled(session.working() || session.draft.text.trim().is_empty())
        .on_press_tx(Workspace::send)
        .build(k)
        .key("send")
        .label("Send message");
    let mut controls = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(text("Demo model").font(k.ty.small).color(k.c.text_muted))
        .child(rune::el().grow(1.0));
    if session.working() {
        controls = controls.child(
            ui::Button::new("Stop")
                .icon(&STOP)
                .variant(ButtonVariant::GhostMuted)
                .on_press(|s: &mut Workspace| s.active_mut().stop())
                .build(k)
                .key("stop")
                .label("Stop generation"),
        );
    } else if wide {
        controls = controls.child(
            text("↵ Send · ⇧↵ Newline")
                .font(k.ty.small)
                .color(k.c.text_muted),
        );
    }
    ui::composer(
        ui::composer_editor(input, 56.0, 180.0),
        controls.child(submit),
        rune::el(),
        padding,
        k,
    )
}

fn inspector(s: &Workspace, k: &Kit) -> El {
    if s.live.is_some() {
        return panels::inspector(s, k);
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(12.0)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .px(12.0)
                .child(text("Changes").font(k.ty.ui_medium).color(k.c.text_base))
                .child(
                    quiet_button(&glyphs::CLOSE, "Hide changes")
                        .on_press(|s: &mut Workspace| s.inspector.set_open(false))
                        .build(k)
                        .key("close-inspector"),
                ),
        )
        .child(
            text("caelum / main · sample patch")
                .font(k.ty.small)
                .color(k.c.text_muted)
                .px(12.0),
        )
        .child(
            Button::new(if s.diff.mode() == DiffMode::Unified {
                "Split diff"
            } else {
                "Unified diff"
            })
            .variant(ButtonVariant::GhostMuted)
            .on_press(|s: &mut Workspace| {
                s.diff.set_mode(if s.diff.mode() == DiffMode::Unified {
                    DiffMode::Split
                } else {
                    DiffMode::Unified
                });
            })
            .build(k)
            .key("diff-mode")
            .self_start()
            .ml(8.0),
        )
        .child(DiffView::new(|s: &Workspace| &s.diff, |s: &mut Workspace| &mut s.diff).build(s, k))
}

fn peaceful_toggle(s: &Workspace, k: &Kit) -> Option<El> {
    let l = live::live(s);
    if !matches!(
        l.panels.screen,
        panels::Screen::Conversation | panels::Screen::Remote
    ) {
        return None;
    }
    let active = l.app.preferences.peaceful_mode;
    let button = if active {
        k.interactive(
            row()
                .h(28.0)
                .px(8.0)
                .gap(5.0)
                .center_y()
                .radius(6.0)
                .fill(k.alpha(k.c.bg_accent, 0.14))
                .border(1.0, k.alpha(k.c.text_accent, 0.25))
                .child(icon(&ui::PEACEFUL, 13.0).color(k.c.text_accent))
                .child(
                    text("Peaceful")
                        .font(k.ty.small_medium)
                        .color(k.c.text_accent),
                ),
        )
        .role("button")
        .label("Disable peaceful mode")
        .help("Show tool calls and reasoning")
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(|s: &mut Workspace| {
            live::live_mut(s).app.preferences.peaceful_mode = false;
        })
    } else {
        quiet_button(&ui::PEACEFUL, "Enable peaceful mode")
            .on_press(|s: &mut Workspace| {
                live::live_mut(s).app.preferences.peaceful_mode = true;
            })
            .build(k)
            .help("Hide tool calls and reasoning")
    };
    Some(button.key("peaceful-mode-toggle"))
}

fn view(s: &Workspace, cx: &mut Cx<Workspace>) -> El {
    let dark = match s.live.as_ref().map(|l| l.app.preferences.theme.as_str()) {
        Some("dark") => true,
        Some("light") => false,
        _ => cx.system_dark(),
    };
    let k = s.live.as_ref().map_or_else(
        || theme::kit(dark),
        |live| {
            theme::with_contrast(
                theme::with_density(
                    theme::appearance(
                        dark,
                        live.app.preferences.theme_family_for(dark),
                        &live.app.preferences.accent_color,
                    ),
                    &live.app.preferences.density,
                ),
                live.app.preferences.contrast,
            )
        },
    );
    let vercel = s
        .live
        .as_ref()
        .is_some_and(|l| l.app.preferences.theme_family_for(dark) == "vercel");
    let pane_border = if vercel {
        k.alpha(k.c.text_base, 0.12)
    } else {
        k.c.border_base
    };
    let mut layers = Vec::new();
    if settings::is_open(s) {
        return settings::window(s, &k, cx.titlebar_inset(), &mut layers);
    }
    // Both the split view and the activity rail use the outer window's breakpoint.
    let window_width = cx.layout("workspace-root").map_or(1280.0, |r| r[2]);

    let mut sidebar_pane = s.sidebar;
    let mut inspector_pane = s.inspector;
    let route = s
        .live
        .as_ref()
        .and_then(|l| l.panels.placement(window_width));
    if let Some(place) = route {
        inspector_pane = s.detail_inspector;
        inspector_pane.set_open(place == panels::Placement::Detail);
        if place == panels::Placement::Page && window_width - sidebar_pane.shown_width() < 320.0 {
            sidebar_pane.set_open(false);
        }
    }
    inspector_pane.set_width(
        inspector_pane
            .width()
            .min(window_width - s.sidebar.shown_width() - 280.0),
    );
    if inspector_pane.is_open() {
        sidebar_pane.set_width(
            s.sidebar
                .width()
                .min(window_width - inspector_pane.width() - 280.0),
        );
    }
    if let Some(live) = s.live.as_ref() {
        live.window_width.set(window_width);
    }
    let main_rect = cx.layout("main-pane");
    let width = main_rect.map_or(840.0, |r| r[2]);
    let height = main_rect.map_or(720.0, |r| r[3]);
    let split_visible = s
        .live
        .as_ref()
        .is_some_and(|l| l.split.is_visible(window_width));
    let padding = if width < 540.0 { 16.0 } else { 32.0 };
    let transcript_padding = if split_visible
        && s.live
            .as_ref()
            .is_some_and(|l| l.split.orientation == split::SplitOrientation::Vertical)
    {
        20.0
    } else {
        padding
    };
    let composer_wide = width > 760.0;
    let remote = s
        .live
        .as_ref()
        .is_some_and(|l| l.panels.screen == panels::Screen::Remote);
    let page = route == Some(panels::Placement::Page);
    let main = if page {
        panels::route_view(s, &k, &mut layers, pane_border)
    } else if remote {
        remote::screen(s, &k, padding, cx.is_reduced_motion(), &mut layers)
    } else if home::is_home(s) {
        home::view(s, &k, cx.is_reduced_motion(), &mut layers)
    } else if overview::is_overview(s) {
        let mut pane = col()
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(rune::el().w_full().h(1.0).fill(pane_border));
        if overview::needs_bookmark(s) {
            pane = pane
                .child(transcript(
                    s,
                    &k,
                    cx.is_reduced_motion(),
                    transcript_padding,
                    &mut layers,
                ))
                .child(composer::overlay(composer(
                    s,
                    &k,
                    padding,
                    width > 760.0,
                    &mut layers,
                )))
                .child(
                    col()
                        .pin(Some(0.0), Some(1.0), Some(0.0), Some(0.0))
                        .fill(k.c.bg_base)
                        .child(overview::view(s, &k, &mut layers)),
                );
        } else {
            pane = pane.child(overview::view(s, &k, &mut layers));
        }
        pane
    } else {
        col()
            .w_full()
            .h_full()
            .min_h(0.0)
            .items_center()
            .child(rune::el().w_full().h(1.0).fill(pane_border))
            .child(transcript(
                s,
                &k,
                cx.is_reduced_motion(),
                transcript_padding,
                &mut layers,
            ))
    };
    let has_composer = s.live.as_ref().is_none_or(|live| {
        if split_visible {
            split::composer_target(live).is_some()
        } else {
            !matches!(
                live.panels.screen,
                panels::Screen::Home
                    | panels::Screen::Overview
                    | panels::Screen::Review
                    | panels::Screen::Remote
            )
        }
    });
    let main = if page {
        main
    } else if split_visible {
        let panes = split::wrap_main(
            s,
            &k,
            main,
            cx.is_reduced_motion(),
            window_width,
            (width, height),
            transcript_padding,
            pane_border,
            &mut layers,
        );
        if has_composer {
            split::dock_composer(
                live::live(s),
                panes,
                composer(s, &k, padding, composer_wide, &mut layers),
            )
        } else {
            panes
        }
    } else if has_composer {
        main.child(composer::overlay(composer(
            s,
            &k,
            padding,
            composer_wide,
            &mut layers,
        )))
    } else {
        main
    };
    let main = main.children((vercel && sidebar_pane.is_open()).then(|| {
        rune::el()
            .key("sidebar-divider")
            .w(1.0)
            .pin(Some(0.0), Some(8.0), None, Some(12.0))
            .linear_gradient(
                std::f32::consts::PI,
                [
                    (0.0, rune::Color::TRANSPARENT),
                    (0.04, pane_border),
                    (0.96, pane_border),
                    (1.0, rune::Color::TRANSPARENT),
                ],
            )
            .a11y_hidden()
    }));
    // In the live workspace the single global titlebar above covers this band; the shell
    // keeps it only as the reserved drag/traffic-light height. Fixture views keep the
    // standalone header.
    let toolbar =
        if s.live.is_some() {
            Toolbar::new()
        } else {
            Toolbar::new()
                .leading(panels::route_toolbar(s, &k).unwrap_or_else(|| {
                    split::toolbar_heading(s, &k, cx, window_width, pane_border)
                }))
                .trailing(
                    quiet_button(
                        &shell::INSPECTOR,
                        if s.inspector.is_open() {
                            "Hide changes"
                        } else {
                            "Show changes"
                        },
                    )
                    .expanded(s.inspector.is_open())
                    .on_press(|s: &mut Workspace| s.inspector.toggle())
                    .build(&k)
                    .key("inspector-toggle"),
                )
        };

    let mut shell_kit = k.clone();
    shell_kit.radius.lg = 0.0;
    shell_kit.c.border_muted = k.c.bg_base;
    let translucent = cfg!(target_os = "macos")
        && sidebar_pane.is_open()
        && s.live
            .as_ref()
            .is_some_and(|l| l.app.preferences.translucent_sidebar);
    if translucent {
        // The material is behind the Metal layer; an opaque SplitView would hide it.
        shell_kit.c.bg_deep = rune::Color::TRANSPARENT;
    }
    let main = if let Some(bar) = s.live.as_ref().and_then(|_| remote::native::banner(s, &k)) {
        col()
            .w_full()
            .h_full()
            .min_h(0.)
            .child(bar)
            .child(main.grow(1.).min_h(0.))
    } else {
        main
    };
    let inset = if s.live.is_some() { 0.0 } else { 12.0 };
    let shell = SplitView::new(main)
        .sidebar(
            &sidebar_pane,
            |s: &mut Workspace| &mut s.sidebar,
            if sidebar_pane.is_open() {
                sidebar(s, &k, translucent)
            } else {
                rune::el()
            },
        )
        .inspector(
            &inspector_pane,
            move |s: &mut Workspace| {
                if route.is_some() {
                    &mut s.detail_inspector
                } else {
                    &mut s.inspector
                }
            },
            if route == Some(panels::Placement::Detail) {
                panels::route_view(s, &k, &mut layers, pane_border)
            } else if inspector_pane.is_open() {
                inspector(s, &k)
            } else {
                rune::el()
            },
        )
        .toolbar(toolbar)
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(0.0)
        .sidebar_padding(inset, inset)
        .sidebar_toggle(SidebarToggle::new())
        .pane_motion(PaneMotion::new().spring(Spring::new(0.22, 0.0)))
        .reduced_motion(cx.is_reduced_motion());
    let shell = if s.live.is_some() || s.sidebar.is_open() {
        shell.hide_sidebar_toggle()
    } else {
        shell
    }
    .build(&shell_kit);
    if s.live.is_some() {
        live::overlays(s, &k, &mut layers);
        panels::overlays(s, &k, &mut layers);
        models::overlay(s, &k, &mut layers);
        context::overlay(s, &k, &mut layers);
        live::delete_confirmation(s, &k, &mut layers);
    }
    let titlebar = ui::titlebar::view(s, &k, cx, window_width, sidebar_pane.is_open(), pane_border);
    let body = if let Some(rail) = ui::rail::visible(window_width)
        .then(|| ui::rail::view(s, &k))
        .flatten()
    {
        row()
            .w_full()
            .h_full()
            .child(rail)
            .child(shell.grow(1.0).min_w(0.0))
    } else {
        shell
    };
    col()
        .key("workspace-root")
        .w_full()
        .h_full()
        .on_key(on_key)
        .on_paste(|s: &mut Workspace, text, tx| {
            if tx.focus_within("terminal-screen") {
                panels::terminal_paste(s, text);
            }
        })
        .on_secondary_press(context::workspace)
        .children(translucent.then(|| {
            rune::el()
                .absolute(0.0, 0.0)
                .w_full()
                .h(shell::TOOLBAR_HEIGHT)
                .fill(k.c.bg_deep)
                .a11y_hidden()
        }))
        .child(body)
        .children(titlebar)
        .children(layers)
}

fn main() {
    lifecycle::run();
}

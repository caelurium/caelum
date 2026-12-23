mod activity;
mod app;
mod automations;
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
mod monitor;
mod notifications;
mod overview;
mod palette;
mod panels;
mod performance;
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
    Cx, El, Icon, Key, KeyEvent, ScrollSpec, TextStyle, Tx, col, icon, row, text, text_input,
};
use rune_kit::diff::{DiffMode, DiffView};
use rune_kit::shell::{
    self, PaneMotion, RowStatus, Sidebar, SidebarHeader, SidebarToggle, SplitView, Toolbar,
};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, glyphs};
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
        .max_w(theme::READING_WIDTH)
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
        let user = ui::prompt(
            s,
            k,
            theme::density(Default::default()),
            &format!("sample-{i}"),
            turn.prompt.clone(),
            |text| diagrams::chat_markdown(s, k, ("sample-user", s.selected, i), text),
            None,
        );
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
                            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                                let text = s.active().turns[i].response().to_owned();
                                crate::copy_feedback::text(s, tx, feedback_key.clone(), text);
                            })
                            .build(k)
                            .key(copy_key),
                    ),
            )
            .child(
                diagrams::chat_markdown(s, k, ("sample-reply", s.selected, i), turn.response())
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
    if l.panels.placement(l.window_width.get()) == Some(panels::Placement::Page)
        || !matches!(l.panels.screen, panels::Screen::Conversation)
    {
        return None;
    }
    let active = l.app.preferences.peaceful_mode;
    let button = if active {
        quiet_button(&ui::PEACEFUL_FILLED, "Peaceful mode")
            .variant(IconButtonVariant::Ghost)
            .help("Peaceful mode · Show tools and reasoning")
    } else {
        quiet_button(&ui::PEACEFUL, "Peaceful mode")
            .help("Peaceful mode · Hide tools and reasoning")
    };
    Some(
        button
            .on_press(|s: &mut Workspace| {
                let p = &mut live::live_mut(s).app.preferences;
                p.peaceful_mode = !p.peaceful_mode;
            })
            .build(k)
            .checked(active)
            .key("peaceful-mode-toggle"),
    )
}

fn window(s: &Workspace, cx: &mut Cx<Workspace>, k: Kit, glass: bool) -> El {
    cx.help_look(theme::help_look(&k));
    if s.live.as_ref().is_some_and(|l| l.recovery.is_some()) {
        return live::recovery::view(s, &k, cx.titlebar_inset());
    }
    let vercel = s
        .live
        .as_ref()
        .is_some_and(|l| theme::flat(&l.app.preferences, k.dark));
    let pane_border = if vercel {
        k.c.border_weak
    } else {
        k.c.border_base
    };
    let mut layers = Vec::new();
    if settings::is_open(s) {
        return settings::window(s, &k, cx.titlebar_inset(), &mut layers, glass);
    }
    // Pane placement uses the outer window, independent of the current dock widths.
    let window_width = cx
        .layout_size("workspace-root")
        .map_or(1280.0, |size| size[0]);
    if let Some(live) = s.live.as_ref() {
        live.window_width.set(window_width);
    }
    let route = s
        .live
        .as_ref()
        .and_then(|l| l.panels.placement(window_width));
    let layout = ui::workspace::Layout::new(s, window_width, route);
    let sidebar_pane = layout.sidebar;
    let inspector_pane = layout.inspector;
    let main_rect = cx.layout("main-pane");
    let width = main_rect.map_or(840.0, |r| r[2]);
    let height = main_rect.map_or(720.0, |r| r[3]);
    let split_visible = s.live.as_ref().is_some_and(|l| l.shows_split(window_width));
    let padding = if width < 540.0 { 16.0 } else { 32.0 };
    let transcript_padding = if s.live.as_ref().is_some_and(|l| l.shows_columns()) {
        20.0
    } else {
        padding
    };
    let composer_wide = width > 760.0;
    let titlebar_rule = || ui::titlebar::rule(pane_border, sidebar_pane.is_open());
    let workspace_pane = |key: &'static str| {
        let pane = col().w_full().h_full().min_h(0.0).child(titlebar_rule());
        if split_visible || s.live.is_none() {
            return pane;
        }
        // Fade the whole pane once, keeping the shell and individual thread switches stable.
        let pane = pane.key(key).transition(rune::Transition::opacity());
        if cx.is_reduced_motion() {
            pane.transition_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
        } else {
            pane.transition_motion(
                rune::Curve::tween(0.14, rune::Easing::EASE_OUT),
                rune::Curve::tween(0.10, rune::Easing::EASE_OUT),
            )
        }
    };
    let page = route == Some(panels::Placement::Page);
    let mut page_header = None;
    let main = if page {
        let (view, header) = panels::route_view(s, &k, &mut layers, pane_border);
        page_header = header;
        view
    } else if layout.inspector_in_main {
        inspector(s, &k)
    } else if home::is_home(s) {
        home::view(
            s,
            &k,
            sidebar_pane.is_open(),
            inspector_pane.is_open(),
            cx.is_reduced_motion(),
            &mut layers,
        )
    } else if automations::active(s) {
        automations::view(s, &k, &mut layers)
    } else if overview::is_overview(s) {
        let mut pane = workspace_pane("overview-pane");
        if overview::needs_bookmark(s) {
            pane = pane
                .child(transcript(
                    s,
                    &k,
                    cx.is_reduced_motion(),
                    transcript_padding,
                    &mut layers,
                ))
                .children((!split_visible).then(|| {
                    composer::overlay(composer(s, &k, padding, width > 760.0, &mut layers))
                }))
                .child(
                    col()
                        .pin(Some(0.0), Some(1.0), Some(0.0), Some(0.0))
                        .fill(k.c.surface_base)
                        .child(overview::view(s, &k, &mut layers)),
                );
        } else {
            pane = pane.child(overview::view(s, &k, &mut layers));
        }
        pane
    } else {
        workspace_pane("conversation-pane")
            .items_center()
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
            live.focused_session().is_some()
        } else {
            !matches!(
                live.panels.screen,
                panels::Screen::Home
                    | panels::Screen::Automations
                    | panels::Screen::Overview
                    | panels::Screen::Review
            )
        }
    });
    let main = if page || layout.inspector_in_main {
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
        if has_composer && split::composer_column(live::live(s)).is_none() {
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
    let sidebar_divider = |left, right| {
        rune::el()
            .key("sidebar-divider")
            .w(1.0)
            .pin(left, Some(8.0), right, Some(12.0))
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
    };
    let main = main.children(
        (vercel && sidebar_pane.is_open() && !home::is_home(s))
            .then(|| sidebar_divider(Some(0.0), None)),
    );
    // In the live workspace the single global titlebar above covers this band; the shell
    // keeps it only as the reserved drag/traffic-light height. Fixture views keep the
    // standalone header.
    let toolbar = if s.live.is_some() {
        Toolbar::new()
    } else {
        Toolbar::new()
            .leading(split::toolbar_heading(s, &k, cx, window_width, pane_border))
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
    if vercel && layout.peek_sidebar {
        // Rune's peek surface already paints the same bg_deep as the dock.
        shell_kit.elevation.floating.clear();
    }
    let translucent = cfg!(target_os = "macos")
        && !glass
        && sidebar_pane.is_open()
        && s.live
            .as_ref()
            .is_some_and(|l| l.app.preferences.translucent_sidebar);
    if translucent || glass {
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
            move |s: &mut Workspace| {
                if layout.peek_sidebar {
                    &mut s.compact_sidebar
                } else {
                    &mut s.sidebar
                }
            },
            if vercel && sidebar_pane.is_peeking() {
                sidebar(s, &k, false)
                    .fill(k.c.surface_weak)
                    .child(sidebar_divider(None, Some(0.0)))
            } else if sidebar_pane.is_peeking() {
                sidebar(s, &k, false)
                    .fill(k.c.layer_01)
                    .border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_base)
            } else if sidebar_pane.is_open() {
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
                panels::route_view(s, &k, &mut layers, pane_border).0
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
        .pane_motion(PaneMotion::new().spring(k.motion.disclosure))
        .reduced_motion(cx.is_reduced_motion());
    let shell = if layout.peek_sidebar {
        shell.sidebar_peek(shell::SidebarPeek::new().edge(0.0, std::time::Duration::ZERO))
    } else {
        shell
    };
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
    let titlebar = ui::titlebar::view(
        s,
        &k,
        cx,
        window_width,
        sidebar_pane,
        pane_border,
        page_header,
    );
    let body = layout.columns(s, &k, shell, pane_border, cx.env().scale);
    col()
        .key("workspace-root")
        .w_full()
        .h_full()
        .on_key_preview(keys::preview)
        .on_key(on_key)
        .on_paste(|s: &mut Workspace, text, tx| {
            if tx.focus_within("terminal-screen") {
                panels::terminal_paste(s, text);
            }
        })
        .on_secondary_press(context::workspace)
        .child(theme::window_tint(&k, glass))
        .children(translucent.then(|| {
            rune::el()
                .absolute(0.0, 0.0)
                .w_full()
                .h(shell::TOOLBAR_HEIGHT)
                .fill(k.c.bg_deep)
                .a11y_hidden()
        }))
        .child(body)
        .children(monitor::view(s, &k, window_width))
        .children(
            s.live
                .as_ref()
                .filter(|_| !s.sidebar_visible())
                .and_then(|_| live::background_approval(s, &k, false)),
        )
        .children(titlebar)
        .children(layers)
}

fn main() {
    lifecycle::run();
}

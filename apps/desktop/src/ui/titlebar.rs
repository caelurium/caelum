use crate::{Workspace, context, live, panels, quiet_button, split, ui};
use caelum_core::application::FeedSession;
use rune::{Color, Cx, El, Icon, row};
use rune_kit::{Kit, shell};

static FORWARD: Icon = Icon {
    name: "forward",
    view: 16.0,
    body: r#"<path d="m6 3 5 5-5 5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

fn dock_actions(mut actions: El, s: &Workspace, k: &Kit) -> El {
    let l = live::live(s);
    let files = s.inspector.is_open() && l.panels.inspector == panels::Screen::Files;
    if files || panels::inspector_project(l).is_some() {
        let label = if files { "Hide Files" } else { "Show Files" };
        actions = actions.child(
            quiet_button(&ui::FOLDER, label)
                .help(label)
                .expanded(files)
                .on_press(move |s: &mut Workspace| {
                    if files {
                        s.inspector.set_open(false);
                    } else {
                        panels::show(s, panels::Screen::Files);
                    }
                })
                .build(k)
                .key("files-toggle"),
        );
    }
    let terminal = l.panels.terminal.is_open();
    if terminal || panels::terminal_owner(l).is_some() {
        let label = if terminal {
            "Hide Terminal"
        } else {
            "Show Terminal"
        };
        actions = actions.child(
            quiet_button(&ui::TERMINAL, label)
                .help(format!("{label}  {}", crate::keys::TERMINAL_SHORTCUT_LABEL))
                .expanded(terminal)
                .on_press(panels::toggle_terminal)
                .build(k)
                .key("terminal-toggle"),
        );
    }
    actions
}

pub(crate) fn view(
    s: &Workspace,
    k: &Kit,
    cx: &Cx<Workspace>,
    window_width: f32,
    sidebar: shell::PaneState,
    pane_border: Color,
    page_header: Option<El>,
) -> Option<El> {
    let l = s.live.as_ref()?;
    let sidebar_open = sidebar.is_open() || sidebar.is_peeking();
    let screen = l.panels.screen;
    let page = l.panels.placement(window_width) == Some(panels::Placement::Page);
    let split = l.shows_split(window_width);
    let inbox = crate::overview::visible(l) && l.overview.tab == crate::overview::Tab::PullRequests;
    let threads = matches!(screen, panels::Screen::Conversation | panels::Screen::Home);
    let can_back = l.panels.history.can_go_back();
    let can_forward = l.panels.history.can_go_forward();
    let mut leading = row().center_y().gap(2.0).child(
        quiet_button(
            &shell::SIDEBAR,
            if sidebar_open {
                "Hide sidebar"
            } else {
                "Show sidebar"
            },
        )
        .expanded(sidebar_open)
        .on_press(Workspace::toggle_sidebar)
        .build(k)
        .key("sidebar-toggle"),
    );
    if !sidebar_open {
        leading = leading.children(ui::navigation::titlebar(l, k));
    }
    // Keep session history out of the inbox and review's Back slot.
    // Home only needs the history pair when there's a forward branch.
    if (can_forward || (can_back && screen != panels::Screen::Home))
        && !page
        && !inbox
        && !l.review_visible()
    {
        leading = leading
            .child(
                quiet_button(&ui::BACK, "Back")
                    .disabled(!can_back)
                    .on_press(panels::history_back)
                    .build(k)
                    .key("rail-back")
                    .opacity(if can_back { 1.0 } else { 0.35 }),
            )
            .child(
                quiet_button(&FORWARD, "Forward")
                    .disabled(!can_forward)
                    .on_press(panels::history_forward)
                    .build(k)
                    .key("rail-forward")
                    .opacity(if can_forward { 1.0 } else { 0.35 }),
            );
    }
    let compact_usage = l.panels.route_screen() == Some(panels::Screen::Stats)
        && window_width - sidebar.shown_width() < 720.;
    if sidebar.is_open() && !compact_usage {
        let room = sidebar.width() - cx.chrome_insets().leading - 14.0;
        leading = row()
            .w(room.max(80.0))
            .center_y()
            .pr(12.0)
            .children(
                (room >= 174.0 && screen != panels::Screen::Home)
                    .then(|| crate::home::wordmark(k, 0.21).key("sidebar-wordmark")),
            )
            .child(rune::el().grow(1.0))
            .child(leading);
    }
    let center = if page {
        page_header
    } else if split {
        Some(split::toolbar_heading(s, k, cx, window_width, pane_border))
    } else if threads {
        Some(ui::tabs::strip(
            s,
            k,
            cx.layout_size("workspace-titlebar-tabs")
                .map(|size| size[0]),
        ))
    } else if inbox {
        Some(
            rune::text("Pull requests")
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        )
    } else if screen == panels::Screen::Overview && !sidebar_open {
        Some(
            row()
                .center_y()
                .gap(6.0)
                .child(
                    quiet_button(&ui::BACK, "Leave Overview")
                        .on_press(crate::overview::close)
                        .build(k)
                        .key("overview-back"),
                )
                .child(
                    rune::text("Overview")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                ),
        )
    } else if screen == panels::Screen::Review {
        Some(panels::review_navigation(s, k))
    } else {
        None
    };
    // Land the controls at once when returning from a page route.
    let mut trailing = row().center_y().gap(4.0).instant_changes();
    if threads && !page && !split && !l.app.open_tabs.is_empty() {
        // Home shares the strip with conversations. Keep New thread out of
        // a second click by reserving the widest open tab's standard actions.
        let attach = l.app.open_tabs.iter().any(|tab| {
            matches!(tab, FeedSession::Local(i) if l.app.sessions.get(*i).is_some_and(|s| s.unbound))
        });
        trailing = trailing
            .min_w(if attach { 108. } else { 84. })
            .justify_end();
    }
    if threads && split && !page {
        trailing = trailing.child(ui::tabs::plus(k));
    }
    if screen == panels::Screen::Conversation
        && !page
        && !split
        && let Some(index) = l.app.selected
    {
        trailing = trailing
            .children(crate::subagents::parent_back_button(s, k, index))
            .child(live::session_badges(s, k, index, false));
    } else if l.managed_thread() && !page && !split {
        trailing = trailing.children(crate::remote::browse_button(l, k));
    }
    if (threads || split) && l.panels.route_id().is_none() {
        trailing = dock_actions(trailing, s, k);
    }
    // Cover the shell's entire drag band, including the gap above sidebar material.
    let band = shell::toolbar_height(k);
    let bar = shell::WindowTitlebar::from_insets(cx.chrome_insets())
        .key("workspace-titlebar")
        .fill(Color::TRANSPARENT)
        .height(band)
        .leading(leading)
        .trailing(trailing.child(context::workspace_button(s, k)));
    let bar = match center {
        Some(center) => bar.tabs(center),
        None => bar,
    };
    let bar = bar
        .build(k)
        .pb((band - ui::TITLEBAR_HEIGHT).max(0.))
        .absolute(0.0, 0.0)
        .w_full();
    // Rune raises the floating sidebar over the toolbar band as well.
    Some(if sidebar.is_peeking() {
        bar.raise()
    } else {
        bar
    })
}

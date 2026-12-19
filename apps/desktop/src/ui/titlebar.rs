use crate::{Workspace, context, live, panels, peaceful_toggle, quiet_button, split, ui};
use caelum_core::application::FeedSession;
use rune::{Color, Cx, El, row};
use rune_kit::{Kit, glyphs, shell};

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
    let threads = matches!(
        screen,
        panels::Screen::Conversation | panels::Screen::Remote | panels::Screen::Home
    );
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
    if !page && !l.dedicated_workspace() {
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
                quiet_button(&glyphs::CARET_RIGHT, "Forward")
                    .disabled(!can_forward)
                    .on_press(panels::history_forward)
                    .build(k)
                    .key("rail-forward")
                    .opacity(if can_forward { 1.0 } else { 0.35 }),
            );
    }
    if !sidebar_open {
        leading = leading.children(ui::navigation::titlebar(l, k));
    } else {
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
    } else if screen == panels::Screen::Overview {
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
    // The cluster gains the timeline action and session badges when a page route
    // returns. Land it at once so its buttons never glide under the pointer or
    // across the tabs; presence and colour springs are unaffected.
    let mut trailing = row().center_y().gap(4.0).instant_changes();
    if threads && !page && !split && !l.app.open_tabs.is_empty() {
        // Home shares the strip with conversations. Keep New thread out of
        // a second click by reserving the widest open tab's standard actions.
        // Peaceful and Workspace use 24 pt each; local tabs also have the
        // timeline and a badge slot, which can hold Attach to project.
        let mut width: f32 = 52.;
        for tab in &l.app.open_tabs {
            if let FeedSession::Local(i) = tab {
                width = 84.;
                if l.app
                    .sessions
                    .get(*i)
                    .is_some_and(|session| session.unbound)
                {
                    width += 24.;
                    break;
                }
            }
        }
        trailing = trailing.min_w(width).justify_end();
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
            .child(live::session_badges(s, k, index, false))
            .children(live::browse_button(s, k, index));
    }
    let bar = shell::WindowTitlebar::from_insets(cx.chrome_insets())
        .key("workspace-titlebar")
        .height(ui::TITLEBAR_HEIGHT)
        .leading(leading)
        .trailing(
            trailing
                .children(peaceful_toggle(s, k))
                .child(context::workspace_button(s, k)),
        );
    let bar = match center {
        Some(center) => bar.tabs(center),
        None => bar,
    };
    let bar = bar.build(k).absolute(0.0, 0.0).w_full();
    // Rune raises the floating sidebar over the toolbar band as well.
    Some(if sidebar.is_peeking() {
        bar.raise()
    } else {
        bar
    })
}

use crate::{Workspace, context, live, panels, peaceful_toggle, quiet_button, split, ui};
use rune::{Color, Cx, El, icon, row, text};
use rune_kit::{Kit, glyphs, shell};

/// The one cold-start entry for the terminal dock. While the dock is open its
/// own Terminal tab is the same control, so this trigger leaves to avoid a
/// duplicate. It stays visible at compact widths and carries a text label.
fn open_terminal(s: &Workspace, k: &Kit) -> Option<El> {
    let l = s.live.as_ref()?;
    if s.inspector.is_open() || l.panels.route_id().is_some() {
        return None;
    }
    let has_checkout = panels::terminal_owner(l).is_some();
    Some(
        k.interactive(
            row()
                .h(28.0)
                .px(8.0)
                .gap(5.0)
                .center_y()
                .radius(6.0)
                .fill(k.alpha(k.c.text_base, if k.dark { 0.08 } else { 0.06 }))
                .child(
                    icon(&ui::TERMINAL, 14.0)
                        .color(k.c.icon_muted)
                        .a11y_hidden(),
                )
                .child(
                    text("Terminal")
                        .font(k.ty.small_medium)
                        .color(k.c.text_muted),
                ),
        )
        .role("button")
        .label("Open Terminal")
        .help(if has_checkout {
            "Open the current checkout's shell"
        } else {
            "Choose a checkout to open Terminal"
        })
        .disabled(!has_checkout)
        .focusable(has_checkout)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .key("open-terminal")
        .on_press_tx(|s: &mut Workspace, tx| panels::open_terminal(s, tx)),
    )
}

pub(crate) fn view(
    s: &Workspace,
    k: &Kit,
    cx: &Cx<Workspace>,
    window_width: f32,
    sidebar_open: bool,
    pane_border: Color,
) -> Option<El> {
    let l = s.live.as_ref()?;
    let screen = l.panels.screen;
    let page = l.panels.placement(window_width) == Some(panels::Placement::Page);
    let split = l.split.is_visible(window_width);
    let threads = matches!(
        screen,
        panels::Screen::Conversation | panels::Screen::Remote | panels::Screen::Home
    );
    let can_back = l.panels.history.can_go_back();
    let can_forward = l.panels.history.can_go_forward();
    let mut leading = row()
        .center_y()
        .gap(2.0)
        .child(
            quiet_button(
                &shell::SIDEBAR,
                if sidebar_open {
                    "Hide sidebar"
                } else {
                    "Show sidebar"
                },
            )
            .expanded(sidebar_open)
            .on_press(|s: &mut Workspace| s.sidebar.toggle())
            .build(k)
            .key("sidebar-toggle"),
        )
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
    if !sidebar_open && !ui::rail::visible(window_width) {
        leading = leading.children(ui::rail::destinations(l, k));
    }
    let center = if page {
        panels::route_toolbar(s, k)
    } else if split {
        Some(split::toolbar_heading(s, k, cx, window_width, pane_border))
    } else if threads {
        Some(ui::tabs::strip(
            s,
            k,
            cx.layout_size("workspace-titlebar-tabs")
                .map(|size| size[0]),
        ))
    } else {
        None
    };
    // The cluster gains the browse chevron and session badges when a page route
    // returns. Land it at once so its buttons never glide under the pointer or
    // across the tabs; presence and colour springs are unaffected.
    let mut trailing = row().center_y().gap(4.0).instant_changes();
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
            .children(live::browse_button(s, k, index))
            .child(live::session_badges(s, k, index, false));
    }
    trailing = trailing.children(open_terminal(s, k));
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
    Some(bar.build(k).absolute(0.0, 0.0).w_full())
}

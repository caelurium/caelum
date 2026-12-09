use crate::{PLUS, Workspace, live::live_mut, panels::Screen};
use rune::{El, Icon, col, el, icon, row};
use rune_kit::Kit;

const BACK_ICON: Icon = Icon {
    name: "rail-back",
    view: 16.0,
    body: r#"<path d="M10.5 3.5 6 8l4.5 4.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const FORWARD_ICON: Icon = Icon {
    name: "rail-forward",
    view: 16.0,
    body: r#"<path d="M5.5 3.5 10 8l-4.5 4.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const HOME_ICON: Icon = Icon {
    name: "rail-home",
    view: 16.0,
    body: r#"<path d="M2.5 7.2 8 2.5l5.5 4.7v6.3a.8.8 0 0 1-.8.8H9.8v-4H6.2v4H3.3a.8.8 0 0 1-.8-.8V7.2Z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>"#,
};

const OVERVIEW_ICON: Icon = Icon {
    name: "rail-overview",
    view: 16.0,
    body: r#"<rect x="2.2" y="2.2" width="4.8" height="4.8" rx="1.1" fill="none" stroke="currentColor" stroke-width="1.4"/><rect x="9" y="2.2" width="4.8" height="4.8" rx="1.1" fill="none" stroke="currentColor" stroke-width="1.4"/><rect x="2.2" y="9" width="4.8" height="4.8" rx="1.1" fill="none" stroke="currentColor" stroke-width="1.4"/><rect x="9" y="9" width="4.8" height="4.8" rx="1.1" fill="none" stroke="currentColor" stroke-width="1.4"/>"#,
};

const SETTINGS_ICON: Icon = Icon {
    name: "rail-settings",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="2.3" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M8 1.8v1.4M8 12.8v1.4M1.8 8h1.4M12.8 8h1.4M3.6 3.6l1 1M11.4 11.4l1 1M12.4 3.6l-1 1M4.6 11.4l-1 1" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};

fn rail_button(
    glyph: &'static Icon,
    label: &str,
    active: bool,
    dot: Option<rune::Color>,
    k: &Kit,
    on_press: impl Fn(&mut Workspace) + 'static,
) -> El {
    let fg = if active {
        k.c.text_base
    } else {
        k.c.icon_muted
    };
    let bg = if active {
        k.c.hover
    } else {
        rune::Color::TRANSPARENT
    };
    k.interactive(
        row()
            .size(30.0, 30.0)
            .center()
            .radius(7.0)
            .fill(bg)
            .child(icon(glyph, 15.0).color(fg).a11y_hidden())
            .children(dot.map(|c| {
                el().size(6.0, 6.0)
                    .radius(3.0)
                    .fill(c)
                    .pin(None, Some(4.0), Some(4.0), None)
                    .a11y_hidden()
            })),
    )
    .role("button")
    .label(label)
    .help(label)
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
    .on_press(on_press)
}

pub(crate) fn view(s: &Workspace, k: &Kit, titlebar_inset: f32) -> Option<El> {
    let l = s.live.as_ref()?;
    let screen = l.panels.screen;
    let settings_open = l.panels.overlay() == Some(Screen::Settings);
    let waiting = l.app.waiting_session_count();
    let top_pad = titlebar_inset.max(10.0) + 6.0;
    let can_back = l.panels.history.can_go_back();
    let can_forward = l.panels.history.can_go_forward();
    let rail = col()
        .key("activity-rail")
        .role("navigation")
        .label("Workspace navigation")
        .w(43.0)
        .h_full()
        .pt(top_pad)
        .pb(10.0)
        .px(6.5)
        .gap(6.0)
        .fill(k.c.bg_deep)
        .child(
            rail_button(&BACK_ICON, "Back", false, None, k, |s| {
                if let Some(idx) = live_mut(s).panels.history.step_back() {
                    crate::live::select_session(s, idx);
                }
            })
            .disabled(!can_back)
            .opacity(if can_back { 1.0 } else { 0.35 })
            .key("rail-back"),
        )
        .child(
            rail_button(&FORWARD_ICON, "Forward", false, None, k, |s| {
                if let Some(idx) = live_mut(s).panels.history.step_forward() {
                    crate::live::select_session(s, idx);
                }
            })
            .disabled(!can_forward)
            .opacity(if can_forward { 1.0 } else { 0.35 })
            .key("rail-forward"),
        )
        .child(
            rail_button(
                &HOME_ICON,
                "Home",
                screen == Screen::Home && !settings_open,
                None,
                k,
                |s| {
                    let l = live_mut(s);
                    l.panels.clear_routes();
                    l.panels.screen = Screen::Home;
                },
            )
            .key("rail-home"),
        )
        .child(
            rail_button(
                &OVERVIEW_ICON,
                "Overview",
                screen == Screen::Overview && !settings_open,
                (waiting > 0).then_some(k.c.warning.fg),
                k,
                crate::overview::open_from_nav,
            )
            .key("rail-overview"),
        )
        .child(
            rail_button(&PLUS, "New session", false, None, k, |s| {
                crate::live::new_general_session(s);
            })
            .key("rail-new-session"),
        )
        .child(el().grow(1.0))
        .child(
            rail_button(&SETTINGS_ICON, "Settings", settings_open, None, k, |s| {
                crate::settings::open(live_mut(s))
            })
            .key("rail-settings"),
        );
    Some(
        row()
            .w(44.0)
            .h_full()
            .child(rail)
            .child(el().w(1.0).h_full().fill(k.c.border_weak).a11y_hidden()),
    )
}

use crate::{Workspace, live::live_mut, panels::Screen, ui};
use caelum_core::application::{Provider, Scope};
use rune::{Color, El, Icon, col, el, icon, row, text};
use rune_kit::Kit;

pub(super) const WIDTH: f32 = 44.0;
const RAIL_WIDTH: f32 = 43.0;

/// The activity rail shares the window's outer width with the titlebar, so callers compare
/// the whole window, not the shell pane inside it.
pub(crate) fn visible(window_width: f32) -> bool {
    window_width >= 1040.0
}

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
    label: impl Into<String>,
    active: bool,
    dot: Option<Color>,
    glyph_size: f32,
    k: &Kit,
    on_press: impl Fn(&mut Workspace) + 'static,
) -> El {
    let fg = if active {
        k.c.text_base
    } else {
        k.c.icon_muted
    };
    let bg = if active {
        ui::tonal_fill(k)
    } else {
        Color::TRANSPARENT
    };
    let label = label.into();
    k.interactive(
        row()
            .size(30.0, 30.0)
            .center()
            .radius(6.0)
            .fill(bg)
            .hover_group()
            .child(
                icon(glyph, glyph_size)
                    .color(fg)
                    .group_color(k.c.icon_base)
                    .a11y_hidden(),
            )
            .children(dot.map(|c| {
                el().size(6.0, 6.0)
                    .radius(3.0)
                    .fill(c)
                    .pin(None, Some(4.0), Some(4.0), None)
                    .a11y_hidden()
            })),
    )
    .role("button")
    .label(label.clone())
    .help(label)
    .focusable(true)
    .focus_selected(active)
    .focus_ring(1.5, 0.0, k.c.border_focus)
    .on_press(on_press)
}

pub(crate) fn compact(l: &crate::live::Live, k: &Kit) -> El {
    let home = l.panels.screen == Screen::Home;
    let overview = matches!(l.panels.screen, Screen::Overview | Screen::Stats);
    let destination = |glyph, name: &'static str, active, open: fn(&mut Workspace)| {
        rail_button(glyph, name, active, None, 14.0, k, move |s| {
            open(s);
            s.finish_sidebar_navigation();
        })
        .w_fit()
        .px(9.0)
        .gap(6.0)
        .child(
            text(name)
                .font(k.ty.ui_medium)
                .color(if active {
                    k.c.text_base
                } else {
                    k.c.text_muted
                })
                .group_color(k.c.text_base),
        )
    };
    row()
        .key("compact-navigation")
        .role("navigation")
        .label("Workspace navigation")
        .focus_group()
        .w_full()
        .h(36.0)
        .gap(2.0)
        .center_y()
        .child(destination(&HOME_ICON, "Home", home, crate::home::open).key("nav-home"))
        .child(
            destination(
                &OVERVIEW_ICON,
                "Overview",
                overview,
                crate::overview::open_from_nav,
            )
            .children((l.app.waiting_session_count() > 0).then(|| {
                el().size(6.0, 6.0)
                    .radius(3.0)
                    .fill(k.c.warning.fg)
                    .a11y_hidden()
            }))
            .key("nav-overview"),
        )
        .child(el().grow(1.0))
        .child(
            rail_button(&SETTINGS_ICON, "Settings", false, None, 14.0, k, |s| {
                crate::settings::open(live_mut(s))
            })
            .key("nav-settings"),
        )
}

fn provider_status(
    l: &crate::live::Live,
    k: &Kit,
) -> (Provider, Option<Scope>, &'static str, Color) {
    let (project, provider) = match l.panels.screen {
        Screen::Home => (l.app.home.draft.project.clone(), l.app.home_provider()),
        Screen::Remote => {
            let project = l
                .app
                .remote
                .saved
                .selected
                .as_deref()
                .map(caelum_core::remote::native::project_key);
            let provider = l.app.default_provider_for(project.as_deref());
            (project, provider)
        }
        _ => match crate::split::composer_target(l).and_then(|i| l.app.sessions.get(i)) {
            Some(session) => (
                (!session.unbound).then(|| session.scope.project.clone()),
                session.scope.provider,
            ),
            None => (
                l.app.active_project.clone(),
                l.app.default_provider_for(l.app.active_project.as_deref()),
            ),
        },
    };
    let scope = project.map(|project| Scope { project, provider });
    let (label, ink) = if let Some(scope) = &scope {
        if l.app.notices.contains_key(scope) {
            ("Unavailable", k.c.danger.fg)
        } else if l.app.choices.contains_key(scope) {
            ("Available", k.c.success.fg)
        } else {
            ("Not connected", k.c.text_faint)
        }
    } else {
        ("Not connected", k.c.text_faint)
    };
    (provider, scope, label, ink)
}

pub(super) fn destinations(l: &crate::live::Live, k: &Kit) -> [El; 2] {
    let screen = l.panels.screen;
    [
        rail_button(
            &HOME_ICON,
            "Home",
            screen == Screen::Home,
            None,
            15.0,
            k,
            crate::home::open,
        )
        .key("nav-home"),
        rail_button(
            &OVERVIEW_ICON,
            "Overview",
            screen == Screen::Stats
                || (screen == Screen::Overview
                    && l.overview.tab != crate::overview::Tab::PullRequests),
            (l.app.waiting_session_count() > 0).then_some(k.c.warning.fg),
            15.0,
            k,
            |s| {
                crate::overview::open_from_nav(s);
                live_mut(s).overview.tab = crate::overview::Tab::Sessions;
            },
        )
        .key("nav-overview"),
    ]
}

pub(crate) fn view(s: &Workspace, k: &Kit) -> Option<El> {
    let l = s.live.as_ref()?;
    let screen = l.panels.screen;
    let (provider, scope, status, status_ink) = provider_status(l, k);
    let glyph = ui::provider_glyph(provider);
    let settings_project = scope.as_ref().map(|scope| scope.project.clone());
    let rail = col()
        .key("activity-rail")
        .role("navigation")
        .label("Workspace navigation")
        .w(RAIL_WIDTH)
        .h_full()
        .pt(4.0)
        .pb(10.0)
        .px(6.5)
        .gap(6.0)
        .fill(k.c.bg_deep)
        .children(destinations(l, k))
        .child(
            rail_button(
                &ui::PULL_REQUEST,
                "Pull requests",
                screen == Screen::Review
                    || (screen == Screen::Overview
                        && l.overview.tab == crate::overview::Tab::PullRequests),
                None,
                15.0,
                k,
                |s| {
                    crate::overview::open_from_nav(s);
                    let l = live_mut(s);
                    l.overview.tab = crate::overview::Tab::PullRequests;
                    l.overview.search.focused = false;
                },
            )
            .key("rail-pull-requests"),
        )
        .child(el().grow(1.0))
        .child(
            rail_button(
                glyph,
                format!("{} · {status}", provider.name()),
                false,
                Some(status_ink),
                14.0,
                k,
                move |s| {
                    crate::settings::open(live_mut(s));
                    let l = live_mut(s);
                    l.panels.settings_page = crate::settings::Page::Providers;
                    l.panels.settings_provider = provider;
                    l.panels.settings_project = settings_project.clone();
                },
            )
            .key("rail-provider"),
        )
        .child(
            rail_button(&SETTINGS_ICON, "Settings", false, None, 15.0, k, |s| {
                crate::settings::open(live_mut(s))
            })
            .key("rail-settings"),
        );
    Some(
        row()
            .w(WIDTH)
            .h_full()
            .pt(ui::TITLEBAR_HEIGHT)
            .child(rail)
            .child(
                el().key("activity-rail-divider")
                    .w(1.0)
                    .h_full()
                    .fill(k.c.border_weak)
                    .a11y_hidden(),
            ),
    )
}

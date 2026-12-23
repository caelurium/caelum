use crate::{Workspace, live::live_mut, panels::Screen, ui};
use caelum_core::application::{Provider, Scope};
use rune::{Color, El, Icon, icon, row, text};
use rune_kit::Kit;

pub(crate) const CHAT_ICON: Icon = Icon {
    name: "rail-chats",
    view: 16.0,
    body: r#"<path d="M5 2.5h6a3 3 0 0 1 3 3v4a3 3 0 0 1-3 3H7l-4 2v-3A3 3 0 0 1 2 9.3V5.5a3 3 0 0 1 3-3Z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>"#,
};

const HOME_ICON: Icon = Icon {
    name: "rail-home",
    view: 16.0,
    body: r#"<path d="M2.5 7.2 8 2.5l5.5 4.7v6.3a.8.8 0 0 1-.8.8H9.8v-4H6.2v4H3.3a.8.8 0 0 1-.8-.8V7.2Z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>"#,
};

pub(crate) const OVERVIEW_ICON: Icon = Icon {
    name: "rail-overview",
    view: 16.0,
    body: r#"<rect x="2.2" y="2.2" width="4.8" height="4.8" rx="1.1" fill="none" stroke="currentColor" stroke-width="1.4"/><rect x="9" y="2.2" width="4.8" height="4.8" rx="1.1" fill="none" stroke="currentColor" stroke-width="1.4"/><rect x="2.2" y="9" width="4.8" height="4.8" rx="1.1" fill="none" stroke="currentColor" stroke-width="1.4"/><rect x="9" y="9" width="4.8" height="4.8" rx="1.1" fill="none" stroke="currentColor" stroke-width="1.4"/>"#,
};

fn button(
    label: impl Into<String>,
    active: bool,
    k: &Kit,
    on_press: impl Fn(&mut Workspace, &mut rune::Tx) + 'static,
) -> El {
    let label = label.into();
    let face = row()
        .h(30.)
        .center()
        .radius(8.)
        .fill(if active {
            ui::tonal_fill(k)
        } else {
            Color::TRANSPARENT
        })
        .hover_group();
    k.interactive(face)
        .role("button")
        .label(label.clone())
        .help(label)
        .hover_motion(k.motion.control, k.motion.control)
        .focusable(true)
        .focus_selected(active)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(on_press)
}

fn icon_button(
    glyph: &'static Icon,
    label: impl Into<String>,
    active: bool,
    dot: Option<Color>,
    k: &Kit,
    on_press: impl Fn(&mut Workspace, &mut rune::Tx) + 'static,
) -> El {
    // Anchor attention to the glyph even when the sidebar buttons grow.
    let face = row()
        .size(30., 30.)
        .center()
        .child(
            icon(glyph, 15.)
                .color(if active {
                    k.c.icon_base
                } else {
                    k.c.icon_muted
                })
                .group_color(k.c.icon_base)
                .a11y_hidden(),
        )
        .children(dot.map(|c| ui::status_dot(c).pin(None, Some(2.), Some(2.), None)));
    button(label, active, k, on_press).w(30.).child(face)
}

fn provider_status(
    l: &crate::live::Live,
    k: &Kit,
) -> (Provider, Option<Scope>, &'static str, Color) {
    let (project, provider) = match l.panels.screen {
        Screen::Home => (l.app.home.draft.project.clone(), l.app.home_provider()),
        Screen::Conversation if l.managed_thread() => {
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

pub(super) fn titlebar(l: &crate::live::Live, k: &Kit) -> [El; 2] {
    let screen = l.panels.screen;
    let waiting = l.app.waiting_session_count() > 0;
    [
        icon_button(
            &HOME_ICON,
            "Home",
            screen == Screen::Home,
            None,
            k,
            |s, _| {
                crate::home::open(s);
                s.compact_sidebar.end_peek();
            },
        )
        .key("nav-home"),
        icon_button(
            &OVERVIEW_ICON,
            "Overview",
            screen == Screen::Stats
                || (crate::overview::active(l)
                    && l.overview.tab != crate::overview::Tab::PullRequests),
            waiting.then_some(k.c.warning.fg),
            k,
            |s, tx| {
                crate::overview::open_from_nav(s, crate::overview::Tab::Sessions, tx);
                s.compact_sidebar.end_peek();
            },
        )
        .help(ui::shortcut("Overview · ⌘J"))
        .description(if waiting { "Sessions waiting" } else { "" })
        .key("nav-overview"),
    ]
}

pub(crate) fn conversation_active(l: &crate::live::Live) -> bool {
    l.panels.screen == Screen::Conversation && !crate::overview::active(l) && !l.review_visible()
}

pub(crate) fn sidebar(l: &crate::live::Live, k: &Kit) -> El {
    let [home, overview] = titlebar(l, k);
    let pull_requests = icon_button(
        &ui::PULL_REQUEST,
        "Pull requests",
        (l.review_visible()
            && (l.panels.screen == Screen::Review
                || l.split.active == crate::split::ActivePane::Secondary))
            || (crate::overview::active(l) && l.overview.tab == crate::overview::Tab::PullRequests),
        None,
        k,
        |s, tx| {
            crate::overview::open_from_nav(s, crate::overview::Tab::PullRequests, tx);
            s.compact_sidebar.end_peek();
        },
    )
    .key("nav-pull-requests");
    let attention = crate::automations::attention_count(l) > 0;
    let automations = icon_button(
        &crate::automations::SCHEDULE,
        "Automations",
        l.panels.screen == Screen::Automations,
        attention.then_some(k.c.warning.fg),
        k,
        |s, _| {
            crate::automations::open_active(s);
            s.compact_sidebar.end_peek();
        },
    )
    .description(if attention { "Runs need attention" } else { "" })
    .key("nav-automations");
    row()
        .key("sidebar-navigation")
        .role("navigation")
        .label("Workspace navigation")
        .focus_group()
        .w_full()
        .h(32.)
        .center_y()
        .gap(4.)
        .children([home, overview, pull_requests, automations].map(|item| item.grow(1.)))
}

pub(crate) fn footer(l: &crate::live::Live, k: &Kit) -> El {
    let (provider, scope, status, status_ink) = provider_status(l, k);
    let settings_project = scope.map(|scope| scope.project);
    row()
        .w_full()
        .center_y()
        .gap(4.0)
        .py(8.0)
        .child(
            button("Settings", false, k, |s, _| {
                crate::settings::open(live_mut(s))
            })
            .key("nav-settings")
            .w(0.)
            .grow(1.)
            .px(8.)
            .gap(7.)
            .child(
                icon(&ui::SETTINGS, 14.)
                    .color(k.c.icon_muted)
                    .group_color(k.c.icon_base)
                    .a11y_hidden(),
            )
            .child(
                text("Settings")
                    .font(k.ty.ui_medium)
                    .color(k.c.text_muted)
                    .group_color(k.c.text_base)
                    .min_w(0.)
                    .grow(1.)
                    .truncate(),
            ),
        )
        .child(
            icon_button(
                ui::provider_glyph(provider),
                format!("{} · {status}", provider.name()),
                false,
                Some(status_ink),
                k,
                move |s, _| {
                    crate::settings::open(live_mut(s));
                    let l = live_mut(s);
                    l.panels.settings_page = crate::settings::Page::Providers;
                    l.panels.settings_provider = provider;
                    l.panels.settings_project = settings_project.clone();
                },
            )
            .key("nav-provider"),
        )
}

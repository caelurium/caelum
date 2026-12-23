use crate::{Workspace, live::live_mut, panels::Screen, ui};
use caelum_core::application::{Provider, Scope};
use rune::{Color, El, Icon, Key, KeyEvent, Tx, col, icon, row, text};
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

#[derive(Clone, Copy)]
enum Style {
    Icon,
    Labelled,
    Text,
}

fn button(
    glyph: &'static Icon,
    label: impl Into<String>,
    active: bool,
    dot: Option<Color>,
    style: Style,
    k: &Kit,
    on_press: impl Fn(&mut Workspace, &mut Tx) + 'static,
) -> El {
    let label = label.into();
    let face = row()
        .h(30.)
        .center()
        .radius(8.)
        .fill(if active {
            k.alpha(k.c.text_accent, if k.dark { 0.13 } else { 0.10 })
        } else {
            Color::TRANSPARENT
        })
        .hover_group();
    let glyph = |size| {
        let icon = icon(glyph, size).a11y_hidden();
        if active {
            icon.color(k.c.icon_accent)
        } else {
            icon.color(k.c.icon_muted).group_color(k.c.icon_base)
        }
    };
    let name = |mut font: rune::TextStyle| {
        if active {
            font.weight = 600.;
        }
        text(&label)
            .font(font)
            .color(if active {
                k.c.text_base
            } else {
                k.c.text_muted
            })
            .group_color(k.c.text_base)
            .min_w(0.)
            .truncate()
    };
    let face = match style {
        Style::Icon => face
            .w(30.)
            .child(glyph(15.))
            .children(dot.map(|c| ui::status_dot(c).pin(None, Some(2.), Some(2.), None))),
        Style::Labelled => face
            .w_full()
            .px(8.)
            .gap(7.)
            .child(glyph(14.))
            .child(name(k.ty.ui_medium).grow(1.))
            .children(dot.map(ui::status_dot)),
        Style::Text => face
            .w_full()
            .px(6.)
            .gap(4.)
            .child(name(k.ty.small_medium).shrink())
            .children(dot.map(ui::status_dot)),
    };
    k.interactive(face)
        .children((active && !matches!(style, Style::Icon)).then(|| {
            rune::el()
                .pin(Some(0.), Some(7.), None, Some(7.))
                .w(3.)
                .radius(1.5)
                .fill(k.c.border_active)
                .a11y_hidden()
        }))
        .role("button")
        .label(label.clone())
        .help(label)
        .hover_motion(k.motion.control, k.motion.control)
        .focusable(true)
        .focus_selected(active)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(on_press)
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
    destinations(l, k, Style::Icon)
}

fn destinations(l: &crate::live::Live, k: &Kit, style: Style) -> [El; 2] {
    let screen = l.panels.screen;
    let waiting = matches!(style, Style::Icon) && l.app.waiting_session_count() > 0;
    [
        button(
            &HOME_ICON,
            "Home",
            screen == Screen::Home,
            None,
            style,
            k,
            |s, _| {
                crate::home::open(s);
                s.compact_sidebar.end_peek();
            },
        )
        .key("nav-home"),
        button(
            &OVERVIEW_ICON,
            "Overview",
            screen == Screen::Stats
                || (crate::overview::active(l)
                    && l.overview.tab != crate::overview::Tab::PullRequests),
            waiting.then_some(k.c.warning.fg),
            style,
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

// Rune handles horizontal traversal within the focus group. Move by a full
// row for vertical arrows when the short sidebar pairs destinations.
fn paired_key(_: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    const ITEMS: [&str; 6] = [
        "nav-home",
        "nav-overview",
        "nav-pull-requests",
        "nav-automations",
        "nav-chats",
        "nav-projects",
    ];
    if ev.mods != Default::default() {
        return false;
    }
    let step = match ev.key {
        Key::Up => ITEMS.len() - 2,
        Key::Down => 2,
        _ => return false,
    };
    let Some(i) = ITEMS.iter().position(|&key| tx.focused() == Some(key)) else {
        return false;
    };
    tx.focus(ITEMS[(i + step) % ITEMS.len()], true);
    true
}

pub(crate) fn conversation_active(l: &crate::live::Live) -> bool {
    l.panels.screen == Screen::Conversation && !crate::overview::active(l) && !l.review_visible()
}

pub(crate) fn sidebar(l: &crate::live::Live, k: &Kit) -> El {
    let chats = l.showing_chats();
    let conversation = conversation_active(l);
    let (chat_requests, project_requests) = l.app.waiting_by_section();
    // Leave room for two project rows and a docked approval without moving
    // navigation when a request arrives or the sidebar is peeking.
    let (short, narrow) =
        rune::memo::window_layout_with("sidebar-threads", |[_, _, w, h]| (h < 640., w < 280.))
            .unwrap_or_default();
    let style = if short && narrow {
        Style::Text
    } else {
        Style::Labelled
    };
    let pull_requests = button(
        &ui::PULL_REQUEST,
        "Pull requests",
        (l.review_visible()
            && (l.panels.screen == Screen::Review
                || l.split.active == crate::split::ActivePane::Secondary))
            || (crate::overview::active(l) && l.overview.tab == crate::overview::Tab::PullRequests),
        None,
        style,
        k,
        |s, tx| {
            crate::overview::open_from_nav(s, crate::overview::Tab::PullRequests, tx);
            s.compact_sidebar.end_peek();
        },
    )
    .key("nav-pull-requests");
    let attention = crate::automations::attention_count(l) > 0;
    let automations = button(
        &crate::automations::SCHEDULE,
        "Automations",
        l.panels.screen == Screen::Automations,
        attention.then_some(k.c.warning.fg),
        style,
        k,
        |s, _| {
            crate::automations::open_active(s);
            s.compact_sidebar.end_peek();
        },
    )
    .description(if attention { "Runs need attention" } else { "" })
    .key("nav-automations");
    let nav = col()
        .key("sidebar-navigation")
        .role("navigation")
        .label("Workspace navigation")
        .focus_group()
        .w_full()
        .gap(2.);
    let nav = if short {
        nav.equal_columns(2).on_key(paired_key)
    } else {
        nav
    };
    nav.children(destinations(l, k, style))
        .child(pull_requests)
        .child(automations)
        .children(
            [
                ("nav-chats", "Chats", &CHAT_ICON, true, chat_requests),
                (
                    "nav-projects",
                    "Projects",
                    &ui::FOLDER,
                    false,
                    project_requests,
                ),
            ]
            .map(|(key, name, glyph, is_chat, waiting)| {
                let attention = waiting > 0 && chats != is_chat;
                button(
                    glyph,
                    name,
                    conversation && chats == is_chat,
                    attention.then_some(k.c.warning.fg),
                    style,
                    k,
                    move |s, tx| crate::live::open_section(s, is_chat, tx),
                )
                .description(if attention { "Sessions waiting" } else { "" })
                .key(key)
            }),
        )
}

pub(crate) fn footer(l: &crate::live::Live, k: &Kit) -> El {
    let (provider, scope, status, status_ink) = provider_status(l, k);
    let settings_project = scope.map(|scope| scope.project);
    row()
        .w_full()
        .center_y()
        .gap(4.0)
        .py(6.0)
        .child(
            button(
                &ui::SETTINGS,
                "Settings",
                false,
                None,
                Style::Labelled,
                k,
                |s, _| crate::settings::open(live_mut(s)),
            )
            .key("nav-settings")
            .w(0.)
            .grow(1.),
        )
        .child(
            button(
                ui::provider_glyph(provider),
                format!("{} · {status}", provider.name()),
                false,
                Some(status_ink),
                Style::Icon,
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

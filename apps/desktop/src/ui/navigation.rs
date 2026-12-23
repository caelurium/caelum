use crate::{Workspace, live::live_mut, panels::Screen, ui};
use caelum_core::application::Scope;
use rune::{Color, El, Icon, Tx, col, icon, row, text};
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
    let active_ink = match style {
        Style::Icon => k.c.text_accent,
        Style::Labelled => k.c.text_base,
    };
    let face = row()
        .h(30.)
        .center()
        .radius(8.)
        .fill(if active {
            k.alpha(active_ink, if k.dark { 0.13 } else { 0.10 })
        } else {
            Color::TRANSPARENT
        })
        .hover_group();
    let glyph = |size| {
        let icon = icon(glyph, size).a11y_hidden();
        if active {
            icon.color(active_ink)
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
    };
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

fn unavailable_provider(l: &crate::live::Live) -> Option<Scope> {
    if l.app.notices.is_empty() {
        return None;
    }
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
    let scope = Scope {
        project: project?,
        provider,
    };
    l.app.notices.contains_key(&scope).then_some(scope)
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
            screen == Screen::Stats || crate::overview::active(l) || l.review_visible(),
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

pub(crate) fn conversation_active(l: &crate::live::Live) -> bool {
    l.panels.screen == Screen::Conversation && !crate::overview::active(l) && !l.review_visible()
}

pub(crate) fn sidebar(l: &crate::live::Live, k: &Kit) -> El {
    let chats = l.showing_chats();
    let conversation = conversation_active(l);
    let (chat_requests, project_requests) = l.app.waiting_by_section();
    let style = Style::Labelled;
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
    col()
        .key("sidebar-navigation")
        .role("navigation")
        .label("Workspace navigation")
        .focus_group()
        .w_full()
        .children(destinations(l, k, style))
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

pub(crate) fn footer(s: &Workspace, k: &Kit) -> El {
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
        .children(unavailable_provider(crate::live::live(s)).map(|scope| {
            let label = format!("{} unavailable", scope.provider.name());
            let compact = s.sidebar.width() < 272.;
            ui::inline_action(
                row()
                    .h(30.)
                    .center_y()
                    .pr(6.)
                    .gap(6.)
                    .children((!compact).then(|| ui::status_dot(k.c.danger.fg)))
                    .child(
                        text(if compact { "Provider error" } else { &label })
                            .font(k.ty.small)
                            .color(if compact {
                                k.c.danger.fg
                            } else {
                                k.c.text_muted
                            })
                            .group_color(k.c.text_base),
                    ),
                k,
            )
            .key("nav-provider")
            .help(format!("{label} · Settings → Providers"))
            .label(label)
            .on_press(move |s: &mut Workspace| {
                let l = live_mut(s);
                crate::settings::open(l);
                l.panels.settings_page = crate::settings::Page::Providers;
                l.panels.settings_provider = scope.provider;
                l.panels.settings_project = Some(scope.project.clone());
            })
        }))
}

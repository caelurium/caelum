use crate::{
    Workspace,
    live::{Live, live_mut},
    overview::{self, Tab},
    panels::Screen,
    settings, ui,
};
use caelum_core::application::Scope;
use rune::{Color, El, Icon, Tx, icon, row};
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
    glyph: &'static Icon,
    label: &str,
    active: bool,
    dot: Option<Color>,
    k: &Kit,
    on_press: impl Fn(&mut Workspace, &mut Tx) + 'static,
) -> El {
    let glyph = icon(glyph, 14.).a11y_hidden();
    let glyph = if active {
        glyph.color(k.c.text_accent)
    } else {
        glyph.color(k.c.icon_muted).group_color(k.c.icon_base)
    };
    let face = row()
        .size(28., 28.)
        .center()
        .radius(6.)
        .fill(if active {
            k.alpha(k.c.text_accent, if k.dark { 0.13 } else { 0.10 })
        } else {
            Color::TRANSPARENT
        })
        .hover_group()
        .child(glyph)
        .children(dot.map(|c| ui::status_dot(c).pin(None, Some(2.), Some(2.), None)));
    k.interactive(face)
        .role("button")
        .label(label)
        .help(label)
        .hover_motion(k.motion.control, k.motion.control)
        .focusable(true)
        .focus_selected(active)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(on_press)
}

fn unavailable_provider(l: &Live) -> Option<Scope> {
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

fn settings_button(l: &Live, k: &Kit) -> El {
    let provider = unavailable_provider(l);
    let (dot, help) = if let Some(scope) = &provider {
        (
            Some(k.c.danger.fg),
            format!(
                "{} unavailable · Settings → Providers",
                scope.provider.name()
            ),
        )
    } else if crate::automations::attention_count(l) > 0 {
        (
            Some(k.c.warning.fg),
            "Automations need attention · Settings".into(),
        )
    } else {
        (None, ui::shortcut("Settings · ⌘,").into_owned())
    };
    button(&ui::SETTINGS, "Settings", false, dot, k, move |s, _| {
        s.compact_sidebar.end_peek();
        let l = live_mut(s);
        if let Some(scope) = &provider {
            settings::open_to(l, settings::Page::Providers);
            l.panels.settings_provider = scope.provider;
            l.panels.settings_project = Some(scope.project.clone());
        } else {
            settings::open(l);
        }
    })
    .key("nav-settings")
    .help(help)
}

fn active_tab(l: &Live) -> Option<Tab> {
    if l.panels.route_screen() == Some(Screen::Stats) || l.panels.screen == Screen::Stats {
        Some(Tab::Activity)
    } else if overview::active(l) {
        Some(l.overview.tab)
    } else if l.review_visible() {
        Some(Tab::PullRequests)
    } else {
        None
    }
}

fn home_button(l: &Live, k: &Kit) -> El {
    let home = l.panels.screen == Screen::Home && l.panels.route_screen() != Some(Screen::Stats);
    button(&HOME_ICON, "Home", home, None, k, |s, _| {
        crate::home::open(s);
        s.compact_sidebar.end_peek();
    })
    .key("nav-home")
}

fn overview_button(active: bool, waiting: bool, k: &Kit) -> El {
    button(
        &OVERVIEW_ICON,
        "Overview",
        active,
        waiting.then_some(k.c.warning.fg),
        k,
        |s, tx| overview::open_from_nav(s, Tab::Sessions, tx),
    )
    .help(ui::shortcut("Overview · ⌘J"))
    .description(if waiting { "Sessions waiting" } else { "" })
    .key("nav-overview")
}

pub(super) fn titlebar(l: &Live, k: &Kit) -> [El; 2] {
    [
        home_button(l, k),
        overview_button(
            active_tab(l).is_some(),
            l.app.waiting_session_count() > 0,
            k,
        ),
    ]
}

pub(crate) fn conversation_active(l: &Live) -> bool {
    l.panels.screen == Screen::Conversation && !overview::active(l) && !l.review_visible()
}

pub(crate) fn footer(l: &Live, k: &Kit) -> El {
    let tab = active_tab(l);
    let chats = l.showing_chats();
    let (chat_requests, project_requests) = l.app.waiting_by_section();
    let waiting = if chats {
        project_requests > 0
    } else {
        chat_requests > 0
    };
    row()
        .key("sidebar-navigation")
        .role("navigation")
        .label("Workspace navigation")
        .focus_group()
        // Borrow half the list gutter on each side at the 200pt dock minimum.
        .self_stretch()
        .mx(-6.)
        .center()
        .gap(4.)
        .py(6.)
        .child(settings_button(l, k))
        .child(home_button(l, k))
        .child(overview_button(
            matches!(tab, Some(Tab::Sessions | Tab::Worktrees)),
            chat_requests + project_requests > 0,
            k,
        ))
        .child(
            button(
                &ui::PULL_REQUEST,
                "Pull requests",
                tab == Some(Tab::PullRequests),
                None,
                k,
                |s, tx| overview::open_from_nav(s, Tab::PullRequests, tx),
            )
            .key("nav-pull-requests"),
        )
        .child(
            button(
                &ui::ACTIVITY,
                "Usage",
                tab == Some(Tab::Activity),
                None,
                k,
                |s, tx| overview::open_from_nav(s, Tab::Activity, tx),
            )
            .help("Activity & usage")
            .key("nav-usage"),
        )
        .child(
            button(
                &CHAT_ICON,
                "Chats",
                chats,
                waiting.then_some(k.c.warning.fg),
                k,
                move |s, tx| crate::live::open_section(s, !chats, tx),
            )
            .key("nav-chats")
            .help(if chats { "Switch to projects" } else { "Chats" })
            .description(if waiting { "Sessions waiting" } else { "" }),
        )
}

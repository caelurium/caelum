use crate::{
    Workspace,
    live::{Live, live_mut},
    overview::{self, Tab},
    panels::{self, Screen},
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

fn back_button(k: &Kit, back: fn(&mut Workspace, &mut Tx)) -> El {
    button(&ui::BACK, "Back", true, None, k, move |s, tx| {
        s.compact_sidebar.end_peek();
        back(s, tx);
    })
}

fn settings_button(l: &Live, k: &Kit) -> El {
    if l.panels.route_screen() == Some(Screen::Settings) {
        return back_button(k, panels::back);
    }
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
    .help(help)
}

fn home_button(l: &Live, k: &Kit) -> El {
    let home = l.panels.screen == Screen::Home && l.panels.route_screen().is_none();
    if home && (l.app.selected_feed_session().is_some() || l.panels.history.can_go_back()) {
        back_button(k, crate::home::back)
    } else {
        button(&HOME_ICON, "Home", home, None, k, |s, _| {
            s.compact_sidebar.end_peek();
            live_mut(s).panels.clear_routes();
            crate::home::open(s);
        })
    }
    .key("nav-home")
}

fn pull_requests_button(l: &Live, k: &Kit) -> El {
    let workspace = l.panels.route_screen().is_none();
    if workspace && l.panels.screen == Screen::Review {
        let target = if l.review_in_split() {
            "split"
        } else if l.review_covers_overview() {
            l.overview.title()
        } else if l.panels.review_return == Screen::Home {
            "Home"
        } else {
            "session"
        };
        back_button(k, panels::back_from_review).description(format!("Back to {target}"))
    } else if workspace && l.review_visible() {
        back_button(k, crate::split::close)
    } else if workspace && overview::active(l) && l.overview.tab == Tab::PullRequests {
        back_button(k, overview::close)
    } else {
        button(
            &ui::PULL_REQUEST,
            "Pull requests",
            false,
            None,
            k,
            overview::open_pull_requests,
        )
    }
    .key("nav-pull-requests")
}

fn usage_button(l: &Live, k: &Kit) -> El {
    if l.panels.route_screen() == Some(Screen::Stats) {
        back_button(k, panels::back)
    } else {
        button(&ui::ACTIVITY, "Usage", false, None, k, |s, _| {
            crate::commands::open_stats(s)
        })
    }
}

pub(super) fn titlebar(l: &Live, k: &Kit) -> [El; 2] {
    [home_button(l, k), pull_requests_button(l, k)]
}

pub(crate) fn conversation_active(l: &Live) -> bool {
    l.panels.screen == Screen::Conversation && !overview::active(l) && !l.review_visible()
}

pub(crate) fn footer(l: &Live, k: &Kit) -> El {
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
        // Anchor to the same gutter in the workspace and the narrower Settings pane.
        .self_stretch()
        .center_y()
        .gap(4.)
        .py(6.)
        .child(home_button(l, k))
        .child(pull_requests_button(l, k))
        .child(usage_button(l, k).key("nav-usage"))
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
        .child(settings_button(l, k).key("nav-settings"))
}

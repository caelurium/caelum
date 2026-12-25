//! Fit workspace panes without changing the user's saved dock settings.
use rune::{Color, El, col, row};
use rune_kit::{
    Kit,
    shell::{self, PaneState},
};

use crate::{Workspace, panels, split};

pub(crate) const GUTTER: f32 = 8.;

/// Fade once at the mode boundary. Conversation keeps the same key across threads.
pub(crate) fn mode(body: El, reduced: bool) -> El {
    if reduced {
        // An instant parent alone would leave each newly mounted child fading in.
        body.transition(rune::Transition::none())
            .instant_entrances()
    } else {
        body.transition(rune::Transition::opacity())
            .transition_motion(
                rune::Curve::tween(0.14, rune::Easing::EASE_OUT),
                rune::Curve::tween(0.12, rune::Easing::EASE_OUT),
            )
    }
}

/// SplitView owns pane geometry and motion. Leave its flat slots clear so the
/// same surface can cast a shadow in the main slot, either dock, and Settings.
pub(crate) fn shell_kit(k: &Kit) -> Kit {
    let mut shell = k.clone();
    shell.c.bg_base = Color::TRANSPARENT;
    shell.c.border_muted = Color::TRANSPARENT;
    shell.c.bg_deep = Color::TRANSPARENT;
    shell
}

pub(crate) fn canvas(k: &Kit, body: El) -> El {
    let frame = col()
        .w_full()
        .h_full()
        .min_w(0.)
        .min_h(0.)
        .radius(k.radius.lg)
        .continuous_corners()
        .fill(k.c.surface_base)
        .border(1., k.c.border_weak)
        .padding(1.)
        .child(
            col()
                .w_full()
                .h_full()
                .clip_rounded(k.radius.lg - 1.)
                .continuous_corners()
                .child(body.grow(1.).min_h(0.)),
        );
    if k.dark {
        frame
    } else {
        frame.shadow(1., 5., k.dark_a(0.06))
    }
}

pub(crate) fn inspector(k: &Kit, body: El) -> El {
    col()
        .px(GUTTER)
        .pb(GUTTER)
        .child(canvas(k, body).key("inspector-surface"))
}

pub(crate) struct Layout {
    pub sidebar: PaneState,
    pub inspector: PaneState,
    pub peek_sidebar: bool,
    pub inspector_in_main: bool,
    terminal_space: Option<f32>,
}

impl crate::live::Live {
    pub(crate) fn dedicated_workspace(&self) -> bool {
        matches!(
            self.panels.screen,
            panels::Screen::Review | panels::Screen::Overview
        ) && !self.shows_split(self.window_width.get())
    }
}

impl Workspace {
    pub(crate) fn peeks_sidebar(&self) -> bool {
        self.live.as_ref().is_some_and(|l| {
            let window = l.window_width.get();
            Layout::new(self, window, l.panels.placement(window)).peek_sidebar
        })
    }

    pub(crate) fn sidebar_visible(&self) -> bool {
        if self.peeks_sidebar() {
            self.compact_sidebar.is_peeking()
        } else {
            self.sidebar.is_open()
        }
    }

    pub(crate) fn set_sidebar_visible(&mut self, visible: bool) {
        if self.peeks_sidebar() {
            if visible {
                self.compact_sidebar.peek();
            } else {
                self.compact_sidebar.end_peek();
            }
        } else {
            self.sidebar.set_open(visible);
        }
    }

    pub(crate) fn toggle_sidebar(&mut self) {
        self.set_sidebar_visible(!self.sidebar_visible());
    }
}

impl Layout {
    pub(crate) fn new(s: &Workspace, window: f32, route: Option<panels::Placement>) -> Self {
        let room = window;
        // Keep the shared footer in place when switching between workspace panes.
        let overlay_only = s.live.as_ref().is_some_and(|l| {
            (route == Some(panels::Placement::Page)
                && matches!(
                    l.panels.route_screen(),
                    Some(panels::Screen::Recorded | panels::Screen::ExpandedMedia)
                ))
                || l.panels.route_screen() == Some(panels::Screen::Worktrees)
                || (l.panels.screen == panels::Screen::Review && l.dedicated_workspace())
                || ((l.panels.route_screen() == Some(panels::Screen::Stats)
                    || (l.panels.screen == panels::Screen::Overview
                        && l.overview.tab == crate::overview::Tab::PullRequests
                        && l.dedicated_workspace()))
                    && window - s.sidebar.shown_width() < 400.)
        });
        let workspace = s.live.as_ref().filter(|_| route.is_none());
        let terminal = workspace.filter(|l| l.panels.terminal.is_open());
        // Reserve both columns before allocating space to optional docks.
        let columns = workspace.is_some_and(|l| l.shows_columns());
        let min_main = |terminal: bool| match workspace {
            None => 320.0,
            Some(_) if columns && terminal => split::COMPACT_WIDTH,
            Some(_) if columns => split::MIN_COLUMNS,
            Some(_) if terminal => 800.0,
            Some(_) => 400.0,
        };
        let mut sidebar = s.sidebar;
        let mut inspector = s.inspector;
        if let Some(place) = route {
            inspector = s.detail_inspector;
            inspector.set_open(place == panels::Placement::Detail);
            if place == panels::Placement::Page && room - sidebar.shown_width() < min_main(false) {
                sidebar.set_open(false);
            }
        }
        // Parking a dock must not move Back from the titlebar into the sidebar.
        let home_inspector = workspace.is_some_and(|l| l.home.parked_inspector.is_some());
        let needs_peek = |inspector: PaneState, terminal: bool| {
            let files = if inspector.is_open() || home_inspector {
                inspector.min_width()
            } else {
                0.
            };
            (columns || terminal || files > 0.)
                && room - sidebar.width() - files < min_main(terminal)
        };
        let peek_sidebar = overlay_only
            || workspace.is_some()
                && (needs_peek(inspector, terminal.is_some())
                    || s.parked_docks()
                        .is_some_and(|(files, term)| needs_peek(files, term)));
        if peek_sidebar {
            sidebar = s.compact_sidebar.with_width(sidebar.width());
        }
        let available = room - sidebar.shown_width() - if sidebar.is_open() { 0. } else { GUTTER };
        let min_main = min_main(terminal.is_some());
        let inspector_in_main = terminal.is_some()
            && inspector.is_open()
            && available - inspector.min_width() < min_main;
        if inspector_in_main {
            inspector.set_open(false);
        } else if inspector.is_open() {
            inspector.set_width(inspector.width().min(available - min_main));
            if sidebar.is_open() {
                sidebar.set_width(sidebar.width().min(room - inspector.width() - min_main));
            }
        }
        Self {
            sidebar,
            inspector,
            peek_sidebar,
            inspector_in_main,
            terminal_space: terminal.map(|_| available - inspector.shown_width()),
        }
    }

    pub(crate) fn columns(self, s: &Workspace, k: &Kit, shell: El, scale: f32) -> El {
        row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(shell.w(0.0).grow(1.0).min_w(0.0))
            .children(self.terminal_space.map(|space| {
                col()
                    .key("terminal-column")
                    .h_full()
                    .pt(shell::toolbar_height(k))
                    .pb(GUTTER)
                    // The resize handle shares the preceding pane's right gutter.
                    .ml(-GUTTER)
                    .child(panels::terminal_pane(s, k, space, scale))
            }))
    }
}

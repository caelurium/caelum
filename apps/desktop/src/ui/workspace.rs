//! Fit workspace panes without changing the user's saved dock settings.
use rune::{El, col, row};
use rune_kit::{
    Kit,
    shell::{self, PaneState},
};

use crate::{Workspace, panels, split};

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
        // Review has its own file navigator. Overview shares the conversation dock.
        let overlay_only = s.live.as_ref().is_some_and(|l| {
            (route == Some(panels::Placement::Page)
                && matches!(
                    l.panels.route_screen(),
                    Some(panels::Screen::Recorded | panels::Screen::ExpandedMedia)
                ))
                || matches!(
                    l.panels.route_screen(),
                    Some(panels::Screen::Stats | panels::Screen::Worktrees)
                )
                || (l.panels.screen == panels::Screen::Review && l.dedicated_workspace())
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
        // Borrowing the other docks' space for Overview must not bring a
        // compact sidebar back into the layout or move the titlebar controls.
        let needs_peek = |inspector: PaneState, terminal: bool| {
            let files = if inspector.is_open() {
                inspector.min_width()
            } else {
                0.
            };
            (columns || terminal || inspector.is_open())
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
        let available = room - sidebar.shown_width();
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

    pub(crate) fn columns(
        self,
        s: &Workspace,
        k: &Kit,
        shell: El,
        pane_border: rune::Color,
        scale: f32,
    ) -> El {
        row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(shell.w(0.0).grow(1.0).min_w(0.0))
            .children(self.terminal_space.map(|space| {
                col()
                    .key("terminal-column")
                    .h_full()
                    .pt(shell::TOOLBAR_HEIGHT)
                    .fill(k.c.bg_deep)
                    .child(
                        panels::terminal_pane(s, k, space, scale)
                            .border_sides([1.0, 0.0, 0.0, 0.0], pane_border),
                    )
            }))
    }
}

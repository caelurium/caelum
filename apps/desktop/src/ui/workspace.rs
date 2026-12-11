//! Fit workspace panes without changing the user's saved dock settings.
use rune::{El, col, row};
use rune_kit::{
    Kit,
    shell::{self, PaneState},
};

use crate::{Workspace, panels, split::SplitOrientation};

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
        ) && !self.split.is_visible(self.window_width.get())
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

    pub(crate) fn finish_sidebar_navigation(&mut self) {
        if self.compact_sidebar.is_peeking() {
            self.compact_sidebar.end_peek();
            self.focus();
        }
    }
}

impl Layout {
    pub(crate) fn new(s: &Workspace, window: f32, route: Option<panels::Placement>) -> Self {
        let room = window;
        // Review has its own file navigator; Overview is itself a list of sessions.
        // Keep the dock and terminal settings for when the user returns to their draft.
        let dedicated = s.live.as_ref().is_some_and(|l| {
            (route == Some(panels::Placement::Page)
                && l.panels.route_screen() == Some(panels::Screen::Recorded))
                || matches!(
                    l.panels.route_screen(),
                    Some(panels::Screen::Stats | panels::Screen::Worktrees)
                )
                || l.dedicated_workspace()
        });
        let workspace = s.live.as_ref().filter(|_| route.is_none());
        let terminal = workspace.filter(|l| l.panels.terminal.is_open());
        // Reserve room for the draft and, when present, the terminal. A vertical
        // session split has two editors to fit beside the terminal.
        let min_main = match terminal {
            Some(l)
                if l.split.is_visible(window)
                    && l.split.orientation == SplitOrientation::Vertical =>
            {
                crate::split::COMPACT_WIDTH
            }
            Some(_) => 800.0,
            None if workspace.is_some() => 400.0,
            None => 320.0,
        };
        let mut sidebar = s.sidebar;
        let mut inspector = s.inspector;
        if let Some(place) = route {
            inspector = s.detail_inspector;
            inspector.set_open(place == panels::Placement::Detail);
            if place == panels::Placement::Page && room - sidebar.shown_width() < min_main {
                sidebar.set_open(false);
            }
        }
        let files_min = if inspector.is_open() {
            inspector.min_width()
        } else {
            0.0
        };
        let peek_sidebar = dedicated
            || workspace.is_some()
                && (terminal.is_some() || inspector.is_open())
                && room - sidebar.width() - files_min < min_main;
        if peek_sidebar {
            sidebar = s.compact_sidebar.with_width(sidebar.width());
        }
        let available = room - sidebar.shown_width();
        let inspector_in_main =
            terminal.is_some() && inspector.is_open() && available - files_min < min_main;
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

    pub(crate) fn columns(self, s: &Workspace, k: &Kit, shell: El) -> El {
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
                    .child(panels::terminal_pane(s, k, space))
            }))
    }
}

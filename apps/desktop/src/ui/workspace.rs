//! Fit the terminal beside the workspace without changing its saved dock settings.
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

impl Workspace {
    fn terminal_split(&self) -> Option<Layout> {
        let l = self.live.as_ref()?;
        if !l.panels.terminal.is_open() || l.panels.route_id().is_some() {
            return None;
        }
        let window = l.window_width.get();
        let rail = if super::rail::visible(window) {
            super::rail::WIDTH
        } else {
            0.0
        };
        let room = window - rail;
        // A session split already has two editors to fit to the left of the terminal.
        let min_pair =
            if l.split.is_visible(window) && l.split.orientation == SplitOrientation::Vertical {
                crate::split::COMPACT_WIDTH
            } else {
                720.0
            };
        let mut inspector = self.inspector;
        let files_min = if inspector.is_open() {
            inspector.min_width()
        } else {
            0.0
        };
        let peek_sidebar = room - self.sidebar.width() - files_min < min_pair;
        let sidebar = if peek_sidebar {
            self.terminal_sidebar.with_width(self.sidebar.width())
        } else {
            self.sidebar
        };
        let room = room - sidebar.shown_width();
        let inspector_in_main = inspector.is_open() && room - files_min < min_pair;
        if inspector_in_main {
            inspector.set_open(false);
        } else if inspector.is_open() {
            inspector.set_width(inspector.width().min(room - min_pair));
        }
        Some(Layout {
            sidebar,
            inspector,
            peek_sidebar,
            inspector_in_main,
            terminal_space: Some(room - inspector.shown_width()),
        })
    }

    pub(crate) fn sidebar_visible(&self) -> bool {
        if self
            .terminal_split()
            .is_some_and(|split| split.peek_sidebar)
        {
            self.terminal_sidebar.is_peeking()
        } else {
            self.sidebar.is_open()
        }
    }

    pub(crate) fn set_sidebar_visible(&mut self, visible: bool) {
        if self
            .terminal_split()
            .is_some_and(|split| split.peek_sidebar)
        {
            if visible {
                self.terminal_sidebar.peek();
            } else {
                self.terminal_sidebar.end_peek();
            }
        } else {
            self.sidebar.set_open(visible);
        }
    }

    pub(crate) fn toggle_sidebar(&mut self) {
        self.set_sidebar_visible(!self.sidebar_visible());
    }

    pub(crate) fn finish_sidebar_navigation(&mut self) {
        if self.terminal_sidebar.is_peeking() {
            self.terminal_sidebar.end_peek();
            self.focus();
        }
    }
}

impl Layout {
    pub(crate) fn new(s: &Workspace, window: f32, route: Option<panels::Placement>) -> Self {
        if let Some(split) = s.terminal_split() {
            return split;
        }
        let mut sidebar = s.sidebar;
        let mut inspector = s.inspector;
        if let Some(place) = route {
            inspector = s.detail_inspector;
            inspector.set_open(place == panels::Placement::Detail);
            if place == panels::Placement::Page && window - sidebar.shown_width() < 320.0 {
                sidebar.set_open(false);
            }
        }
        inspector.set_width(
            inspector
                .width()
                .min(window - s.sidebar.shown_width() - 280.0),
        );
        if inspector.is_open() {
            sidebar.set_width(s.sidebar.width().min(window - inspector.width() - 280.0));
        }
        Self {
            sidebar,
            inspector,
            peek_sidebar: false,
            inspector_in_main: false,
            terminal_space: None,
        }
    }

    pub(crate) fn columns(self, s: &Workspace, k: &Kit, shell: El, window: f32) -> El {
        let rail = super::rail::visible(window)
            .then(|| super::rail::view(s, k))
            .flatten();
        row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .children(rail)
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

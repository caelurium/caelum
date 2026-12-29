//! The Usage page owns both recorded history and live provider allowances.
mod breakdown;
mod chart;
mod format;
mod limits;
mod summary;
#[cfg(test)]
mod tests;
mod toolbar;

pub(crate) use toolbar::{dismiss_menu, toolbar};

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::application::{Task, presentation};
use caelum_protocol::{OpenCodeStats, OpenCodeStatsFilter, StatsProvider};
use rune::{Color, El, ScrollSpec, TextEdit, Tx, col, text};
use rune_kit::{Kit, ScrollBar};

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    Cost,
    #[default]
    Tokens,
    Limits,
}

impl Mode {
    fn amount(self, tokens: f64, cost: f64) -> f64 {
        if self == Self::Cost { cost } else { tokens }
    }

    fn total(self, stats: &OpenCodeStats) -> f64 {
        self.amount(stats.tokens.total(), stats.cost)
    }

    fn format(self, value: f64) -> String {
        if self == Self::Cost {
            format::dollars(value)
        } else {
            format::compact(value)
        }
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) target: Option<String>,
    project: Option<String>,
    pub(crate) provider: Option<StatsProvider>,
    mode: Mode,
    pub(crate) days: Option<u64>,
    session: Option<usize>,
    anchor: u64,
    clock: u64,
    search: TextEdit,
    project_cursor: usize,
    menu: Option<toolbar::Menu>,
    table: breakdown::Table,
    hover: Option<usize>,
    cursor: Option<usize>,
}

impl State {
    pub(crate) fn filter(&self) -> OpenCodeStatsFilter {
        OpenCodeStatsFilter {
            from: self
                .days
                .map(|days| self.anchor.saturating_sub(days * 86_400_000)),
            project: self.project.clone(),
            provider: self.provider,
            ..Default::default()
        }
    }

    fn task(&self) -> Option<Task> {
        Some(Task::Stats {
            project: self.target.clone()?,
            filter: self.filter(),
        })
    }

    fn close_menu(&mut self) {
        self.menu = None;
        self.search.focused = false;
    }
}

pub(crate) fn open(s: &mut Workspace) {
    show(s, None);
}

pub(crate) fn open_session(s: &mut Workspace, index: usize) {
    show(s, Some(index));
}

fn show(s: &mut Workspace, session: Option<usize>) {
    s.compact_sidebar.end_peek();
    let l = live_mut(s);
    crate::panels::open_page(l, Screen::Stats);
    let state = &mut l.commands.stats;
    state.search.clear();
    let local = l
        .app
        .active_project
        .as_ref()
        .filter(|p| caelum_core::remote::native::checkout_id(p).is_none())
        .or_else(|| {
            l.app
                .projects
                .iter()
                .find(|p| caelum_core::remote::native::checkout_id(&p.path).is_none())
                .map(|p| &p.path)
        });
    state.target = local
        .cloned()
        .or_else(|| {
            l.app
                .selected
                .map(|i| l.app.sessions[i].scope.project.clone())
        })
        .or_else(|| {
            l.app
                .remote
                .saved
                .selected
                .as_deref()
                .map(caelum_core::remote::native::project_key)
        });
    if let Some(index) = session {
        let scope = &l.app.sessions[index].scope;
        state.mode = Mode::Limits;
        state.project = Some(scope.project.clone());
        state.provider = StatsProvider::ALL
            .into_iter()
            .find(|p| p.name() == scope.provider.name());
    } else if state.session.is_some() {
        state.project = None;
        state.provider = None;
    }
    state.session = session;
    refresh(s);
}

fn refresh(s: &mut Workspace) {
    let l = live_mut(s);
    let state = &mut l.commands.stats;
    state.close_menu();
    state.hover = None;
    state.cursor = None;
    state.anchor = if l.fixture {
        l.feed.displayed_at()
    } else {
        presentation::now()
    };
    if state.mode == Mode::Limits {
        state.clock = state.anchor;
        limits::refresh(l);
    } else if let Some(task) = state.task() {
        l.app.task(task);
    }
}

pub(crate) fn tick(l: &mut Live, now: u64, tx: &mut Tx) -> bool {
    let state = &mut l.commands.stats;
    if state.mode != Mode::Limits
        || l.panels.overlay() != Some(Screen::Stats)
        || l.fixture
        || l.app.window_background
    {
        return false;
    }
    let elapsed = now.saturating_sub(state.clock);
    if elapsed >= 60_000 {
        state.clock = now;
    }
    let deadline = state.clock.saturating_add(60_000);
    tx.wake_at_unix_key(
        crate::state::wake::STATS_LIMITS,
        i64::try_from(deadline).unwrap_or(i64::MAX),
    );
    elapsed >= 60_000
}

pub(crate) fn view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let pane = rune::memo::window_layout("command-results")
        .or_else(|| rune::memo::window_layout("main-pane"))
        .map_or(l.window_width.get(), |rect| rect[2]);
    let inset = if pane < 640. { 16. } else { 24. };
    let width = pane.min(1120.) - 2. * inset;
    let content = if l.commands.stats.mode == Mode::Limits {
        limits::view(s, width, k)
    } else {
        history(l, width, k)
    };
    col()
        .key("command-results")
        .w_full()
        .h_full()
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            content
                .w_full()
                .max_w(1120.)
                .self_center()
                .px(inset)
                .pt(if pane < 640. { 12. } else { 20. })
                .pb(32.),
        )
        .scroll_bar(k)
}

fn history(l: &Live, width: f32, k: &Kit) -> El {
    let state = &l.commands.stats;
    let Some(task) = state.task() else {
        return ui::caption("No recorded projects", k);
    };
    let services = &l.app.services;
    let stats = state
        .target
        .as_ref()
        .and_then(|p| services.checkouts.get(p))
        .and_then(|c| c.stats.as_ref());
    let mut body = col()
        .key("usage-history")
        .gap(if width < 640. { 16. } else { 24. });
    if let Some(error) = services.error(&task) {
        body = body.child(ui::notice(
            if stats.is_some() {
                "Couldn’t refresh usage"
            } else {
                "Couldn’t load usage"
            },
            error,
            k,
        ));
    }
    let Some(stats) = stats else {
        return if services.busy(&task) {
            body.child(ui::skeleton("Loading usage", 3, k))
        } else if services.error(&task).is_none() {
            body.child(ui::caption("No usage in this period", k))
        } else {
            body
        };
    };
    if stats.sessions == 0
        && stats.prompts == 0
        && stats.steps == 0
        && stats.models.is_empty()
        && stats.tokens.total() == 0.
        && stats.cost == 0.
    {
        return body
            .child(ui::caption("No usage in this period", k))
            .children(summary::notes(stats, k));
    }
    body.child(summary::hero(l, stats, width, k))
        .children(summary::notes(stats, k))
        .child(ui::divider(k))
        .child(summary::totals(stats, width, k))
        .child(summary::by_type(stats, state.mode, k))
        .child(ui::divider(k))
        .child(breakdown::view(l, stats, width, k))
}

fn ink(k: &Kit) -> Color {
    k.c.text_accent
}

fn heading(title: &str, k: &Kit) -> El {
    text(title)
        .font(crate::theme::section_title())
        .color(k.c.text_base)
}

fn label(value: impl Into<String>, k: &Kit) -> El {
    text(value.into())
        .font(rune::TextStyle::new(11., 450.).lh(16.))
        .color(k.c.text_muted)
}

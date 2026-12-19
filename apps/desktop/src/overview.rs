//! Workspace Overview: cross-project sessions, pull requests, worktrees and usage.
mod cards;
mod inspector;
mod navigation;
mod pull_requests;
mod sessions;
pub(crate) mod statistics;
mod usage;
pub(crate) use usage::antigravity_reset;
mod view;
pub(crate) mod worktrees;

use navigation::Target;
pub(crate) use pull_requests::{matching as matching_pull_requests, open as open_pull_request};
pub use view::view;

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};

use caelum_core::application::{FeedSession, Provider, Task};
use rune::{Color, El, Icon, Key, KeyEvent, LoopSpec, TextEdit, Tx, el, icon};

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
};

pub(super) static WAITING: Icon = Icon {
    name: "overview-waiting",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="1.3"/><path d="M8 5v3.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/><circle cx="8" cy="11.1" r="0.8" fill="currentColor"/>"#,
};

static SPINNER_RING: Icon = Icon {
    name: "overview-spinner-ring",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="1.5"/>"#,
};

static SPINNER_ARC: Icon = Icon {
    name: "overview-spinner-arc",
    view: 16.0,
    body: r#"<path d="M8 2A6 6 0 0 1 13.258 10.89" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub(super) fn running_spinner(size: f32, tone: Color) -> El {
    let arc = icon(&SPINNER_ARC, size)
        .key("overview-spinner-arc")
        .absolute(0.0, 0.0)
        .color(tone)
        .looping(LoopSpec::rotation(0.9));
    el().size(size, size)
        .a11y_hidden()
        .child(
            icon(&SPINNER_RING, size)
                .key("overview-spinner-ring")
                .absolute(0.0, 0.0)
                .color(tone)
                .opacity(0.22),
        )
        .child(arc)
}

pub(super) static SETTLED: Icon = Icon {
    name: "overview-settled",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="1.3"/><path d="m5.5 8.1 1.7 1.7 3.3-3.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(super) static LAPTOP: Icon = Icon {
    name: "overview-laptop",
    view: 16.0,
    body: r#"<rect x="3" y="3.5" width="10" height="7" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M1.5 12.5h13" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#,
};

pub(super) static PULL_REQUEST: Icon = Icon {
    name: "overview-pr",
    view: 16.0,
    body: r#"<circle cx="4.5" cy="4" r="1.6" fill="none" stroke="currentColor" stroke-width="1.2"/><circle cx="4.5" cy="12" r="1.6" fill="none" stroke="currentColor" stroke-width="1.2"/><circle cx="11.5" cy="12" r="1.6" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M4.5 5.6v4.8M9 4h1.3A1.2 1.2 0 0 1 11.5 5.2v5.2M9.8 2.5 8.2 4l1.6 1.5" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(super) static RESET: Icon = Icon {
    name: "overview-reset",
    view: 16.0,
    body: r#"<path d="M13 8a5 5 0 1 1-1.3-3.4M13 3.2v2.6h-2.6" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Sessions,
    PullRequests,
    Worktrees,
}

/// Unread is a presentation split of settled work, not a new session lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Section {
    Waiting,
    Unread,
    Running,
    Settled,
}

impl Section {
    const ALL: [Self; 4] = [Self::Waiting, Self::Unread, Self::Running, Self::Settled];
}

#[derive(Default)]
pub(super) struct Frame {
    sidebar: bool,
    metrics: bool,
    inline_metrics: bool,
    turns: HashSet<usize>,
    ssh_rows: Vec<(String, rune::Live<[f32; 4]>)>,
    ssh_viewports: Vec<rune::Live<[f32; 4]>>,
    next_age: Option<u64>,
}

impl Frame {
    pub(super) fn reset(&mut self) {
        self.sidebar = false;
        self.metrics = false;
        self.inline_metrics = false;
        self.turns.clear();
        self.ssh_rows.clear();
        self.ssh_viewports.clear();
        self.next_age = None;
    }

    // Read the rectangles from the same drawn frame. Resizing can move the
    // summary into a scroll view that didn't exist in the previous layout.
    fn ssh_viewport(&mut self, el: El) -> El {
        let rect = rune::Live::new([0.; 4]);
        let el = el.drawn_rect_into(&rect);
        self.ssh_viewports.push(rect);
        el
    }

    pub(super) fn age(&mut self, start: u64, now: u64) -> Option<String> {
        if start == 0 {
            return None;
        }
        let elapsed = now.saturating_sub(start);
        let (unit, suffix) = if elapsed < 3_600_000 {
            (60_000, "m")
        } else {
            (3_600_000, "h")
        };
        let count = elapsed / unit;
        let next = start.saturating_add((count + 1).saturating_mul(unit));
        self.next_age = Some(self.next_age.map_or(next, |at| at.min(next)));
        (count > 0).then(|| format!("{count}{suffix}"))
    }
}

pub struct State {
    pub tab: Tab,
    pub search: TextEdit,
    pub archived: bool,
    summary_open: bool,
    sidebar_open: Option<bool>,
    review_preview: Option<inspector::ReviewPreview>,
    filter: Option<Section>,
    filtered_collapsed: [bool; Section::ALL.len()],
    cursor: Option<Target>,
    collapsed: [Option<bool>; Section::ALL.len()],
    hold_approval_position: Rc<Cell<bool>>,
    return_to: Option<Screen>,
    pub(super) pending_bookmark: Cell<Option<usize>>,
    pub(super) captured_bookmark: RefCell<Option<crate::live::Bookmark>>,
    pub(super) frame: RefCell<Frame>,
    wake_at: Option<u64>,
    host_poll_at: Option<Instant>,
    usage_requested: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tab: Tab::Sessions,
            search: TextEdit::new(""),
            archived: false,
            summary_open: false,
            sidebar_open: None,
            review_preview: None,
            filter: None,
            filtered_collapsed: Default::default(),
            cursor: None,
            collapsed: Default::default(),
            hold_approval_position: Default::default(),
            return_to: None,
            pending_bookmark: Cell::new(None),
            captured_bookmark: RefCell::new(None),
            frame: RefCell::new(Frame::default()),
            wake_at: None,
            host_poll_at: None,
            usage_requested: false,
        }
    }
}

impl State {
    pub(crate) fn shows_turn(&self, index: usize) -> bool {
        self.frame.borrow().turns.contains(&index)
    }

    pub(super) fn watch_turn(&self, index: usize) {
        self.frame.borrow_mut().turns.insert(index);
    }

    pub(crate) fn tick(&mut self, now: u64, tx: &mut Tx) -> bool {
        let frame = self.frame.get_mut();
        let next = frame.next_age;
        if next.is_some_and(|at| now >= at) {
            frame.next_age = None;
            self.wake_at = None;
            return true;
        }
        if self.wake_at != next {
            self.wake_at = next;
            if let Some(at) = next {
                tx.wake_after(Duration::from_millis(at - now));
            }
        }
        false
    }

    fn filtering(&self) -> bool {
        self.archived || self.filter.is_some() || !self.search.text.trim().is_empty()
    }

    fn reset_results(&mut self, tx: &mut Tx) {
        self.cursor = None;
        self.filtered_collapsed.fill(false);
        // In a stacked split, give the shared viewport back to the results.
        if self.frame.borrow().inline_metrics {
            self.summary_open = false;
        }
        tx.scroll_to_instant("overview-scroll", 0., 0.);
    }

    pub(crate) fn highlights_worktree(&self, path: &str) -> bool {
        self.tab == Tab::Worktrees
            && matches!(&self.cursor, Some(Target::Worktree { project, .. }) if project == path)
    }

    pub(super) fn set_collapsed(&mut self, section: Section, collapsed: bool) {
        if self.filtering() {
            self.filtered_collapsed[section as usize] = collapsed;
        } else {
            self.collapsed[section as usize] = Some(collapsed);
        }
    }
}

pub fn is_overview(s: &Workspace) -> bool {
    s.live
        .as_ref()
        .is_some_and(|l| l.panels.screen == Screen::Overview)
}

pub(crate) fn press_worktree(s: &mut Workspace, project: String, managed: bool, tx: &mut Tx) {
    Target::Worktree { project, managed }.press(s, tx);
}

pub(crate) fn visible(l: &Live) -> bool {
    l.panels.screen == Screen::Overview
        || (l.shows_split(l.window_width.get())
            && l.split.visible_secondary() == Some(&crate::split::SecondaryPane::Overview))
}

pub(crate) fn visible_session_indices(l: &Live) -> HashSet<usize> {
    sessions::ordered_sessions(l)
        .into_iter()
        .filter_map(|id| match id {
            FeedSession::Local(index) => Some(index),
            FeedSession::Vm(_) => None,
        })
        .collect()
}

pub fn needs_bookmark(s: &Workspace) -> bool {
    s.live.as_ref().is_some_and(|l| {
        l.panels.screen == Screen::Overview && l.overview.pending_bookmark.get().is_some()
    })
}

pub(crate) fn shortcut(event: &KeyEvent) -> bool {
    event.is_command('j') && !event.mods.shift && !event.mods.alt
}

pub fn open(s: &mut Workspace, tx: &mut Tx) {
    crate::context::close(s);
    let l = live_mut(s);
    if l.panels.screen == Screen::Review && l.review_covers_overview() {
        l.panels.screen = l.panels.review_return;
        if l.shows_split(l.window_width.get()) {
            l.split.active = if l.panels.screen == Screen::Overview {
                crate::split::ActivePane::Primary
            } else {
                crate::split::ActivePane::Secondary
            };
        }
        l.overview.resume_after_review(tx);
        return;
    }
    let split = l.shows_split(l.window_width.get());
    if l.panels.screen == Screen::Overview {
        if split {
            crate::split::focus_pane(s, crate::split::ActivePane::Primary);
        } else {
            l.overview.search.focused = true;
        }
        return;
    }
    if split && l.split.visible_secondary() == Some(&crate::split::SecondaryPane::Overview) {
        crate::split::focus_pane(s, crate::split::ActivePane::Secondary);
        return;
    }
    if split && l.split.active == crate::split::ActivePane::Secondary {
        let orientation = l.split.orientation;
        l.split
            .push_pane(crate::split::SecondaryPane::Overview, orientation);
    } else {
        l.panels.remember(&mut l.app);
        let scrolled_up = (l.panels.screen == Screen::Conversation)
            .then_some(l.app.selected)
            .flatten()
            .filter(|&owner| {
                let pos = l.reading_position(owner);
                pos.offset[1] < pos.max[1] - 1.0
            });
        l.overview.pending_bookmark.set(scrolled_up);
        *l.overview.captured_bookmark.get_mut() = None;
        l.overview.return_to = Some(l.panels.screen);
        l.panels.screen = Screen::Overview;
    }
    prepare(l, tx);
    if split {
        let active = l.split.active;
        crate::split::focus_pane(s, active);
    }
}

pub(crate) fn open_split(
    s: &mut Workspace,
    orientation: crate::split::SplitOrientation,
    tx: &mut Tx,
) {
    let l = live_mut(s);
    let pane = crate::split::SecondaryPane::Overview;
    if !l.split.deck.contains(&pane) {
        prepare(l, tx);
    }
    crate::split::open_companion(l, pane, orientation);
    tx.focus_when_shown("overview-search", false);
}

fn prepare(l: &mut Live, tx: &mut Tx) {
    // A fresh visit should always surface new work, even after browsing the archive.
    l.overview.tab = Tab::Sessions;
    l.overview.archived = false;
    l.overview.filter = None;
    l.overview.reset_results(tx);
    l.overview.search.clear();
    l.overview.search.focused = true;
    l.overview.usage_requested = false;
    l.panels.set_overlay(None);
    l.models = Default::default();
    l.completion = Default::default();
    for draft in l
        .drafts
        .iter_mut()
        .chain(l.commands.side_editors.values_mut())
    {
        draft.focused = false;
    }
    l.home.editor.focused = false;
}

pub fn open_from_nav(s: &mut Workspace, tab: Tab, tx: &mut Tx) {
    open(s, tx);
    if live(s).overview.tab != tab {
        live_mut(s).overview.tab = tab;
        navigation::search_changed(s, tx);
    }
    tx.focus_when_shown("overview-search", false);
}

pub(crate) fn close(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    if l.shows_split(l.window_width.get())
        && l.split.visible_secondary() == Some(&crate::split::SecondaryPane::Overview)
        && l.split.active == crate::split::ActivePane::Secondary
    {
        l.overview.search.focused = false;
        l.overview.frame.get_mut().reset();
        crate::split::close(s, tx);
        return;
    }
    if l.panels.screen != Screen::Overview {
        return;
    }
    if let Some(mark) = l.overview.captured_bookmark.get_mut().take() {
        l.park_reading(mark);
    }
    l.overview.pending_bookmark.set(None);
    l.overview.search.focused = false;
    l.overview.frame.get_mut().reset();
    let target = l.overview.return_to.take().unwrap_or_else(|| {
        if l.app.selected.is_some() {
            Screen::Conversation
        } else if l.app.remote.saved.selected.is_some() {
            Screen::Remote
        } else {
            Screen::Home
        }
    });
    l.panels.screen = match target {
        Screen::Conversation if l.app.selected.is_none() => Screen::Home,
        Screen::Remote if l.app.remote.saved.selected.is_none() => Screen::Home,
        other => other,
    };
    if l.panels.screen == Screen::Conversation
        && let Some(index) = l.app.selected
    {
        l.restore_reading(index, tx);
    }
    l.focus();
}

pub(crate) fn visible_ssh(l: &Live) -> Vec<String> {
    if !l.overview.frame.borrow().metrics || !visible(l) || l.base_obscured() {
        return Vec::new();
    }
    let frame = l.overview.frame.borrow();
    let mut clip = f32::NEG_INFINITY..f32::INFINITY;
    for viewport in &frame.ssh_viewports {
        let [_, top, _, height] = viewport.get();
        clip.start = clip.start.max(top);
        clip.end = clip.end.min(top + height);
    }
    frame
        .ssh_rows
        .iter()
        .filter_map(|(id, rect)| {
            let [_, y, _, h] = rect.get();
            (h > 0. && clip.contains(&(y + h / 2.))).then(|| id.clone())
        })
        .collect()
}

pub fn sync(l: &mut Live, tx: &mut Tx) -> bool {
    if let Some(mark) = l.overview.captured_bookmark.get_mut().take() {
        l.park_reading(mark);
        l.clear_visible_entries();
    }
    let dashboard = visible(l) && !l.base_obscured();
    let monitor = &l.app.preferences.monitor;
    let machines = monitor.visible
        && monitor.selected == caelum_core::application::MonitorKind::Workspace
        && !monitor.hidden_sections.contains("Machines");
    if !dashboard {
        l.overview.hold_approval_position.set(false);
        l.overview.frame.get_mut().reset();
        if !machines {
            l.overview.host_poll_at = None;
            return false;
        }
    }
    let mut changed = false;
    if !l.fixture && !l.app.window_background {
        if dashboard {
            changed |= l.overview.tick(l.feed.displayed_at(), tx);
            inspector::request_details(l, tx);
        }
        let metrics = dashboard && l.overview.frame.get_mut().metrics;
        if !machines && !metrics {
            return changed;
        }
        let now = Instant::now();
        let should_poll_host = l
            .overview
            .host_poll_at
            .is_none_or(|at| now.duration_since(at) >= Duration::from_secs(5));
        if should_poll_host && !l.app.services.busy(&Task::HostStats) {
            l.app.task(Task::HostStats);
            l.overview.host_poll_at = Some(now);
            changed = true;
        }
        tx.wake_after(Duration::from_secs(5));
        if metrics && !l.overview.usage_requested {
            l.overview.usage_requested = true;
            request_usage(l);
        }
    }
    changed
}

fn request_usage(l: &mut Live) {
    let Some(project) = l
        .app
        .active_project
        .clone()
        .or_else(|| l.app.projects.first().map(|p| p.path.clone()))
    else {
        return;
    };
    for provider in [Provider::Antigravity, Provider::OpenCode] {
        let has_session = l
            .app
            .sessions
            .iter()
            .any(|s| !s.forgotten() && s.scope.provider == provider);
        if !has_session && l.app.preferences.default_provider != provider {
            continue;
        }
        let task = Task::Usage {
            project: project.clone(),
            provider,
        };
        let cached = l
            .app
            .services
            .checkouts
            .get(&project)
            .is_some_and(|c| c.usage.contains_key(&provider));
        if !cached && !l.app.services.busy(&task) {
            l.app.task(task);
        }
    }
}

pub(super) fn refresh_all(s: &mut Workspace) {
    let l = live_mut(s);
    crate::remote::ssh_stats::retry_failed(l);
    l.app.refresh_project();
    l.app.refresh_feed_pull_requests(None);
    l.app.discover_open_sessions();
    l.app.refresh_open_sessions();
    if !l.fixture {
        l.app.task(Task::HostStats);
        l.overview.host_poll_at = Some(Instant::now());
        if let Some(project) = l
            .app
            .active_project
            .clone()
            .or_else(|| l.app.projects.first().map(|p| p.path.clone()))
        {
            for provider in [Provider::Antigravity, Provider::OpenCode] {
                l.app.task(Task::Usage {
                    project: project.clone(),
                    provider,
                });
            }
        }
    }
}

pub(super) fn row_key(id: &FeedSession) -> String {
    match id {
        FeedSession::Local(i) => format!("overview-session-{i}"),
        FeedSession::Vm(link) => crate::code_view::source_key(&link.checkout, &link.thread),
    }
}

pub(super) fn choose(s: &mut Workspace, id: &FeedSession, tx: &mut Tx) {
    if !id.can_open(&live(s).app) {
        return;
    }
    if let Some(mark) = live_mut(s).overview.captured_bookmark.get_mut().take() {
        live_mut(s).park_reading(mark);
    }
    live_mut(s).overview.pending_bookmark.set(None);
    let l = live(s);
    let current = l.app.selected_feed_session().as_ref() == Some(id);
    match id {
        FeedSession::Local(i) => {
            let l = live_mut(s);
            l.overview.search.focused = false;
            l.overview.return_to = None;
            crate::live::select_session(s, *i);
            if !current {
                live(s).restore_reading(*i, tx);
            }
        }
        FeedSession::Vm(link) => {
            live_mut(s).overview.search.focused = false;
            live_mut(s).overview.return_to = None;
            crate::remote::open_session_row(s, link);
        }
    }
    live_mut(s).focus();
}

pub(super) fn next_waiting(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    l.overview.tab = Tab::Sessions;
    l.overview.archived = false;
    l.overview.filter = None;
    let mut groups = sessions::Groups::new(l, &l.overview.search.text, false);
    if groups.waiting().is_empty() && !l.overview.search.text.trim().is_empty() {
        // The shortcut counts pending requests outside the current search too.
        groups = sessions::Groups::new(l, "", false);
        l.overview.search.clear();
        l.overview.reset_results(tx);
    }
    l.overview.set_collapsed(Section::Waiting, false);
    let rows = groups.waiting();
    let next = l
        .overview
        .session_cursor()
        .and_then(|id| rows.iter().position(|r| r == id))
        .and_then(|i| rows.get(i + 1))
        .or_else(|| rows.first());
    if let Some(id) = next {
        l.overview.highlight(Target::Session(id.clone()), tx);
    }
}

pub(crate) fn active(l: &Live) -> bool {
    if l.shows_split(l.window_width.get()) && l.split.active == crate::split::ActivePane::Secondary
    {
        l.split.visible_secondary() == Some(&crate::split::SecondaryPane::Overview)
    } else {
        l.panels.screen == Screen::Overview
    }
}

pub fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if shortcut(ev) {
        if !tx.key_repeat() {
            if active(live(s)) {
                close(s, tx);
            } else {
                open(s, tx);
            }
        }
        return true;
    }
    if !active(live(s)) {
        return false;
    }
    if ev.key == Key::Escape {
        if !tx.key_repeat() {
            close(s, tx);
        }
        return true;
    }
    if !matches!(ev.key, Key::Up | Key::Down | Key::Enter)
        || (ev.mods.shift && !(ev.key == Key::Enter && live(s).overview.tab == Tab::PullRequests))
        || ev.mods.alt
        || ev.mods.cmd
        || ev.mods.ctrl
    {
        return false;
    }
    if tx.focused() == Some("overview-requests") && ev.key == Key::Enter {
        next_waiting(s, tx);
        return true;
    }
    if ev.key == Key::Enter && tx.focused().is_some_and(|key| key != "overview-search") {
        return false;
    }
    navigation::navigate(s, ev, tx)
}

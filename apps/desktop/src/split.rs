//! Split-pane workspace layout: vertical/horizontal splits with an off-screen rotatable deck.

mod view;

pub(crate) use view::dock_composer;
pub use view::{composer_target_bar, toolbar_heading, wrap_main};

use rune::{Key, KeyEvent, Tx};

use crate::{
    Workspace,
    live::{Live, live_mut},
    panels::Screen,
};

pub const COMPACT_WIDTH: f32 = 1100.0;
pub(crate) const MIN_COLUMNS: f32 = 800.;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ActivePane {
    #[default]
    Primary,
    Secondary,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SplitOrientation {
    /// Side-by-side columns (`left | right`).
    #[default]
    Vertical,
    /// Stacked rows (`top / bottom`).
    Horizontal,
}

impl SplitOrientation {
    pub(crate) fn fits(self, width: f32) -> bool {
        match self {
            Self::Vertical => width >= COMPACT_WIDTH,
            Self::Horizontal => width >= 480.,
        }
    }

    pub(crate) fn opposite(self) -> Self {
        match self {
            Self::Vertical => Self::Horizontal,
            Self::Horizontal => Self::Vertical,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecondaryPane {
    Session(usize),
    Review(String, String),
    Overview,
}

impl SecondaryPane {
    fn fits(&self, width: f32) -> bool {
        !matches!(self, Self::Review(..)) || SplitOrientation::Vertical.fits(width)
    }
}

#[derive(Debug, Clone)]
pub struct SplitLayout {
    /// A parked deck must not take focus when entering a different chat.
    paired: Option<caelum_core::application::FeedSession>,
    /// Ordered deck of secondary panes. `deck[0]` is currently visible beside the primary pane;
    /// `deck[1..]` sit off-screen and can be rotated back into view.
    pub deck: Vec<SecondaryPane>,
    pub orientation: SplitOrientation,
    pub active: ActivePane,
    /// Fraction of the workspace allocated to the primary pane (`0.25..=0.75`).
    pub ratio: f32,
}

impl Default for SplitLayout {
    fn default() -> Self {
        Self {
            paired: None,
            deck: Vec::new(),
            orientation: SplitOrientation::Vertical,
            active: ActivePane::Primary,
            ratio: 0.5,
        }
    }
}

impl SplitLayout {
    pub fn is_open(&self) -> bool {
        !self.deck.is_empty()
    }

    pub fn visible_secondary(&self) -> Option<&SecondaryPane> {
        self.deck.first()
    }

    pub(crate) fn offscreen(
        &self,
        width: f32,
    ) -> impl DoubleEndedIterator<Item = (usize, &SecondaryPane)> {
        self.deck
            .iter()
            .enumerate()
            .skip(1)
            .filter(move |(_, pane)| pane.fits(width))
    }

    pub fn is_visible(&self, window_width: f32) -> bool {
        self.orientation.fits(window_width)
            && self
                .visible_secondary()
                .is_some_and(|pane| pane.fits(window_width))
    }

    pub(crate) fn can_toggle(&self, width: f32) -> bool {
        self.orientation.opposite().fits(width)
            && !matches!(self.visible_secondary(), Some(SecondaryPane::Review(..)))
    }

    pub fn effective_active(&self, window_width: f32) -> ActivePane {
        if self.is_visible(window_width) {
            self.active
        } else {
            ActivePane::Primary
        }
    }

    pub fn push_pane(&mut self, pane: SecondaryPane, orientation: SplitOrientation) {
        self.orientation = if matches!(pane, SecondaryPane::Review(..)) {
            SplitOrientation::Vertical
        } else {
            orientation
        };
        self.deck.retain(|p| p != &pane);
        self.deck.insert(0, pane);
        self.active = ActivePane::Secondary;
    }

    // Closing or retiring a stacked pane can expose a parked review. Keep the
    // next usable neighbour in view and retain the review for a wider window.
    fn settle_front(&mut self, width: f32) {
        if !self.is_open() {
            self.active = ActivePane::Primary;
        } else if matches!(self.visible_secondary(), Some(SecondaryPane::Review(..))) {
            if self.orientation == SplitOrientation::Horizontal
                && !SplitOrientation::Vertical.fits(width)
                && let Some(next) = self.deck.iter().position(|pane| pane.fits(width))
            {
                let pane = self.deck.remove(next);
                self.deck.insert(0, pane);
            } else {
                self.orientation = SplitOrientation::Vertical;
            }
        }
    }
}

impl Live {
    pub(crate) fn can_pair_session(&self) -> bool {
        self.app.selected.is_some() || (self.managed_primary() && crate::remote::has_draft(self))
    }

    pub(crate) fn shows_split(&self, width: f32) -> bool {
        matches!(self.panels.screen, Screen::Conversation | Screen::Overview)
            && self.split.is_visible(width)
            && (self.app.selected.is_some()
                || (self.panels.screen == Screen::Conversation
                    && self.split.paired.is_some()
                    && self.split.paired == self.app.selected_feed_session()
                    && crate::remote::has_draft(self)))
    }

    pub(crate) fn shows_columns(&self) -> bool {
        self.shows_split(self.window_width.get())
            && self.split.orientation == SplitOrientation::Vertical
    }

    pub(crate) fn review_visible(&self) -> bool {
        self.panels.screen == Screen::Review
            || (self.shows_split(self.window_width.get()) && self.review_in_split())
    }

    pub(crate) fn can_split_review(&self) -> bool {
        let screen = if self.panels.screen == Screen::Review {
            self.panels.review_return
        } else {
            self.panels.screen
        };
        matches!(screen, Screen::Conversation | Screen::Overview)
            && self.app.selected.is_some()
            && SplitOrientation::Vertical.fits(self.window_width.get())
    }

    pub(crate) fn review_covers_overview(&self) -> bool {
        self.panels.review_return == Screen::Overview
            || (self.panels.review_return == Screen::Conversation
                && self.app.selected.is_some()
                && self.split.is_visible(self.window_width.get())
                && self.split.active == ActivePane::Secondary
                && self.split.visible_secondary() == Some(&SecondaryPane::Overview))
    }

    /// Also true while a full-window review covers this exact split.
    pub(crate) fn review_in_split(&self) -> bool {
        self.can_split_review()
            && matches!(
                self.split.visible_secondary(),
                Some(SecondaryPane::Review(project, url))
                    if self.panels.review.as_ref().is_some_and(|key| &key.0 == project && &key.1 == url)
            )
    }

    pub(crate) fn secondary_session(&self) -> Option<usize> {
        match self.split.visible_secondary() {
            Some(SecondaryPane::Session(i)) if self.shows_split(self.window_width.get()) => {
                Some(*i)
            }
            _ => None,
        }
    }
}

/// Background archive completions, closing a project, and navigation while a
/// split is hidden can all change which slots the deck still owns.
pub(crate) fn sync(l: &mut Live) -> bool {
    if l.split.paired.is_some() && l.split.paired != l.app.selected_feed_session() {
        l.split.paired = None;
    }
    let len = l.split.deck.len();
    if len == 0 {
        return false;
    }
    let app = &l.app;
    let keep = |pane: &SecondaryPane| match pane {
        SecondaryPane::Session(i) => {
            Some(*i) != app.selected
                && app.sessions.get(*i).is_some_and(|s| {
                    !s.archived() && !s.forgotten() && !app.project_is_closed(&s.scope.project)
                })
        }
        SecondaryPane::Review(project, url) => {
            !app.project_is_closed(project)
                && l.panels
                    .review
                    .as_ref()
                    .is_some_and(|key| &key.0 == project && &key.1 == url)
        }
        SecondaryPane::Overview => l.panels.screen != Screen::Overview || app.selected.is_none(),
    };
    let replace = !keep(&l.split.deck[0]);
    l.split.deck.retain(keep);
    l.split.settle_front(l.window_width.get());
    if replace && l.panels.screen == Screen::Conversation && !l.base_obscured() {
        focus_pane_live(l, l.split.effective_active(l.window_width.get()));
    }
    l.split.deck.len() != len
}

pub fn composer_target(l: &crate::live::Live) -> Option<usize> {
    if matches!(l.panels.screen, Screen::Home | Screen::Review) {
        return None;
    }
    let primary = (l.panels.screen == crate::panels::Screen::Conversation)
        .then_some(l.app.selected)
        .flatten()
        .filter(|&i| i < l.app.sessions.len());
    let secondary = l.secondary_session().filter(|&i| i < l.app.sessions.len());
    match l.split.effective_active(l.window_width.get()) {
        ActivePane::Secondary => secondary.or(primary),
        ActivePane::Primary if l.managed_primary() => None,
        ActivePane::Primary => primary.or(secondary),
    }
}

pub(crate) fn stacked_composer(l: &Live) -> bool {
    l.split.orientation == SplitOrientation::Horizontal && l.shows_split(l.window_width.get())
}

pub(crate) fn stacked_overview(l: &Live) -> Option<ActivePane> {
    if !stacked_composer(l) {
        return None;
    }
    if l.panels.screen == Screen::Overview {
        Some(ActivePane::Primary)
    } else {
        (l.split.visible_secondary() == Some(&SecondaryPane::Overview))
            .then_some(ActivePane::Secondary)
    }
}

/// Only two conversations share the full-width composer. When a column is
/// occupied by review or Overview, keep the editor inside its own conversation.
pub(crate) fn composer_column(l: &Live) -> Option<ActivePane> {
    if !l.shows_columns() {
        return None;
    }
    match (l.panels.screen, l.split.visible_secondary()) {
        (Screen::Conversation, Some(SecondaryPane::Review(..) | SecondaryPane::Overview)) => {
            Some(ActivePane::Primary)
        }
        (Screen::Overview, Some(SecondaryPane::Session(_))) => Some(ActivePane::Secondary),
        _ => None,
    }
}

/// Opens `index` in a split with the given `orientation`.
/// If two sessions are already visible, the previous primary slides off-screen into the deck
/// so it can be rotated back in later.
pub fn open_session(s: &mut Workspace, index: usize, orientation: SplitOrientation) {
    let l = live_mut(s);
    let Some(session) = l.app.sessions.get(index).filter(|session| {
        !session.forgotten()
            && !session.archived()
            && !session.archiving()
            && !l.app.project_is_closed(&session.scope.project)
    }) else {
        return;
    };
    if l.panels.palette().is_some() {
        l.panels.set_overlay(None);
    }
    l.panels.clear_routes();
    l.panels.screen = Screen::Conversation;
    l.split.paired = l
        .managed_primary()
        .then(|| l.app.selected_feed_session())
        .flatten();
    if l.app.selected == Some(index) {
        l.split.orientation = orientation;
        focus_pane(s, ActivePane::Primary);
        s.finish_sidebar_navigation();
        return;
    }
    if !session.loaded() || session.disconnected {
        l.app.refresh(index);
    }
    if l.app.selected.is_some()
        && let Some(SecondaryPane::Session(current_sec)) = l.split.deck.first().cloned()
        && current_sec != index
    {
        let prev_primary = l.app.selected;
        l.split.deck.remove(0);
        l.app.promote_split_session(current_sec);
        if let Some(prev) = prev_primary.filter(|&p| p != current_sec && p != index) {
            l.split.deck.retain(|p| p != &SecondaryPane::Session(prev));
            l.split.deck.push(SecondaryPane::Session(prev));
        }
    }
    l.split
        .push_pane(SecondaryPane::Session(index), orientation);
    focus_pane(s, ActivePane::Secondary);
    s.finish_sidebar_navigation();
}

pub fn open_project(s: &mut Workspace, project: &str, orientation: SplitOrientation) {
    let index = {
        let l = live_mut(s);
        let Some(index) = l.app.project_session_for_split(project) else {
            return;
        };
        l.sync_editors();
        index
    };
    open_session(s, index, orientation);
}

pub fn open_checkout(s: &mut Workspace, path: &str, orientation: SplitOrientation) {
    let index = {
        let l = live_mut(s);
        let Some(index) = l.app.checkout_session_for_split(path) else {
            return;
        };
        l.sync_editors();
        index
    };
    open_session(s, index, orientation);
}

/// Choose a checkout for the focused composer, retaining the opposite pane and its editor.
pub(crate) fn choose_checkout(l: &mut Live, path: &str) {
    if !l.app.checkout_available(path) {
        return;
    }
    let visible = |i: &usize| {
        let session = &l.app.sessions[*i];
        session.scope.project == path
            && !session.archived()
            && !session.forgotten()
            && !session.archiving()
    };
    // A remembered checkout can point to a different thread than the one
    // already open beside us. Prefer that visible owner and its draft.
    let owner = composer_target(l)
        .filter(visible)
        .or_else(|| l.app.selected.filter(visible))
        .or_else(|| l.secondary_session().filter(visible));
    let Some(index) = owner.or_else(|| l.app.checkout_session_for_split(path)) else {
        return;
    };
    l.sync_editors();
    choose_session(l, index);
}

/// A destination picked inside a pane replaces that pane, unless it is
/// already visible in the other column.
pub(crate) fn choose_session(l: &mut Live, index: usize) {
    let secondary = l.secondary_session();
    let replace_secondary =
        l.shows_split(l.window_width.get()) && l.split.active == ActivePane::Secondary;
    if l.panels.screen != Screen::Overview || !replace_secondary || l.app.selected == Some(index) {
        l.panels.screen = Screen::Conversation;
    }
    let pane = if l.app.selected == Some(index) {
        ActivePane::Primary
    } else if secondary == Some(index) {
        ActivePane::Secondary
    } else if replace_secondary {
        let session = &l.app.sessions[index];
        if !session.loaded() || session.disconnected {
            l.app.refresh(index);
        }
        l.split
            .push_pane(SecondaryPane::Session(index), l.split.orientation);
        ActivePane::Secondary
    } else {
        l.split.deck.retain(|p| p != &SecondaryPane::Session(index));
        l.app.select(index);
        ActivePane::Primary
    };
    focus_pane_live(l, pane);
}

pub(crate) fn open_review(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    if !l.can_split_review() {
        return;
    }
    let Some((project, url)) = l.panels.review.clone() else {
        return;
    };
    if l.panels.screen == Screen::Review {
        l.panels.screen = l.panels.review_return;
    }
    open_companion(
        l,
        SecondaryPane::Review(project, url),
        SplitOrientation::Vertical,
    );
    crate::panels::restore_review(s, tx);
}

/// Keep a primary Overview beside its results. Otherwise pair the destination
/// with the focused conversation, even if it was in the second pane.
pub(crate) fn open_companion(l: &mut Live, pane: SecondaryPane, orientation: SplitOrientation) {
    let Some(primary) = l.app.selected else {
        return;
    };
    l.panels.clear_routes();
    l.panels.set_overlay(None);
    if l.panels.screen == Screen::Conversation
        && l.split.active == ActivePane::Secondary
        && let Some(index) = l.secondary_session()
    {
        l.app.promote_split_session(index);
        l.split.deck[0] = SecondaryPane::Session(primary);
    }
    if matches!(pane, SecondaryPane::Review(..)) {
        l.split
            .deck
            .retain(|p| !matches!(p, SecondaryPane::Review(..)));
    }
    l.split.push_pane(pane, orientation);
    focus_pane_live(l, ActivePane::Secondary);
}

pub fn toggle_orientation(s: &mut Workspace) {
    let l = live_mut(s);
    let orientation = l.split.orientation.opposite();
    if l.split.is_open() && l.split.can_toggle(l.window_width.get()) {
        l.split.orientation = orientation;
        focus_pane_live(l, l.split.active);
    }
}

pub fn rotate_forward(s: &mut Workspace) {
    rotate(s, true);
}

/// Conversations cycle through both slots. Overview and review stay in their
/// own column, so cycling back always recovers the same pair of neighbours.
fn rotate(s: &mut Workspace, forward: bool) {
    let l = live_mut(s);
    let next = {
        let mut panes = l.split.offscreen(l.window_width.get());
        if forward {
            panes.next()
        } else {
            panes.next_back()
        }
        .map(|(i, _)| i)
    };
    let Some(next) = next else {
        swap(s);
        return;
    };
    let mut moving = l.split.deck.remove(next);
    if forward {
        std::mem::swap(&mut moving, &mut l.split.deck[0]);
    }
    if l.panels.screen == Screen::Conversation
        && matches!(l.split.visible_secondary(), Some(SecondaryPane::Session(_)))
        && let SecondaryPane::Session(index) = moving
        && let Some(previous) = l.app.selected
    {
        l.app.promote_split_session(index);
        moving = SecondaryPane::Session(previous);
    }
    if forward {
        l.split.deck.push(moving);
    } else {
        l.split.deck.insert(0, moving);
    }
    l.split.settle_front(l.window_width.get());
    focus_pane_live(l, l.split.active);
}

/// Brings a specific off-screen session from the deck into the visible secondary slot and focuses it.
pub fn bring_to_view(s: &mut Workspace, index: usize) {
    let l = live_mut(s);
    if index >= l.app.sessions.len() {
        return;
    }
    if l.app.selected == Some(index) {
        focus_pane(s, ActivePane::Primary);
        return;
    }
    if l.split.deck.first() == Some(&SecondaryPane::Session(index)) {
        focus_pane(s, ActivePane::Secondary);
        return;
    }
    let orientation = l.split.orientation;
    open_session(s, index, orientation);
}

pub fn swap(s: &mut Workspace) {
    let l = live_mut(s);
    if l.panels.screen != Screen::Conversation || l.managed_primary() {
        return;
    }
    let Some(SecondaryPane::Session(secondary)) = l.split.deck.first().cloned() else {
        return;
    };
    let primary = l.app.selected;
    l.split.deck.remove(0);
    l.app.promote_split_session(secondary);
    if let Some(prev) = primary.filter(|&p| p != secondary) {
        l.split.deck.insert(0, SecondaryPane::Session(prev));
        let active = match l.split.active {
            ActivePane::Primary => ActivePane::Secondary,
            ActivePane::Secondary => ActivePane::Primary,
        };
        focus_pane(s, active);
    } else if l.split.deck.is_empty() {
        close_front(s);
    }
}

pub fn close(s: &mut Workspace, tx: &mut Tx) {
    // Reflow the pinned transcript at its final width. Interpolating through
    // the disappearing pane can change Rune's pixel snap phase at rest.
    tx.instant();
    close_front(s);
}

fn close_front(s: &mut Workspace) {
    let l = live_mut(s);
    if l.split.is_open() {
        l.split.deck.remove(0);
    }
    l.split.settle_front(l.window_width.get());
    focus_pane_live(l, l.split.effective_active(l.window_width.get()));
}

pub fn focus_pane(s: &mut Workspace, pane: ActivePane) {
    focus_pane_live(live_mut(s), pane);
}

fn focus_pane_live(l: &mut Live, pane: ActivePane) {
    if pane == ActivePane::Secondary && !l.split.is_open() {
        return;
    }
    let previous = composer_target(l);
    l.split.active = pane;
    let current = composer_target(l);
    let target = match pane {
        ActivePane::Primary => l.app.selected,
        ActivePane::Secondary => match l.split.visible_secondary() {
            Some(SecondaryPane::Session(i)) => Some(*i),
            _ => None,
        },
    };
    l.overview.search.focused = crate::overview::active(l);
    if let Some(index) = current {
        let session = &l.app.sessions[index];
        let scope = session.scope.clone();
        if session.unbound {
            l.app.active_project = None;
        } else {
            l.app.focus_project_context(&scope.project);
        }
        if target == current && !l.app.choices.contains_key(&scope) {
            l.app.refresh_choices_for(scope);
        }
    }
    if l.managed_thread() && pane == ActivePane::Primary {
        l.app.active_project = None;
        l.focus();
        l.focus_key = l.focused_session().and_then(|owner| match owner {
            caelum_core::application::FeedSession::Vm(link) => {
                Some(format!("remote-draft-{}", link.thread))
            }
            _ => None,
        });
    } else if let Some(index) = target.filter(|i| current == Some(*i)) {
        l.focus();
        l.focus_key = Some(l.composer_key(index));
    } else {
        l.focus_key = l.overview.search.focused.then(|| "overview-search".into());
        for editor in l
            .drafts
            .iter_mut()
            .chain(l.commands.side_editors.values_mut())
        {
            editor.focused = false;
        }
    }
    if let Some(previous) = previous.filter(|previous| current != Some(*previous))
        && let Some(session) = l.app.sessions.get_mut(previous)
    {
        session.completion_generation += 1;
    }
}

pub fn on_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(l) = s.live.as_ref() else {
        return false;
    };
    if !l.shows_split(l.window_width.get()) {
        return false;
    }
    if ev.is_command(']') && ev.mods.alt {
        rotate_forward(s);
        return true;
    }
    if ev.is_command('[') && ev.mods.alt {
        rotate(s, false);
        return true;
    }
    if ev.mods.cmd && ev.mods.alt && matches!(ev.key, Key::Right | Key::Down) {
        focus_pane(s, ActivePane::Secondary);
        return true;
    }
    if ev.mods.cmd && ev.mods.alt && matches!(ev.key, Key::Left | Key::Up) {
        focus_pane(s, ActivePane::Primary);
        return true;
    }
    if ev.is_command('l')
        && let Some(index) = composer_target(l)
    {
        let pane = if l.secondary_session() == Some(index) {
            ActivePane::Secondary
        } else {
            ActivePane::Primary
        };
        focus_pane(s, pane);
        return true;
    }
    if ev.key == Key::Escape
        && matches!(l.split.visible_secondary(), Some(SecondaryPane::Review(..)))
        && (tx.focus_within("split-secondary-pane")
            || (l.split.active == ActivePane::Secondary && !tx.focus_within("split-primary-pane")))
    {
        if !crate::panels::close_review_editor(s, tx) {
            close(s, tx);
        }
        return true;
    }
    false
}

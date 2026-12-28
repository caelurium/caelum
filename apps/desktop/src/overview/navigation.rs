use super::{PreviewMode, State, Tab, choose, pull_requests, row_key, sessions, worktrees};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
};
use caelum_core::application::FeedSession;
use rune::{Key, KeyEvent, Tx};

#[derive(Clone, PartialEq)]
pub(super) enum Target {
    Session(FeedSession),
    PullRequest { project: String, url: String },
    Worktree { project: String, managed: bool },
}

impl Target {
    fn key(&self) -> String {
        match self {
            Self::Session(id) => row_key(id),
            Self::PullRequest { url, .. } => crate::code_view::source_key(url, "pull-request"),
            Self::Worktree { project, managed } => {
                crate::checkouts::worktree_key(project, *managed)
            }
        }
    }

    pub(super) fn press(self, s: &mut Workspace, tx: &mut Tx) {
        let l = live_mut(s);
        let preview_pr = matches!(self, Self::PullRequest { .. }) && !l.review_in_split();
        let state = &mut l.overview;
        let frame = state.frame.get_mut();
        let preview = preview_pr
            || (frame.side_by_side
                && !(frame.preview.is_some() && state.cursor.as_ref() == Some(&self)));
        let drill_in = preview_pr && !frame.side_by_side;
        let changed = frame.preview.as_ref() != Some(&self);
        if preview {
            if preview_pr && changed {
                state.prs.reset_detail();
            }
            state.preview_mode = PreviewMode::Requested;
            state.cursor = Some(self);
            if changed {
                tx.scroll_to_instant("overview-rail", 0., 0.);
            }
            if drill_in {
                tx.focus_when_shown("overview-preview-close", false);
            } else {
                tx.focus("overview-search", false);
            }
        } else {
            self.open(s, false, tx);
        }
    }

    pub(super) fn open(self, s: &mut Workspace, split: bool, tx: &mut Tx) {
        match self {
            Self::Session(id) => choose(s, &id, tx),
            Self::PullRequest { project, url } => pull_requests::open(s, project, url, split, tx),
            Self::Worktree { project, .. } => crate::checkouts::select(s, &project),
        }
    }
}

impl State {
    pub(crate) fn cover_with_review(&mut self, origin: crate::panels::Screen) {
        // A new review replaces the one under Overview. Back should still
        // reach the workspace that the original review came from.
        if self.return_to == Some(crate::panels::Screen::Review) {
            self.return_to = Some(origin);
        }
    }

    pub(crate) fn resume_list(&mut self, tx: &mut Tx) {
        self.search.focused = true;
        tx.focus_when_shown("overview-search", false);
        if let Some(target) = &self.cursor {
            tx.scroll_center_in_instant("overview-scroll", target.key());
        }
    }

    // Keyboard navigation starts at the displayed automatic selection too.
    fn selection(&self) -> Option<Target> {
        self.cursor
            .clone()
            .or_else(|| self.frame.borrow().preview.clone())
    }

    pub(super) fn session_cursor(&self) -> Option<FeedSession> {
        match self.selection()? {
            Target::Session(id) => Some(id),
            _ => None,
        }
    }

    pub(super) fn highlight(&mut self, target: Target, tx: &mut Tx) {
        if self.tab == Tab::PullRequests && self.selection().as_ref() != Some(&target) {
            self.prs.reset_detail();
        }
        self.search.focused = true;
        tx.focus("overview-search", false);
        tx.scroll_center_in_instant("overview-scroll", target.key());
        tx.scroll_to_instant("overview-rail", 0., 0.);
        self.cursor = Some(target);
    }
}

fn session_targets(l: &Live) -> impl Iterator<Item = Target> {
    sessions::ordered_sessions(l)
        .into_iter()
        .filter(|id| id.can_open(&l.app))
        .map(Target::Session)
}

pub(super) fn search_changed(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    // Filter buttons should land the results immediately, just like typing.
    // Otherwise a row can still be sliding in from the bottom of the old list.
    tx.instant();
    l.overview.reset_results(tx);
    tx.scroll_to_instant("overview-rail", 0., 0.);
    // Capture even the initial highlight by identity. Live updates can change
    // the order between typing a query and pressing Enter.
    if !l.overview.search.text.trim().is_empty() {
        l.overview.cursor = match l.overview.tab {
            Tab::Sessions => session_targets(l).next(),
            Tab::PullRequests => pull_requests::first_target(l),
            Tab::Worktrees => worktrees::targets(l).next(),
        };
    }
}

pub(super) fn navigate(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let l = live(s);
    // Inline worktree editors and review actions own their own keys.
    if l.overview.tab != Tab::Sessions && tx.focused() != Some("overview-search") {
        return false;
    }
    let mut rows = match l.overview.tab {
        Tab::Sessions => session_targets(l).collect(),
        Tab::PullRequests => pull_requests::targets(l),
        Tab::Worktrees => worktrees::targets(l).collect(),
    };
    if rows.is_empty() {
        return ev.key == Key::Enter;
    }
    let current = tx
        .focused()
        .filter(|k| *k != "overview-search")
        .and_then(|key| rows.iter().position(|row| row.key() == key))
        .or_else(|| match &l.overview.selection() {
            Some(id) => rows.iter().position(|row| row == id),
            // Only Enter has an implicit selection. The first arrow selects row one.
            None => (ev.key == Key::Enter).then_some(0),
        });
    if ev.key == Key::Enter {
        if !tx.key_repeat()
            && let Some(i) = current
        {
            rows.swap_remove(i).open(s, ev.mods.shift, tx);
        }
    } else {
        let next = match (&ev.key, current) {
            (Key::Down, Some(i)) => (i + 1).min(rows.len() - 1),
            (Key::Up, Some(i)) => i.saturating_sub(1),
            _ => 0,
        };
        live_mut(s).overview.highlight(rows.swap_remove(next), tx);
    }
    true
}

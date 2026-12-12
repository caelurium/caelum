use super::{Action, Entry};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    split::{self, SplitOrientation},
};
use caelum_core::application::FeedSession;

pub(super) fn commands(l: &Live, entries: &mut Vec<Entry>) {
    let width = l.window_width.get();
    if l.panels.screen == Screen::Conversation
        && l.app.selected.is_some()
        && SplitOrientation::Horizontal.fits(width)
    {
        if SplitOrientation::Vertical.fits(width) {
            entries.push(Entry::cmd(
                "Split right…",
                "Choose a session, checkout or pull request to open to the right",
                None,
                "split pane vertical columns side by side project worktree",
                Action::ChooseSplit(SplitOrientation::Vertical),
            ));
        }
        entries.push(Entry::cmd(
            "Split below…",
            "Choose a session or checkout to open below",
            None,
            "split pane horizontal rows stacked project worktree",
            Action::ChooseSplit(SplitOrientation::Horizontal),
        ));
    }
    if !l.split.is_open()
        || l.app.selected.is_none()
        || !matches!(l.panels.screen, Screen::Conversation | Screen::Overview)
    {
        return;
    }
    if l.split.is_visible(width) && l.split.offscreen(width).next().is_some() {
        entries.push(Entry::cmd(
            "Rotate split panes",
            "Cycle off-screen split panes back into view",
            Some("⌥⌘]"),
            "rotate cycle deck split panes",
            Action::RotateSplit,
        ));
    }
    if l.split.can_toggle(width) {
        entries.push(Entry::cmd(
            "Toggle split orientation",
            "Switch between vertical and horizontal split",
            None,
            "split vertical horizontal orientation",
            Action::ToggleSplitOrientation,
        ));
    }
    entries.push(Entry::cmd(
        "Close split pane",
        "Close the secondary split pane",
        None,
        "unsplit single pane",
        Action::CloseSplit,
    ));
}

pub(super) fn session_allowed(l: &Live, id: &FeedSession) -> bool {
    matches!(id, FeedSession::Local(i) if Some(*i) != l.app.selected
        && !l.app.sessions[*i].archived()
        && !l.app.project_is_closed(&l.app.sessions[*i].scope.project))
}

pub(super) fn checkout_allowed(l: &Live, path: &str) -> bool {
    l.app
        .selected
        .is_some_and(|i| l.app.sessions[i].scope.project != path)
}

/// Keep an existing layout, or choose one which can actually fit the window.
pub(super) fn shortcut(l: &Live, action: &Action) -> Option<SplitOrientation> {
    if l.panels.screen != Screen::Conversation
        || l.app.selected.is_none()
        || !SplitOrientation::Horizontal.fits(l.window_width.get())
    {
        return None;
    }
    match action {
        Action::Overview => {}
        Action::SelectSession(id) if session_allowed(l, id) => {}
        Action::SelectCheckout(path) if checkout_allowed(l, path) => {}
        Action::Review { .. } if SplitOrientation::Vertical.fits(l.window_width.get()) => {
            return Some(SplitOrientation::Vertical);
        }
        _ => return None,
    }
    Some(if l.split.orientation.fits(l.window_width.get()) {
        l.split.orientation
    } else {
        SplitOrientation::Horizontal
    })
}

pub(super) fn open(
    s: &mut Workspace,
    action: Action,
    orientation: SplitOrientation,
    tx: &mut rune::Tx,
) {
    let Some(fallback) = shortcut(live(s), &action) else {
        return;
    };
    let orientation = if orientation.fits(live(s).window_width.get()) {
        orientation
    } else {
        fallback
    };
    match action {
        Action::Overview => crate::overview::open_split(s, orientation, tx),
        Action::SelectSession(FeedSession::Local(i)) => split::open_session(s, i, orientation),
        Action::SelectCheckout(path) => split::open_checkout(s, &path, orientation),
        Action::Review { project, url } => {
            crate::panels::open_review(s, project, url);
            split::open_review(s);
            crate::panels::restore_review(s, tx);
        }
        _ => unreachable!(),
    }
}

pub(crate) fn choose_split(s: &mut Workspace, orientation: SplitOrientation, tx: &mut rune::Tx) {
    live_mut(s)
        .panels
        .open_palette(super::State::new(super::Mode::Split(orientation)));
    super::search_changed(s, tx);
    tx.focus_when_shown("palette-search", false);
}

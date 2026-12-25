//! Session navigation history behind the titlebar's back and forward buttons.

use crate::Workspace;
use caelum_core::application::{FeedSession, Workspace as Application};

const LIMIT: usize = 32;

#[derive(Default)]
pub(crate) struct SessionHistory {
    entries: Vec<FeedSession>,
    cursor: usize,
    // Home clears the selection, but isn't itself a conversation history entry.
    detached: bool,
}

impl SessionHistory {
    pub(crate) fn leave_conversation(&mut self) {
        self.detached = true;
    }

    pub(crate) fn record(&mut self, entry: FeedSession) {
        self.detached = false;
        if self.entries.get(self.cursor) == Some(&entry) {
            return;
        }
        if !self.entries.is_empty() && self.cursor + 1 < self.entries.len() {
            self.entries.truncate(self.cursor + 1);
        }
        self.entries.push(entry);
        if self.entries.len() > LIMIT {
            self.entries.remove(0);
        }
        self.cursor = self.entries.len().saturating_sub(1);
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.cursor > 0 || (self.detached && !self.entries.is_empty())
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    pub(crate) fn step_back(&mut self) -> Option<FeedSession> {
        if !self.can_go_back() {
            return None;
        }
        if self.detached {
            self.detached = false;
        } else {
            self.cursor -= 1;
        }
        self.entries.get(self.cursor).cloned()
    }

    pub(crate) fn step_forward(&mut self) -> Option<FeedSession> {
        if !self.can_go_forward() {
            return None;
        }
        self.detached = false;
        self.cursor += 1;
        self.entries.get(self.cursor).cloned()
    }

    /// Rewrite the current position without discarding the branch around it: a remembered
    /// Boat link that now resolves inline keeps its forward entry when Back reaches it.
    pub(crate) fn replace_current(&mut self, entry: FeedSession) {
        if let Some(current) = self.entries.get_mut(self.cursor) {
            *current = entry;
        }
    }

    /// Forget positions that no longer exist, keeping the cursor on the same entry by
    /// position, not by value: A → B → A must keep the first A and its forward branch.
    pub(crate) fn retain(&mut self, mut valid: impl FnMut(&FeedSession) -> bool) {
        let cursor = self.cursor;
        let mut position = 0;
        let mut before = 0;
        self.entries.retain(|entry| {
            let keep = valid(entry);
            if keep && position < cursor {
                before += 1;
            }
            position += 1;
            keep
        });
        self.cursor = before.min(self.entries.len().saturating_sub(1));
    }
}

/// A recorded position stays navigable only while the conversation behind it is open.
pub(crate) fn is_open(app: &Application, entry: &FeedSession) -> bool {
    match entry {
        FeedSession::Local(index) => app
            .sessions
            .get(*index)
            .is_some_and(|session| !session.forgotten() && !session.archived()),
        FeedSession::Vm(link) => app.can_open_vm_thread(link),
    }
}

fn step(s: &mut Workspace, back: bool) -> Option<FeedSession> {
    let live = s.live.as_mut()?;
    let app = &live.app;
    live.panels.history.retain(|entry| is_open(app, entry));
    let entry = if back {
        live.panels.history.step_back()
    } else {
        live.panels.history.step_forward()
    }?;
    if let FeedSession::Vm(link) = &entry
        && let Some(index) = app.local_for_vm_thread(link)
    {
        let local = FeedSession::Local(index);
        live.panels.history.replace_current(local.clone());
        return Some(local);
    }
    Some(entry)
}

pub(crate) fn back(s: &mut Workspace) {
    let Some(entry) = step(s, true) else {
        return;
    };
    crate::live::select_history(s, &entry);
}

pub(crate) fn forward(s: &mut Workspace) {
    let Some(entry) = step(s, false) else {
        return;
    };
    crate::live::select_history(s, &entry);
}

#[cfg(test)]
mod tests {
    use super::SessionHistory;
    use caelum_core::application::FeedSession;

    fn record(history: &mut SessionHistory, index: usize) {
        history.record(FeedSession::Local(index));
    }

    #[test]
    fn stepping_back_keeps_forward_entries() {
        let mut history = SessionHistory::default();
        for index in [0, 2, 5] {
            record(&mut history, index);
        }
        assert_eq!(history.step_back(), Some(FeedSession::Local(2)));
        assert_eq!(history.step_back(), Some(FeedSession::Local(0)));
        assert_eq!(history.step_forward(), Some(FeedSession::Local(2)));
        assert_eq!(history.step_forward(), Some(FeedSession::Local(5)));
        assert_eq!(history.step_forward(), None);
    }

    #[test]
    fn a_new_selection_after_back_discards_the_old_forward_branch() {
        let mut history = SessionHistory::default();
        for index in [0, 2, 5] {
            record(&mut history, index);
        }
        assert_eq!(history.step_back(), Some(FeedSession::Local(2)));
        record(&mut history, 7);
        assert!(!history.can_go_forward());
        assert_eq!(history.step_back(), Some(FeedSession::Local(2)));
    }

    #[test]
    fn repeated_history_values_keep_their_position_and_forward_branch() {
        let mut history = SessionHistory::default();
        for index in [0, 1, 0] {
            record(&mut history, index);
        }
        assert_eq!(history.step_back(), Some(FeedSession::Local(1)));
        assert_eq!(history.step_back(), Some(FeedSession::Local(0)));
        history.retain(|_| true);
        assert!(history.can_go_forward());
        assert_eq!(history.step_forward(), Some(FeedSession::Local(1)));
        assert_eq!(history.step_forward(), Some(FeedSession::Local(0)));
        assert!(!history.can_go_forward());
    }

    #[test]
    fn replacing_a_remembered_vm_entry_keeps_the_forward_branch() {
        use caelum_core::remote::VmLink;

        let mut history = SessionHistory::default();
        record(&mut history, 0);
        let link = FeedSession::Vm(VmLink {
            checkout: "checkout".into(),
            thread: "thread".into(),
        });
        history.record(link.clone());
        record(&mut history, 2);
        assert_eq!(history.step_back(), Some(link));
        history.replace_current(FeedSession::Local(7));
        assert_eq!(
            history.entries,
            [
                FeedSession::Local(0),
                FeedSession::Local(7),
                FeedSession::Local(2)
            ]
        );
        assert!(history.can_go_forward());
        assert_eq!(history.step_forward(), Some(FeedSession::Local(2)));
    }

    #[test]
    fn retain_skips_forgotten_entries_without_moving_the_cursor_to_another_value() {
        let mut history = SessionHistory::default();
        for index in [0, 1, 2] {
            record(&mut history, index);
        }
        assert_eq!(history.step_back(), Some(FeedSession::Local(1)));
        history.retain(|entry| *entry != FeedSession::Local(1));
        assert_eq!(
            history.entries,
            [FeedSession::Local(0), FeedSession::Local(2)]
        );
        assert!(history.can_go_back());
        assert_eq!(history.step_back(), Some(FeedSession::Local(0)));
        assert!(history.can_go_forward());
        assert_eq!(history.step_forward(), Some(FeedSession::Local(2)));
    }
}

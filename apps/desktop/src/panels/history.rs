//! Session navigation history behind the titlebar's back and forward buttons.

use crate::Workspace;

const LIMIT: usize = 32;

#[derive(Default)]
pub(crate) struct SessionHistory {
    entries: Vec<usize>,
    cursor: usize,
}

impl SessionHistory {
    pub(crate) fn record(&mut self, index: usize) {
        if self.entries.get(self.cursor) == Some(&index) {
            return;
        }
        if !self.entries.is_empty() && self.cursor + 1 < self.entries.len() {
            self.entries.truncate(self.cursor + 1);
        }
        self.entries.push(index);
        if self.entries.len() > LIMIT {
            self.entries.remove(0);
        }
        self.cursor = self.entries.len().saturating_sub(1);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    pub(crate) fn step_back(&mut self) -> Option<usize> {
        if !self.can_go_back() {
            return None;
        }
        self.cursor -= 1;
        self.entries.get(self.cursor).copied()
    }

    pub(crate) fn step_forward(&mut self) -> Option<usize> {
        if !self.can_go_forward() {
            return None;
        }
        self.cursor += 1;
        self.entries.get(self.cursor).copied()
    }

    /// Forget positions that no longer exist, keeping the cursor on the same entry by
    /// position, not by value: A → B → A must keep the first A and its forward branch.
    pub(crate) fn retain(&mut self, mut valid: impl FnMut(usize) -> bool) {
        let cursor = self.cursor;
        let mut entries = Vec::with_capacity(self.entries.len());
        let mut cursor_at = None;
        let mut before = 0;
        for (position, &index) in self.entries.iter().enumerate() {
            if !valid(index) {
                continue;
            }
            if position < cursor {
                before += 1;
            } else if position == cursor {
                cursor_at = Some(entries.len());
            }
            entries.push(index);
        }
        self.entries = entries;
        self.cursor = cursor_at
            .unwrap_or(before)
            .min(self.entries.len().saturating_sub(1));
    }
}

pub(crate) fn back(s: &mut Workspace) {
    let Some(index) = s
        .live
        .as_mut()
        .and_then(|live| live.panels.history.step_back())
    else {
        return;
    };
    crate::live::select_history(s, index);
}

pub(crate) fn forward(s: &mut Workspace) {
    let Some(index) = s
        .live
        .as_mut()
        .and_then(|live| live.panels.history.step_forward())
    else {
        return;
    };
    crate::live::select_history(s, index);
}

#[cfg(test)]
mod tests {
    use super::SessionHistory;

    #[test]
    fn stepping_back_keeps_forward_entries() {
        let mut history = SessionHistory::default();
        for index in [0, 2, 5] {
            history.record(index);
        }
        assert_eq!(history.step_back(), Some(2));
        assert_eq!(history.step_back(), Some(0));
        assert_eq!(history.step_forward(), Some(2));
        assert_eq!(history.step_forward(), Some(5));
        assert_eq!(history.step_forward(), None);
    }

    #[test]
    fn a_new_selection_after_back_discards_the_old_forward_branch() {
        let mut history = SessionHistory::default();
        for index in [0, 2, 5] {
            history.record(index);
        }
        assert_eq!(history.step_back(), Some(2));
        history.record(7);
        assert!(!history.can_go_forward());
        assert_eq!(history.step_back(), Some(2));
    }

    #[test]
    fn repeated_history_values_keep_their_position_and_forward_branch() {
        let mut history = SessionHistory::default();
        for index in [0, 1, 0] {
            history.record(index);
        }
        assert_eq!(history.step_back(), Some(1));
        assert_eq!(history.step_back(), Some(0));
        history.retain(|_| true);
        assert!(history.can_go_forward());
        assert_eq!(history.step_forward(), Some(1));
        assert_eq!(history.step_forward(), Some(0));
        assert!(!history.can_go_forward());
    }

    #[test]
    fn retain_skips_forgotten_entries_without_moving_the_cursor_to_another_value() {
        let mut history = SessionHistory::default();
        for index in [0, 1, 2] {
            history.record(index);
        }
        assert_eq!(history.step_back(), Some(1));
        history.retain(|index| index != 1);
        assert_eq!(history.entries, [0, 2]);
        assert!(history.can_go_back());
        assert_eq!(history.step_back(), Some(0));
        assert!(history.can_go_forward());
        assert_eq!(history.step_forward(), Some(2));
    }
}

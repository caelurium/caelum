//! Brief, local acknowledgement for copy controls.

use std::time::Duration;

use rune::Tx;
use rune_kit::{IconButton, IconButtonVariant, glyphs};

use crate::Workspace;

const HOLD_SECONDS: f64 = 1.5;

/// The one control that most recently copied, and when its acknowledgement ends.
#[derive(Default)]
pub(crate) struct Feedback {
    active: Option<(String, f64)>,
}

impl Feedback {
    pub(crate) fn is_active(&self, key: &str, now: f64) -> bool {
        self.active
            .as_ref()
            .is_some_and(|(active, until)| active == key && now < *until)
    }

    fn mark(&mut self, key: String, now: f64) {
        self.active = Some((key, now + HOLD_SECONDS));
    }

    /// Clear a finished acknowledgement, reporting whether the view must draw again.
    pub(crate) fn expire(&mut self, now: f64) -> bool {
        if self.active.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.active = None;
            true
        } else {
            false
        }
    }
}

/// A copy control that briefly becomes a check mark after a successful copy.
pub(crate) fn button(s: &Workspace, key: &str, label: &str) -> IconButton {
    if s.copy_feedback.is_active(key, s.clock) {
        crate::quiet_button(&glyphs::CHECK, "Copied").variant(IconButtonVariant::Ghost)
    } else {
        crate::quiet_button(&glyphs::COPY, label)
    }
}

/// Copy text and acknowledge the control identified by `key`.
pub(crate) fn text(
    s: &mut Workspace,
    tx: &mut Tx,
    key: impl Into<String>,
    value: impl Into<String>,
) {
    tx.copy(value);
    s.copy_feedback.mark(key.into(), tx.clock());
    tx.wake_after(Duration::from_secs_f64(HOLD_SECONDS));
}

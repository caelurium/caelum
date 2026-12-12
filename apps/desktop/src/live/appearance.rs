//! Live appearance lifecycle: font slots, draft adoption and density re-anchoring.

use super::Live;
use rune::Tx;

impl Live {
    /// Keep the runtime's sans/mono slots and the appearance editors in step with
    /// preferences. A density change re-anchors both visible transcripts first.
    pub(super) fn sync_appearance(&mut self, tx: &mut Tx) -> bool {
        crate::panels::sync_appearance(&mut self.panels.appearance, &self.app.preferences);
        if self.density_applied != self.app.preferences.density {
            self.density_anchor.borrow_mut().clear();
            self.density_hidden =
                self.panels.route_screen() == Some(crate::panels::Screen::Settings);
            self.density_applied = self.app.preferences.density;
            self.density_reanchor = true;
        } else if self.density_reanchor
            && !(self.density_hidden
                && self.panels.route_screen() == Some(crate::panels::Screen::Settings)
                && self.density_anchor.borrow().is_empty())
        {
            let mut marks = std::mem::take(&mut *self.density_anchor.borrow_mut());
            if marks.is_empty() && self.density_hidden {
                marks = self.reading_anchor.borrow().clone();
            }
            for mark in marks {
                self.park_reading(mark);
            }
            self.settle_density_reading();
            self.density_reanchor = false;
            self.density_hidden = false;
        }
        let fonts = crate::theme::font_families(&self.app.preferences);
        if self.fonts_applied.as_ref() != Some(&fonts) {
            tx.set_font_families(&fonts.0, &fonts.1);
            self.fonts_applied = Some(fonts);
        }
        false
    }

    fn current_reading_marks(&self) -> Vec<super::reading::Bookmark> {
        let mut marks = Vec::new();
        if let Some(index) = self.app.selected
            && let Some(mark) = self.reading_bookmark_for("live", index)
        {
            marks.push(mark);
        }
        if let Some(index) = self.last_secondary
            && let Some(mark) = self.reading_bookmark_for("split", index)
        {
            marks.push(mark);
        }
        marks
    }

    /// Runs inside the view build, where the old frame's layout is still readable.
    pub(super) fn capture_density_anchor(&self) {
        let current = self.current_reading_marks();
        if !self.density_reanchor {
            // A resize may lay out the workspace more than once before poll.
            // Keep the last readable frame until the disappearing pane is parked.
            if self.last_secondary.is_some()
                && self.last_secondary != self.secondary_session()
                && !current.iter().any(|m| m.prefix == "split")
            {
                return;
            }
            *self.reading_anchor.borrow_mut() = current;
            return;
        }
        if !self.density_anchor.borrow().is_empty() {
            return;
        }
        // Full-window Settings unmounts the transcripts before density changes. The last
        // visible transcript frame's anchors are the only readable position then.
        let marks = if current.is_empty() && self.density_hidden {
            self.reading_anchor.borrow().clone()
        } else {
            current
        };
        if !marks.is_empty() {
            *self.density_anchor.borrow_mut() = marks;
        }
    }

    fn settle_density_reading(&mut self) {
        for (prefix, owner) in [
            ("live", self.app.selected),
            ("split", self.secondary_session()),
        ] {
            if let Some(index) = owner
                && let Some(mark) = self
                    .reading
                    .get_mut(index)
                    .and_then(|p| p.bookmark.as_mut())
                && mark.prefix == prefix
            {
                mark.settled = true;
            }
        }
    }
}

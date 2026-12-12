use super::Live;
use crate::Workspace;
use rune::{El, ScrollPos, Tx, col, icon, row, text};
use rune_kit::{Kit, glyphs};
use std::{cell::Cell, rc::Rc};

pub(super) fn set_far_from_bottom(s: &mut Workspace, index: usize, far: bool) -> bool {
    let Some(place) = s.live.as_mut().and_then(|l| l.reading.get_mut(index)) else {
        return false;
    };
    if place.far_from_bottom == far {
        return false;
    }
    place.far_from_bottom = far;
    true
}

#[allow(clippy::too_many_arguments)]
pub(super) fn wrap_with_jump(
    body: El,
    transcript_key: String,
    prefix: &str,
    index: usize,
    far_from_bottom: bool,
    working: bool,
    bottom: f32,
    k: &Kit,
) -> El {
    let pill = far_from_bottom.then(|| {
        let label = if working { "New activity" } else { "Latest" };
        let pill_w = if working { 116.0 } else { 82.0 };
        let left =
            rune::memo::window_layout(&transcript_key).map(|r| ((r[2] - pill_w) / 2.0).max(12.0));
        k.interactive(
            row()
                .w(pill_w)
                .h(30.0)
                .center()
                .gap(5.0)
                .radius(999.0)
                .fill(k.c.layer_02)
                .border(1.0, k.c.border_base)
                .child(icon(&glyphs::CHEVRON_DOWN, 12.0).color(k.c.icon_muted))
                .child(text(label).font(k.ty.small_medium).color(k.c.text_base)),
        )
        .key(format!("{prefix}-jump-latest-{index}"))
        .role("button")
        .label(format!("Jump to {label}"))
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press_tx(move |_: &mut Workspace, tx| tx.scroll_to_bottom(transcript_key.clone()))
        .transition(rune::Transition::offset(0.0, 6.0).combined(rune::Transition::opacity()))
        .transition_motion(
            rune::Curve::tween(0.14, rune::Easing::EASE_OUT),
            rune::Curve::tween(0.10, rune::Easing::EASE_IN),
        )
        .pin(left, left.is_none().then_some(20.0), None, Some(bottom))
    });
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(body)
        .children(pill)
}

#[derive(Clone)]
pub(crate) struct Bookmark {
    pub(super) prefix: &'static str,
    pub(super) owner: usize,
    pub(super) entry: String,
    pub(super) inset: f32,
    pub(super) settled: bool,
}

pub(super) struct Place {
    pub(super) position: Rc<Cell<ScrollPos>>,
    pub(super) far_from_bottom: bool,
    pub(super) bookmark: Option<Bookmark>,
}

impl Place {
    pub(super) fn new(offset: f32) -> Self {
        let mut position = ScrollPos::default();
        if offset >= 0.0 {
            position.offset[1] = offset;
            position.max[1] = offset + 10.0;
        }
        Self {
            position: Rc::new(Cell::new(position)),
            far_from_bottom: false,
            bookmark: None,
        }
    }
}

impl Live {
    pub(crate) fn reveal_entry(&mut self, index: usize, id: &str, tx: &mut Tx) {
        self.panels.clear_routes();
        self.panels.screen = crate::panels::Screen::Conversation;
        let secondary = self.app.selected != Some(index)
            && self.split.is_visible(self.window_width.get())
            && self.split.visible_secondary() == Some(&crate::split::SecondaryPane::Session(index));
        let prefix = if secondary {
            self.split.active = crate::split::ActivePane::Secondary;
            "split"
        } else {
            self.app.select(index);
            self.split.active = crate::split::ActivePane::Primary;
            "live"
        };
        self.focus();
        tx.scroll_center_in_instant(
            format!("{prefix}-transcript-{index}"),
            format!("{prefix}-entry-{index}-{id}"),
        );
    }

    pub(crate) fn reading_position(&self, index: usize) -> ScrollPos {
        self.reading[index].position.get()
    }

    pub(crate) fn reading_bookmark_for(
        &self,
        prefix: &'static str,
        owner: usize,
    ) -> Option<Bookmark> {
        let position = self.reading.get(owner)?.position.get();
        if position.offset[1] >= position.max[1] - 1.0 {
            return None;
        }
        let viewport = rune::memo::window_layout(&format!("{prefix}-transcript-{owner}"));
        self.visible_entries_for(prefix)
            .iter()
            .filter(|(i, _)| *i == owner)
            .filter_map(|(_, id)| {
                let rect = rune::memo::window_layout(&format!("{prefix}-entry-{owner}-{id}"))?;
                let viewport = viewport?;
                let inset = rect[1] - viewport[1];
                (inset < viewport[3] && inset + rect[3] > 0.0).then_some((
                    inset.abs(),
                    Bookmark {
                        prefix,
                        owner,
                        entry: id.clone(),
                        inset,
                        settled: false,
                    },
                ))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, mark)| mark)
    }

    fn visible_entries_for(
        &self,
        prefix: &'static str,
    ) -> &std::collections::HashSet<(usize, String)> {
        if prefix == "split" {
            &self.secondary_visible_entries
        } else {
            &self.visible_entries
        }
    }

    pub(crate) fn park_reading(&mut self, mark: Bookmark) {
        let owner = mark.owner;
        if let Some(place) = self.reading.get_mut(owner) {
            place.bookmark = Some(mark);
        }
    }

    pub(crate) fn park_visible_reading(&mut self) {
        for mark in self.reading_anchor.take() {
            self.park_reading(mark);
        }
    }

    pub(crate) fn clear_visible_entries(&mut self) {
        self.visible_entries.clear();
        self.secondary_visible_entries.clear();
    }

    pub(crate) fn restore_reading(&self, index: usize, tx: &mut Tx) {
        let prefix = if self.secondary_session() == Some(index) {
            "split"
        } else {
            "live"
        };
        self.restore_reading_for(prefix, index, tx);
    }

    fn restore_reading_for(&self, prefix: &'static str, index: usize, tx: &mut Tx) {
        if let Some(mark) = self.reading[index]
            .bookmark
            .as_ref()
            .filter(|mark| mark.prefix == prefix)
            && self.app.sessions[index]
                .conversation
                .entries
                .iter()
                .find(|e| e.id == mark.entry)
                .is_some_and(caelum_core::application::presentation::entry_visible)
        {
            let row = format!("{}-entry-{index}-{}", mark.prefix, mark.entry);
            tx.scroll_center_in_instant(format!("{}-transcript-{index}", mark.prefix), &row);
            tx.scroll_key_to(row, mark.inset);
        } else {
            let position = self.reading_position(index);
            let key = format!("{prefix}-transcript-{index}");
            if position.offset[1] >= position.max[1] - 1.0 {
                tx.scroll_to_bottom_instant(key);
            } else {
                tx.scroll_to_y(key, position.offset[1]);
            }
        }
    }

    pub(crate) fn enter_transcript(&mut self, prefix: &'static str, index: usize, tx: &mut Tx) {
        if let Some(mark) = &mut self.reading[index].bookmark {
            mark.prefix = prefix;
        }
        self.restore_reading_for(prefix, index, tx);
        if let Some(mark) = &mut self.reading[index].bookmark {
            mark.settled = true;
        }
    }

    pub(super) fn settle_reading(&mut self, tx: &mut Tx) -> bool {
        let mut settled = false;
        if self.panels.screen == crate::panels::Screen::Conversation
            && let Some(index) = self.app.selected
        {
            settled |= self.settle_place("live", index, tx);
        }
        if let Some(index) = self.secondary_session() {
            settled |= self.settle_place("split", index, tx);
        }
        settled
    }

    fn settle_place(&mut self, prefix: &'static str, index: usize, tx: &mut Tx) -> bool {
        let Some(mark) = self.reading.get(index).and_then(|p| p.bookmark.as_ref()) else {
            return false;
        };
        if !mark.settled || mark.prefix != prefix {
            return false;
        }
        if !self
            .visible_entries_for(prefix)
            .contains(&(index, mark.entry.clone()))
        {
            return false;
        }
        if let Some(mark) = self.reading[index].bookmark.take()
            && self.app.sessions[index]
                .conversation
                .entries
                .iter()
                .find(|e| e.id == mark.entry)
                .is_some_and(caelum_core::application::presentation::entry_visible)
        {
            let row = format!("{prefix}-entry-{index}-{}", mark.entry);
            tx.scroll_key_to(row, mark.inset);
            return true;
        }
        false
    }
}

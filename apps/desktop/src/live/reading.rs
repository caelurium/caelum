use super::Live;
use crate::Workspace;
use caelum_core::application::FeedSession;
use rune::{El, ScrollPos, Tx, col, icon, row, text};
use rune_kit::{Kit, glyphs};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type Rect = rune::Live<[f32; 4]>;
pub(super) type FrameSlot = Rc<RefCell<Option<Rc<ScrollFrame>>>>;

// Only the mounted virtual window of each scrolling pane is retained.
pub(crate) struct ScrollFrame {
    owner: FeedSession,
    pub(super) viewport: Rect,
    rows: RefCell<Vec<(String, Rect)>>,
}

impl ScrollFrame {
    pub(super) fn new(owner: FeedSession, pos: ScrollPos) -> Option<Rc<Self>> {
        let scrolling = matches!(
            pos.source,
            rune::ScrollSource::Direct
                | rune::ScrollSource::Momentum
                | rune::ScrollSource::EdgeReturn
        );
        // Text can reflow above a stationary reader, too.
        (scrolling || pos.offset[1] < pos.max[1] - 1.).then(|| {
            Rc::new(Self {
                owner,
                viewport: Rect::new([0.; 4]),
                rows: RefCell::default(),
            })
        })
    }

    pub(crate) fn row(&self, id: String, body: El) -> El {
        let rect = Rect::new([0.; 4]);
        let body = body.drawn_rect_into(&rect);
        self.rows.borrow_mut().push((id, rect));
        body
    }

    fn bookmark(&self, prefix: &'static str) -> Option<Bookmark> {
        let [_, top, _, height] = self.viewport.get();
        self.rows
            .borrow()
            .iter()
            .filter_map(|(id, rect)| {
                let [_, y, _, h] = rect.get();
                let inset = y - top;
                (h > 0. && inset < height && inset + h > 0.).then_some((id, inset))
            })
            .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .map(|(id, inset)| Bookmark {
                prefix,
                owner: self.owner.clone(),
                entry: id.clone(),
                inset,
                settled: false,
            })
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn wrap_with_jump(
    body: El,
    live: &Live,
    prefix: &'static str,
    owner: FeedSession,
    far_from_bottom: bool,
    working: bool,
    bottom: f32,
    k: &Kit,
) -> El {
    let pill = far_from_bottom.then(|| {
        let index = match &owner {
            FeedSession::Local(i) => i.to_string(),
            FeedSession::Vm(link) => link.thread.clone(),
        };
        let transcript_key = format!("{prefix}-transcript-{index}");
        let marker = live.catchup.get(&owner);
        let activity = marker.map_or(working, |m| !m.reached);
        let label = if activity { "New activity" } else { "Latest" };
        let pill_w = if activity { 116.0 } else { 82.0 };
        jump_button(&transcript_key, label, pill_w, bottom, k)
            .key(format!("{prefix}-jump-latest-{index}"))
            .label(format!("Jump to {label}"))
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                let catchup = &mut super::live_mut(s).catchup;
                if let Some(mark) = catchup.get(&owner).filter(|m| !m.reached) {
                    mark.jump(prefix, &owner, tx);
                } else {
                    catchup.clear(&owner);
                    tx.scroll_to_bottom(transcript_key.clone());
                }
            })
    });
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(body)
        .children(pill)
}

pub(crate) fn jump_button(viewport: &str, label: &str, width: f32, bottom: f32, k: &Kit) -> El {
    let left = rune::memo::window_layout(viewport).map(|r| ((r[2] - width) / 2.).max(12.));
    k.interactive(
        row()
            .w(width)
            .h(30.)
            .center()
            .gap(5.)
            .radius(999.)
            .fill(k.c.layer_02)
            .border(1., k.c.border_base)
            .child(icon(&glyphs::CHEVRON_DOWN, 12.).color(k.c.icon_muted))
            .child(text(label).font(k.ty.small_medium).color(k.c.text_base)),
    )
    .role("button")
    .label(label)
    .focusable(true)
    .focus_ring(1.5, 0., k.c.border_focus)
    .transition(rune::Transition::offset(0., 6.).combined(rune::Transition::opacity()))
    .transition_motion(
        rune::Curve::tween(0.14, rune::Easing::EASE_OUT),
        rune::Curve::tween(0.10, rune::Easing::EASE_IN),
    )
    .pin(left, left.is_none().then_some(20.), None, Some(bottom))
}

#[derive(Clone)]
pub(crate) struct Bookmark {
    pub(super) prefix: &'static str,
    pub(super) owner: FeedSession,
    pub(super) entry: String,
    pub(super) inset: f32,
    pub(super) settled: bool,
}

#[derive(Default)]
pub(crate) struct Place {
    pub(super) position: Rc<Cell<ScrollPos>>,
    pub(super) far_from_bottom: bool,
    pub(super) bookmark: Option<Bookmark>,
}

impl Place {
    pub(crate) fn restore_thread(
        &self,
        thread: &str,
        lines: &[caelum_core::remote::Line],
        caught_up: bool,
        tx: &mut Tx,
    ) {
        let key = format!("remote-transcript-{thread}");
        if let Some(mark) = &self.bookmark
            && lines
                .iter()
                .enumerate()
                .any(|(i, line)| crate::remote::line_key(line, i) == mark.entry)
        {
            let row = format!("remote-line-{thread}-{}", mark.entry);
            tx.scroll_center_in_instant(key, &row);
            tx.scroll_key_to(row, mark.inset);
        } else {
            self.restore(key, caught_up, tx);
        }
    }

    pub(crate) fn current(&self) -> ScrollPos {
        self.position.get()
    }

    pub(crate) fn restore(&self, key: String, caught_up: bool, tx: &mut Tx) {
        let position = self.current();
        if position.offset[1] < position.max[1] - 1.0 {
            tx.scroll_to_y(key, position.offset[1]);
        } else if caught_up {
            tx.scroll_to_bottom_instant(key);
        }
    }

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
        // Reading window_layout during wheel input makes every scroll tick
        // rebuild the workspace. Rune updates drawn rects without a commit.
        let frame = self.scroll_frames[usize::from(prefix == "split")].borrow();
        if let Some(frame) = frame
            .as_ref()
            .filter(|f| f.owner == FeedSession::Local(owner))
        {
            return frame.bookmark(prefix);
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
                        owner: FeedSession::Local(owner),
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
        let place = match &mark.owner {
            FeedSession::Local(i) => self.reading.get_mut(*i),
            FeedSession::Vm(link) => self.remote.reading_place_mut(&link.thread),
        };
        if let Some(place) = place {
            place.bookmark = Some(mark);
        }
    }

    pub(super) fn take_reading_anchors(&self) -> Vec<Bookmark> {
        let mut marks = self.reading_anchor.take();
        for (prefix, slot) in ["live", "split"].into_iter().zip(&self.scroll_frames) {
            let Some(frame) = slot.take() else { continue };
            marks.retain(|mark| mark.prefix != prefix);
            let Some(pos) = (match &frame.owner {
                FeedSession::Local(i) => self.reading.get(*i).map(Place::current),
                FeedSession::Vm(link) => self.remote.reading(&link.thread),
            }) else {
                continue;
            };
            if pos.offset[1] < pos.max[1] - 1.
                && let Some(mark) = frame.bookmark(prefix)
            {
                marks.push(mark);
            }
        }
        marks
    }

    pub(crate) fn park_visible_reading(&mut self) {
        for mark in self.take_reading_anchors() {
            self.park_reading(mark);
        }
    }

    pub(crate) fn park_thread_reading(&mut self) {
        let mut frame = self.scroll_frames[0].borrow_mut();
        if let Some(FeedSession::Vm(link)) = frame.as_ref().map(|f| &f.owner)
            && let Some(place) = self.remote.reading_place_mut(&link.thread)
        {
            let pos = place.current();
            if let Some(frame) = frame.take() {
                place.bookmark = if pos.offset[1] < pos.max[1] - 1. {
                    frame.bookmark("remote")
                } else {
                    None
                };
            }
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
            let key = format!("{prefix}-transcript-{index}");
            self.reading[index].restore(
                key,
                self.catchup.local(index).is_none_or(|mark| mark.reached),
                tx,
            );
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

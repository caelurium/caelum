use std::{
    collections::{HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    ops::Range,
};

use caelum_core::application::{EntryKind, FeedSession};
use rune::{El, ScrollSpec, TextEdit, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, math};

use crate::ui::Button;
use crate::{Workspace, theme, ui};

mod timeline;
use timeline::timeline_row;

pub(crate) mod work_fold;
use work_fold::{Row as FoldedRow, dismissible_notice};

use super::{live, live_mut, open_project};

const SUBAGENT: &str = "subagent";

pub fn transcript(s: &Workspace, k: &Kit, reduced: bool, padding: f32, layers: &mut Vec<El>) -> El {
    if live(s).panels.screen == crate::panels::Screen::Review {
        return crate::panels::view(s, k, layers);
    }
    let live = live(s);
    if let Some(owner) = live.app.selected_feed_session() {
        return render(s, k, owner, reduced, padding, false);
    }
    let mut content = col()
        .w_full()
        .max_w(theme::READING_WIDTH)
        .px(padding)
        .py(24.0)
        .gap(24.0);
    if let Some(error) = live.app.persistence_error() {
        content = content.child(text(error).font(k.ty.ui).color(k.c.text_accent).wrap());
    }
    if let Some(error) = &live.app.error {
        content = content.child(
            ui::selectable(error.clone(), k)
                .font(k.ty.ui)
                .color(k.c.text_accent)
                .wrap(),
        );
    }
    content
        .self_center()
        .justify_center()
        .child(ui::empty("No project open", "", k).py(0.))
        .child(
            Button::new("Open project")
                .variant(ButtonVariant::Contrast)
                .on_press_tx(open_project)
                .build(k)
                .self_center()
                .key("welcome-open"),
        )
        .grow(1.0)
}

pub fn transcript_for(
    s: &Workspace,
    k: &Kit,
    index: usize,
    reduced: bool,
    padding: f32,
    split: bool,
) -> El {
    render(s, k, FeedSession::Local(index), reduced, padding, split)
}

fn render(
    s: &Workspace,
    k: &Kit,
    owner: FeedSession,
    reduced: bool,
    padding: f32,
    split: bool,
) -> El {
    let l = live(s);
    let working = owner.working(&l.app);
    let (prefix, key, place) = match &owner {
        FeedSession::Local(index) => (
            if split { "split" } else { "live" },
            index.to_string(),
            l.reading.get(*index),
        ),
        FeedSession::Vm(link) => (
            "remote",
            link.thread.clone(),
            l.remote.reading_place(&link.thread),
        ),
    };
    let key = format!("{prefix}-transcript-{key}");
    let mut viewport = super::selection::observe(viewport(split), key, owner.clone(), split);
    let frame = place.and_then(|p| super::reading::ScrollFrame::new(owner.clone(), p.current()));
    if let Some(place) = place {
        let position = place.position.clone();
        let slot = l.scroll_frames[usize::from(split)].clone();
        let drawn = frame.clone();
        let target = owner.clone();
        viewport = viewport
            .on_scroll_offset(move |p| {
                position.set(p);
                // Bookmark only drawn rows, not intermediate layouts during text reflow.
                slot.replace(drawn.clone());
            })
            .on_far_from_bottom_if(160., None, move |s: &mut Workspace, far| {
                let l = live_mut(s);
                let place = match &target {
                    FeedSession::Local(i) => l.reading.get_mut(*i),
                    FeedSession::Vm(link) => l.remote.reading_place_mut(&link.thread),
                };
                place.is_some_and(|p| std::mem::replace(&mut p.far_from_bottom, far) != far)
            });
    }
    if let Some(frame) = &frame {
        viewport = viewport.drawn_rect_into(&frame.viewport);
    }
    let rows = match &owner {
        FeedSession::Local(i) => {
            l.capture_density_anchor();
            session_rows(s, k, *i, reduced, padding, prefix, frame)
        }
        FeedSession::Vm(link) => crate::remote::thread_rows(s, k, link, padding, reduced, frame),
    };
    let mut body = viewport.child(rows);
    if let FeedSession::Local(i) = &owner
        && let Some(rail) = crate::panels::task_rail(s, k, *i, padding, split)
    {
        body = col().w_full().grow(1.).min_h(0.).child(rail).child(body);
    }
    super::reading::wrap_with_jump(
        body,
        l,
        prefix,
        owner,
        place.is_some_and(|p| p.far_from_bottom),
        working,
        (transcript_clearance(l) + 12.).max(16.),
        k,
    )
}

pub(crate) fn subagent_rows(s: &Workspace, k: &Kit, index: usize, reduced: bool) -> El {
    session_rows(s, k, index, reduced, 6., SUBAGENT, None)
}

fn session_rows(
    s: &Workspace,
    k: &Kit,
    index: usize,
    reduced: bool,
    padding: f32,
    prefix: &'static str,
    frame: Option<std::rc::Rc<super::reading::ScrollFrame>>,
) -> El {
    let live = live(s);
    if index >= live.app.sessions.len() {
        return ui::empty(
            "Session unavailable",
            "Close the split pane or select another session.",
            k,
        );
    }
    let embedded = prefix == SUBAGENT;
    let peaceful = live.app.preferences.peaceful_mode;
    let density = theme::density(live.app.preferences.density);
    let session = &live.app.sessions[index];
    let (raw_visible, rows_hash) = live
        .caches
        .rows
        .borrow_mut()
        .get_or_build(index, session, peaceful);
    let (visible, fold_version) = live.caches.folds.borrow_mut().get_or_build(
        index,
        session,
        &raw_visible,
        rows_hash,
        &live.expanded,
        live.app.preferences.group_tool_calls && !peaceful,
    );
    let mut version = DefaultHasher::new();
    fold_version.hash(&mut version);
    density.preset.hash(&mut version);
    // The task pane owns its header, initial delegation and status. Only the
    // conversation panes have a composer, catch-up marker and trailing controls.
    let window = if embedded {
        let start = if session.next_cursor().is_some() {
            0 // Keep the history paging control until the first turn is loaded.
        } else if visible
            .first()
            .is_some_and(|row| session.conversation.entries[row.start()].kind() == EntryKind::User)
        {
            2
        } else {
            1
        };
        start..visible.len() + 1
    } else {
        live.catchup
            .local(index)
            .map(|m| &m.reply)
            .hash(&mut version);
        (transcript_clearance(live).round() as u32).hash(&mut version);
        0..visible.len() + 2
    };
    let start = window.start;
    start.hash(&mut version);
    let keys = visible.clone();
    let rows = visible.clone();
    let kit = k.clone();
    let working = session.working();
    row_window(
        format!("{prefix}-rows-{index}"),
        version.finish(),
        window.len(),
        density.estimated_row_height,
        move |s: &Workspace, row| {
            let row = row + start;
            if row == 0 {
                return format!("{prefix}-header-{index}").into();
            }
            let session = &crate::live::live(s).app.sessions[index];
            match keys.get(row - 1) {
                Some(FoldedRow::FoldedWork { group, .. }) => {
                    format!("{prefix}-fold-row-{index}-{}", group.key).into()
                }
                Some(FoldedRow::Entry(range) | FoldedRow::Step(range)) => {
                    match session.conversation.entries.get(range.start) {
                        Some(entry) => {
                            format!("{prefix}-entry-{index}-{}", session.transcript_id(entry))
                                .into()
                        }
                        None => format!("{prefix}-tail-{index}").into(),
                    }
                }
                None => format!("{prefix}-tail-{index}").into(),
            }
        },
        move |s: &Workspace, row| {
            let row = row + start;
            let item = row.checked_sub(1).and_then(|i| rows.get(i));
            let entries = match item {
                Some(FoldedRow::FoldedWork { group, .. }) => {
                    let app = &crate::live::live(s).app;
                    let session = &app.sessions[index];
                    let running = group
                        .counts
                        .running
                        .filter(|_| working)
                        .and_then(|i| session.conversation.entries.get(i))
                        .map(|entry| crate::activity::group::Running {
                            label: caelum_core::application::presentation::running_step(
                                entry,
                                &app.checkout_directory(&session.scope.project),
                            ),
                            started_at: entry.started_at,
                        });
                    return group.view(
                        &kit,
                        padding,
                        density,
                        running,
                        format!("{prefix}-{}", group.key),
                        move |s, group| work_fold::toggle(s, index, group),
                    );
                }
                Some(FoldedRow::Entry(range) | FoldedRow::Step(range)) => Some(range.clone()),
                None => (row != 0).then_some(usize::MAX..usize::MAX),
            };
            let body = timeline_row(s, &kit, reduced, padding, prefix, index, density, entries);
            let body = if matches!(item, Some(FoldedRow::Step(_))) {
                crate::activity::group::nested(body, padding, &kit)
            } else {
                body
            };
            let session = &crate::live::live(s).app.sessions[index];
            if let Some(frame) = &frame
                && let Some(entry) =
                    item.and_then(|row| session.conversation.entries.get(row.start()))
            {
                return frame.row(session.transcript_id(entry).into_owned(), body);
            }
            body
        },
    )
    .on_visible_rows(move |s: &mut Workspace, range| {
        let mut mounted = range
            .filter_map(|row| visible.get((row + start).checked_sub(1)?))
            .peekable();
        let first = mounted.peek().map(|row| row.start());
        // A disclosure locates the current prompt but has no media or patch of its own.
        let positions: Vec<_> = mounted
            .filter(|row| !matches!(row, FoldedRow::FoldedWork { .. }))
            .map(FoldedRow::start)
            .collect();
        let requested = crate::media::request(s, index, &positions);
        let l = live_mut(s);
        if requested {
            l.schedule();
        }
        if embedded {
            // An inspector must not replace either workspace pane's reading state.
            return requested;
        }
        let entries = &l.app.sessions[index].conversation.entries;
        let current = first
            .and_then(|i| entries.get(..=i))
            .and_then(|loaded| {
                loaded.iter().rev().find(|e| {
                    e.kind() == EntryKind::User
                        && caelum_core::application::presentation::entry_visible(e)
                })
            })
            .map(|e| l.app.sessions[index].transcript_id(e).into_owned());
        let next: HashSet<_> = positions
            .iter()
            .filter_map(|i| {
                entries
                    .get(*i)
                    .map(|e| (index, l.app.sessions[index].transcript_id(e).into_owned()))
            })
            .collect();
        if prefix == "split" {
            l.secondary_prompt = current.map(|id| (index, id));
            l.secondary_visible_entries = next;
        } else {
            l.visible_entries = next;
            l.current_prompt = current;
        }

        requested
    })
}

fn viewport(split: bool) -> El {
    col()
        // Switching threads replaces the viewport. Let growth handle new rows
        // without replaying an entrance on the thread's existing history.
        .transition(rune::Transition::none())
        .instant_entrances()
        .role("region")
        .label(if split {
            "Split conversation"
        } else {
            "Conversation"
        })
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .scroll_edge_fade(20.0)
}

pub(crate) struct Response<'a> {
    pub key: String,
    pub owner: &'a FeedSession,
    pub message: &'a str,
    pub provider: Option<&'a str>,
    pub complete: bool,
    pub streaming: bool,
    pub reduced: bool,
}

impl Response<'_> {
    pub(crate) fn render(
        self,
        s: &Workspace,
        k: &Kit,
        item: El,
        markdown: impl FnOnce() -> rune_kit::Markdown,
    ) -> El {
        let style = theme::markdown(k);
        let render = || {
            crate::diagrams::linked(markdown(), self.owner.clone())
                .selectable(true)
                .streaming(self.streaming)
                .reveal(if self.reduced { 0. } else { 0.12 })
                .render(&style)
        };
        // Diagrams can change independently when a worker finishes.
        let response = if self.complete && !crate::diagrams::may_contain(self.message) {
            let version = (
                self.owner,
                self.message,
                &style,
                self.reduced,
                s.copy_feedback.code_status(s.clock),
            );
            if math::may_have_math(self.message) {
                // Only invalidate this reply when one of its pending equations finishes.
                let key = &self.key;
                rune::memo(key, (version, math::version(key)), || {
                    math::collect(key, render)
                })
            } else {
                rune::memo(self.key, version, render)
            }
        } else {
            render().key(self.key)
        };
        let label = if self.complete {
            self.provider
        } else {
            Some("Responding…")
        };
        item.hover_group()
            .children(label.map(|label| {
                row()
                    .w_full()
                    .center_y()
                    .gap(7.)
                    .child(icon(&ui::MATRIX, 12.).color(k.c.icon_muted).a11y_hidden())
                    .child(ui::caption(label, k))
            }))
            .child(response)
    }
}

pub(crate) fn row_window(
    key: String,
    version: u64,
    count: usize,
    estimated_height: f32,
    identity: impl for<'a> Fn(&'a Workspace, usize) -> std::borrow::Cow<'a, str> + 'static,
    build: impl Fn(&Workspace, usize) -> El + 'static,
) -> El {
    col()
        .key(key)
        .w_full()
        .max_w(theme::READING_WIDTH)
        .growth(rune::GrowthSpec::default())
        .virtual_rows(count, estimated_height, identity, build)
        // Measure the whole window before restoring a bookmark. Filling the
        // buffer over later frames can move the anchor after restoration.
        .virtual_overscan(0.5, 0.1)
        .virtual_fill(rune::VirtualFill::Eager)
        .virtual_rows_version(version)
}

pub(crate) fn transcript_clearance(l: &super::Live) -> f32 {
    if crate::split::stacked_composer(l) {
        0.
    } else {
        crate::composer::clearance()
    }
}

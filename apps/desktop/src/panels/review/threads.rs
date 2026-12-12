use super::authoring::{Editor, Field, Owner, close};
use crate::live::{live, live_mut};
use crate::panels::ReviewView;
use crate::ui::{self, Button};
use crate::{Workspace, quiet_button};
use caelum_core::application::Review;
use caelum_protocol::{GitHubReviewThread, GitHubReviewWrite};
use rune::{El, Key, KeyEvent, Tx, col, row};
use rune_kit::{ButtonVariant, Kit, diff, glyphs};

pub(in crate::panels) struct ThreadLocation {
    id: String,
    source: usize,
    file: usize,
    pub(in crate::panels) at: Option<diff::LineRef>,
}

impl ReviewView {
    // GitHub returns discussion order. Traverse the loaded patch top to bottom,
    // including the notes below each file for lines outside the current diff.
    pub(in crate::panels) fn sync_threads(&mut self, review: &Review) {
        if !review.files_loaded() {
            self.thread_order.clear();
            self.set_review_annotations(Vec::new());
            return;
        }
        let mut order = Vec::new();
        let mut notes = Vec::new();
        for (source, t) in review.threads.iter().enumerate() {
            // A current path on a later page would take precedence over a rename.
            let file = if review.next_page().is_some() {
                self.file_index(&t.path)
            } else {
                crate::code_view::file_index(&self.diff, &t.path)
            };
            let Some(file) = file else {
                continue;
            };
            let side = if t.diff_side == "LEFT" {
                diff::Side::Old
            } else {
                diff::Side::New
            };
            let position = t.line.filter(|_| !t.is_outdated).and_then(|line| {
                let at = diff::LineRef::new(side, line.try_into().ok()?);
                let row = crate::code_view::patch_row(&self.diff.files()[file], at)?;
                notes.push(diff::Annotation::new(file, at, &t.id));
                Some((row, at))
            });
            let location = ThreadLocation {
                id: t.id.clone(),
                source,
                file,
                at: position.map(|(_, at)| at),
            };
            order.push((position.map_or(usize::MAX, |(row, _)| row), location));
        }
        order.sort_by_key(|(row, location)| (location.file, *row));
        self.thread_order = order.into_iter().map(|(_, location)| location).collect();
        self.set_review_annotations(notes);
    }

    pub(super) fn file_threads<'a>(
        &'a self,
        threads: &'a [GitHubReviewThread],
        path: &str,
    ) -> impl Iterator<Item = (&'a ThreadLocation, &'a GitHubReviewThread)> {
        self.thread_order
            .iter()
            .filter(move |loc| self.diff.files()[loc.file].path() == path)
            .filter_map(|loc| {
                let thread = threads.get(loc.source)?;
                (thread.id == loc.id).then_some((loc, thread))
            })
    }

    pub(in crate::panels) fn thread_location(&self, id: &str) -> Option<&ThreadLocation> {
        self.thread_order.iter().find(|loc| loc.id == id)
    }

    fn thread_index(&self) -> Option<usize> {
        let id = self.active_thread.as_ref()?;
        self.thread_order.iter().position(|loc| &loc.id == id)
    }
}

pub(in crate::panels) fn jump_thread(s: &mut Workspace, id: &str, tx: &mut Tx) {
    let l = live_mut(s);
    let view = &mut l.panels.review_view;
    let Some(loc) = view.thread_location(id) else {
        return;
    };
    if l.panels
        .review
        .as_ref()
        .and_then(|key| l.app.services.reviews.get(key))
        .and_then(|r| r.threads.get(loc.source))
        .is_none_or(|t| t.id != id)
    {
        return;
    }
    let (file, at) = (loc.file, loc.at);
    let path = view.diff.files()[file].path().to_owned();
    // An explicit location wins over restoring the last offset on tab changes.
    if view.tab != 1 {
        view.position = Default::default();
    }
    view.tab = 1;
    view.restore = None;
    view.cursor = None;
    view.file = Some(path.clone());
    view.active_thread = Some(id.into());
    view.expanded_threads.insert(id.into());
    if let Some(at) = at {
        view.diff.scroll_to_line(file, at, tx);
        // Adjacent threads can be taller than the line estimates used by the diff.
        tx.scroll_into_view_in("diff", format!("thread-{id}"));
    } else {
        view.diff.set_collapsed(file, false);
        view.diff.scroll_to_file(file, tx);
        tx.scroll_center_in_instant("review-file-notes", format!("thread-{id}"));
    }
    tx.scroll_center_in_instant(super::files::SCROLL, format!("review-file-{path}"));
    tx.scroll_into_view_in(super::files::SCROLL, format!("thread-link-{id}"));
    if !tx.focus_within("review-thread-nav") {
        tx.focus_when_shown("diff", false);
    }
}

fn step(s: &mut Workspace, next: bool, tx: &mut Tx) {
    let view = &live(s).panels.review_view;
    let count = view.thread_order.len();
    if count == 0 {
        return;
    }
    let index = if next {
        view.thread_index().map_or(0, |i| (i + 1) % count)
    } else {
        view.thread_index()
            .unwrap_or(0)
            .checked_sub(1)
            .unwrap_or(count - 1)
    };
    let id = view.thread_order[index].id.clone();
    jump_thread(s, &id, tx);
}

pub(in crate::panels) fn thread_key(s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods == Default::default()
        && let Key::Text(key) = &ev.key
        && matches!(key.as_str(), "n" | "p")
        && !live(s).panels.review_view.thread_order.is_empty()
    {
        step(s, key == "n", tx);
        return true;
    }
    false
}

pub(super) fn navigation(view: &ReviewView, k: &Kit) -> Option<El> {
    let count = view.thread_order.len();
    if count == 0 {
        return None;
    }
    let label = match (count, view.thread_index()) {
        (1, _) => "1 thread".into(),
        (_, Some(i)) => format!("Thread {} of {count}", i + 1),
        _ => format!("{count} threads"),
    };
    let next = if count == 1 {
        "Jump to thread"
    } else {
        "Next thread"
    };
    Some(
        row()
            .key("review-thread-nav")
            .center_y()
            .gap(4.)
            .on_key(thread_key)
            .child(ui::caption(label, k).key("review-thread-count"))
            .children((count > 1).then(|| {
                quiet_button(&glyphs::CHEVRON_UP, "Previous thread")
                    .on_press_tx(|s, tx| step(s, false, tx))
                    .build(k)
                    .key("review-thread-prev")
                    .help("Previous thread · P")
            }))
            .child(
                quiet_button(&glyphs::CHEVRON_DOWN, next)
                    .on_press_tx(|s, tx| step(s, true, tx))
                    .build(k)
                    .key("review-thread-next")
                    .help(format!("{next} · N")),
            ),
    )
}

pub(in crate::panels) fn thread_actions(
    s: &Workspace,
    k: &Kit,
    thread: &GitHubReviewThread,
) -> Option<El> {
    let collapse = thread.is_resolved.then(|| {
        let id = thread.id.clone();
        Button::new("Collapse")
            .variant(ButtonVariant::GhostMuted)
            .on_press_tx(move |s: &mut Workspace, tx| {
                live_mut(s).panels.review_view.expanded_threads.remove(&id);
                tx.focus_when_shown(format!("thread-{id}"), false);
            })
            .build(k)
            .h(26.)
            .px(8.)
            .key(format!("thread-collapse-{}", thread.id))
            .label("Collapse resolved thread")
    });
    let Some(owner) = Owner::current(live(s)) else {
        return collapse;
    };
    let busy = owner.busy(live(s));
    let field = Field::Reply(thread.id.clone());
    let editor = Editor::active(s).filter(|e| e.field == field);
    let mut actions = row().w_full().flex_wrap().gap(6.0);
    if thread.viewer_can_reply {
        let replying = editor.is_some();
        let owner = owner.clone();
        actions = actions.child(
            Button::new(if replying { "Close reply" } else { "Reply" })
                .variant(ButtonVariant::GhostMuted)
                .disabled(busy)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    if replying {
                        if Editor::active_for(s, &owner, &field).is_some() {
                            close(s, tx);
                        }
                    } else if owner.open(s, field.clone()) {
                        tx.scroll_into_view("thread-reply-form");
                        tx.focus_when_shown("thread-reply-input", false);
                    }
                })
                .build(k)
                .h(26.0)
                .px(8.0)
                .key(format!("thread-reply-{}", thread.id)),
        );
    }
    let resolved = !thread.is_resolved;
    if thread.can_toggle_resolution() {
        let id = thread.id.clone();
        let owner = owner.clone();
        actions = actions.child(
            Button::new(if resolved { "Resolve" } else { "Unresolve" })
                .variant(ButtonVariant::GhostMuted)
                .disabled(busy)
                .on_press_tx(move |s: &mut Workspace, tx| {
                    owner.send(
                        s,
                        GitHubReviewWrite::SetResolved {
                            thread_id: id.clone(),
                            resolved,
                        },
                        tx,
                    )
                })
                .build(k)
                .h(26.0)
                .px(8.0)
                .key(format!("thread-resolve-{}", thread.id)),
        );
    } else if !thread.viewer_can_reply {
        return collapse;
    }
    let Some(editor) = editor else {
        return Some(actions.children(collapse));
    };
    let id = thread.id.clone();
    Some(
        col()
            .key("thread-reply-form")
            .w_full()
            .gap(6.0)
            .child(actions)
            .child(editor.input("thread-reply-input", "Write a reply…", k))
            .child(
                Button::new("Post reply")
                    .variant(ButtonVariant::Contrast)
                    .disabled(busy || editor.text.text.trim().is_empty())
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        let Some(e) = Editor::active_for(s, &owner, &Field::Reply(id.clone()))
                        else {
                            return;
                        };
                        let body = e.text.text.clone();
                        owner.send(
                            s,
                            GitHubReviewWrite::Reply {
                                thread_id: id.clone(),
                                body,
                            },
                            tx,
                        );
                    })
                    .build(k)
                    .key("thread-reply-submit"),
            ),
    )
}

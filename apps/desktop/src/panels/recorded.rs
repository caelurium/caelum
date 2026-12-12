//! A turn owns an immutable patch, independent of the checkout's live Changes.
use std::rc::Rc;

use caelum_core::application::{Attachment, presentation::TurnSummary};
use rune::{El, col, row};
use rune_kit::{
    ButtonVariant, Kit, ScrollBar,
    diff::{DiffLabel, DiffState, DiffView},
};

use super::{Overlay, Placement, changes};
use crate::{
    Workspace, code_view,
    live::{live, live_mut},
    split::{self, ActivePane, SecondaryPane},
    ui::{self, Button},
};

pub(super) struct Edits {
    owner: usize,
    summary: Rc<TurnSummary>,
    file: Option<usize>,
    // An apply_patch payload can contain several file diffs. Keep the original
    // capture behind each header rather than looking it up by a display path.
    sources: Vec<usize>,
    trigger: String,
    diff: DiffState,
    reveal: Option<usize>,
}

fn current(s: &Workspace) -> Option<&Edits> {
    match &live(s).panels.route()?.content {
        Overlay::Recorded(edits) => Some(edits),
        _ => None,
    }
}

fn current_mut(s: &mut Workspace) -> &mut Edits {
    let route = live_mut(s)
        .panels
        .navigation
        .stack
        .last_mut()
        .expect("recorded edits route");
    let Overlay::Recorded(edits) = &mut route.content else {
        unreachable!()
    };
    edits
}

fn diff_mut(s: &mut Workspace) -> &mut DiffState {
    &mut current_mut(s).diff
}

pub(super) fn inspecting(s: &Workspace, key: &str) -> bool {
    current(s).is_some_and(|edits| edits.file.is_some() && edits.trigger == key)
}

pub(super) fn open(
    s: &mut Workspace,
    owner: usize,
    summary: &Rc<TurnSummary>,
    file: Option<usize>,
    trigger: &str,
) {
    // Pressing a child action bypasses the split's own press handler. Capture
    // the origin only after the pane that owns this turn has the composer.
    let l = live(s);
    if l.split.is_visible(l.window_width.get()) && split::composer_target(l) != Some(owner) {
        if l.app.selected == Some(owner) {
            split::focus_pane(s, ActivePane::Primary);
        } else if l.split.visible_secondary() == Some(&SecondaryPane::Session(owner)) {
            split::focus_pane(s, ActivePane::Secondary);
        }
    }
    let mut files = Vec::new();
    let mut sources = Vec::new();
    for (i, f) in summary.files.iter().enumerate() {
        if file.is_some_and(|n| n != i) || f.patch.trim().is_empty() {
            continue;
        }
        files.extend(code_view::recorded_files(&f.path, &f.patch));
        sources.resize(files.len(), i);
    }
    // Rune caches rows by line number and DiffState revision. Advance the
    // existing revision when switching files in place, even for identical paths.
    let diff = if current(s).is_some() {
        let mut diff = std::mem::take(diff_mut(s));
        diff.set_files(files);
        diff
    } else {
        DiffState::new(files)
    };
    let edits = Edits {
        owner,
        summary: summary.clone(),
        file,
        sources,
        trigger: trigger.into(),
        diff,
        reveal: None,
    };
    let l = live_mut(s);
    let placement = if file.is_some() {
        Placement::Detail
    } else {
        Placement::Page
    };
    super::visit(l, placement, |panels| {
        panels.overlay = Some(Overlay::Recorded(Box::new(edits)))
    });
    l.panels.return_focus_to(trigger.into());
    l.panels.focus_route("recorded-diff");
}

impl Edits {
    pub(super) fn title(&self) -> &str {
        if self.file.is_some() {
            "Recorded change"
        } else {
            "Turn changes"
        }
    }

    fn attachment(&self, index: usize) -> Option<Attachment> {
        if let Some(range) = self.diff.selection().filter(|range| range.file == index) {
            let path = self.diff.files().get(range.file)?.path();
            let (a, b) = (range.start.line as usize, range.end.line as usize);
            return Some(Attachment::new(
                path.into(),
                self.diff.selected_text()?,
                Some((a.min(b), a.max(b))),
                false,
            ));
        }
        let file = self.summary.files.get(*self.sources.get(index)?)?;
        Some(Attachment::new(
            format!("{}.patch", file.path),
            file.patch.clone(),
            None,
            false,
        ))
    }

    fn can_attach(&self, s: &Workspace) -> bool {
        let l = live(s);
        split::composer_target(l) == Some(self.owner)
            && l.app
                .sessions
                .get(self.owner)
                .is_some_and(|session| !session.archived() && !session.forgotten())
    }

    fn attach_button(&self, s: &Workspace, index: usize, k: &Kit) -> El {
        let id = live(s).panels.route_id();
        let selection = self
            .diff
            .selection()
            .is_some_and(|range| range.file == index);
        let key = if self.file.is_some() {
            "recorded-attach".into()
        } else {
            format!("recorded-attach-{index}")
        };
        Button::new(if selection {
            "Add selection"
        } else {
            "Add patch"
        })
        .icon(&crate::PLUS)
        .variant(ButtonVariant::GhostMuted)
        .disabled(!self.can_attach(s))
        .on_press_tx(move |s: &mut Workspace, tx| {
            if live(s).panels.route_id() != id {
                return;
            }
            let Some(edits) = current(s).filter(|edits| edits.can_attach(s)) else {
                return;
            };
            let owner = edits.owner;
            let Some(attachment) = edits.attachment(index) else {
                return;
            };
            let l = live_mut(s);
            // Attachment errors (including the item limit) live on the same
            // draft as successful attachments. Reveal either result.
            l.app.attach(owner, attachment);
            l.panels.return_focus_to(format!("live-draft-{owner}"));
            super::back(s, tx);
        })
        .build(k)
        .h(28.)
        .px(6.)
        .self_center()
        .key(key)
    }

    fn toolbar(&self, s: &Workspace, k: &Kit) -> El {
        let id = live(s).panels.route_id();
        let detail =
            live(s).panels.placement(live(s).window_width.get()) == Some(Placement::Detail);
        row()
            .w_full()
            .center_y()
            .gap(6.)
            .flex_wrap()
            .child(changes::layout(self.diff.mode(), k, move |s, mode| {
                if live(s).panels.route_id() == id {
                    diff_mut(s).set_mode(mode);
                }
            }))
            .child(rune::el().grow(1.))
            .children(self.file.map(|_| {
                self.attach_button(s, self.diff.selection().map_or(0, |range| range.file), k)
            }))
            .children(
                (self.file.is_some() && (detail || self.summary.files.len() > 1)).then(|| {
                    Button::new(if self.summary.files.len() > 1 {
                        "Review all"
                    } else {
                        "Expand"
                    })
                    .variant(ButtonVariant::Neutral)
                    .on_press(move |s: &mut Workspace| {
                        if live(s).panels.route_id() != id {
                            return;
                        }
                        let Some(edits) = current(s) else { return };
                        let (owner, summary, trigger) =
                            (edits.owner, edits.summary.clone(), edits.trigger.clone());
                        let selection = edits.diff.selection();
                        let ordinal = selection.map_or(edits.diff.visible_file(), |r| r.file);
                        let Some(source) = edits.file else { return };
                        open(s, owner, &summary, None, &trigger);
                        // Repeated edits can share a path. Match the original
                        // capture and the specific diff within that capture.
                        let edits = current_mut(s);
                        if let Some(first) = edits.sources.iter().position(|&i| i == source) {
                            let i = first + ordinal;
                            edits.reveal = Some(i);
                            if let Some(mut range) = selection {
                                range.file = i;
                                edits.diff.set_selection(Some(range));
                            }
                        }
                    })
                    .build(k)
                    .h(28.)
                    .px(8.)
                    .key("recorded-expand")
                }),
            )
    }

    fn navigator(&self, s: &Workspace, k: &Kit) -> El {
        let id = live(s).panels.route_id();
        let mut files = col()
            .w_full()
            .gap(2.)
            .focus_group()
            .role("list")
            .label("Recorded files");
        for (i, file) in self.diff.files().iter().enumerate() {
            let selected = i == self.diff.visible_file();
            let label = code_view::file_label(file.path(), k)
                .w_full()
                .px(8.)
                .h(32.)
                .center_y()
                .radius(k.radius.md);
            files = files.child(
                k.interactive(ui::selected_row(label, selected, k))
                    .role("button")
                    .label(file.path())
                    .help(file.path())
                    .key(format!("recorded-file-{i}"))
                    .focusable(true)
                    .focus_selected(selected)
                    .focus_ring(1.5, -1., k.c.border_focus)
                    .on_press_tx(move |s: &mut Workspace, tx| {
                        if live(s).panels.route_id() == id {
                            let diff = diff_mut(s);
                            diff.set_collapsed(i, false);
                            diff.scroll_to_file(i, tx);
                            tx.focus("recorded-diff", false);
                        }
                    }),
            );
        }
        col()
            .w(232.)
            .h_full()
            .min_h(0.)
            .child(super::scroll(files).scroll_bar(k).key("recorded-files"))
    }

    pub(super) fn view(&self, s: &Workspace, k: &Kit) -> El {
        let mut body = row().w_full().grow(1.).min_h(0.).gap(12.);
        if self.file.is_none() {
            // Reveal after the first viewport report. Otherwise a short diff
            // that fits entirely on screen resets the navigator to file zero.
            let id = live(s).panels.route_id();
            body = body
                .key("recorded-review")
                .on_visible(move |s: &mut Workspace, shown, tx| {
                    if !shown || live(s).panels.route_id() != id {
                        return;
                    }
                    let edits = current_mut(s);
                    let Some(i) = edits.reveal.take() else { return };
                    tx.scroll_into_view(format!("recorded-file-{i}"));
                    if let Some(range) = edits.diff.selection() {
                        edits.diff.scroll_to_line(i, range.start, tx);
                    } else {
                        edits.diff.scroll_to_file(i, tx);
                    }
                });
            if self.diff.files().len() > 1 {
                body = body.child(self.navigator(s, k));
            }
        }
        let mut diff = DiffView::new(|s| &current(s).expect("recorded edits").diff, diff_mut);
        if self.file.is_none() {
            let kit = k.clone();
            diff = diff.header_actions(move |s, i| {
                row().children(current(s).map(|edits| edits.attach_button(s, i, &kit)))
            });
        }
        let diff = diff
            .key("recorded-diff")
            .labels(|label| matches!(label, DiffLabel::List).then(|| "Recorded changes".into()))
            // Have Rune redraw the navigator when scrolling across file boundaries.
            .on_visible_file(|_, _| {})
            .scroll_bar(true)
            .build(s, k)
            .w(0.)
            .grow(1.)
            .min_w(0.)
            .focusable(true)
            .on_key(|s: &mut Workspace, ev, tx| code_view::key(diff_mut(s), ev, tx));
        col()
            .w_full()
            .h_full()
            .min_h(0.)
            .gap(8.)
            .child(self.toolbar(s, k))
            .child(body.child(diff))
    }
}

//! A turn owns an immutable patch, independent of the checkout's live Changes.
use std::rc::Rc;

use caelum_core::application::{Attachment, presentation::TurnSummary};
use rune::{El, Key, Tx, col, row};
use rune_kit::{
    ButtonVariant, Kit, ScrollBar,
    diff::{DiffLabel, DiffState},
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
    file: Option<File>,
    // An apply_patch payload can contain several file diffs. Keep the original
    // capture behind each header rather than looking it up by a display path.
    sources: Vec<usize>,
    row_id: String,
    diff: DiffState,
    reveal: Option<usize>,
}

// Step through the same rows that can be opened from the transcript. A row
// without a patch is informational and a row with several diffs is one step.
#[derive(Clone, Copy)]
struct File {
    source: usize,
    position: usize,
    total: usize,
    previous: Option<usize>,
    next: Option<usize>,
}

impl File {
    fn new(summary: &TurnSummary, source: usize) -> Self {
        let mut file = Self {
            source,
            position: 0,
            total: 0,
            previous: None,
            next: None,
        };
        for (i, entry) in summary.files.iter().enumerate() {
            if entry.patch.trim().is_empty() {
                continue;
            }
            file.total += 1;
            if i < source {
                file.previous = Some(i);
            } else if i == source {
                file.position = file.total;
            } else if file.next.is_none() {
                file.next = Some(i);
            }
        }
        file
    }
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

pub(super) fn inspecting(s: &Workspace, owner: usize, row_id: &str) -> Option<usize> {
    current(s)
        .filter(|edits| edits.owner == owner && edits.row_id == row_id)?
        .file
        .map(|f| f.source)
}

pub(super) fn open(
    s: &mut Workspace,
    owner: usize,
    summary: &Rc<TurnSummary>,
    file: Option<usize>,
    row_id: &str,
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
        file: file.map(|source| File::new(summary, source)),
        sources,
        row_id: row_id.into(),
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
    l.panels.focus_route("recorded-diff");
}

// Replace the route (including its callback generation), keeping the original
// transcript row as Back's destination even after stepping through other files.
fn replace(s: &mut Workspace, file: Option<usize>) {
    let Some(edits) = current(s) else { return };
    let (owner, summary, row_id) = (edits.owner, edits.summary.clone(), edits.row_id.clone());
    open(s, owner, &summary, file, &row_id);
}

fn step(s: &mut Workspace, target: Option<usize>, tx: &mut Tx) -> bool {
    if target.is_none() {
        return false;
    }
    replace(s, target);
    tx.scroll_to_instant("recorded-diff/scroll", 0., 0.);
    true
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
        let label = if selection {
            "Add selection"
        } else {
            "Add patch"
        };
        crate::quiet_button(&crate::PLUS, label)
            .help(label)
            .disabled(!self.can_attach(s))
            .on_press(move |s: &mut Workspace, tx: &mut Tx| {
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
            .self_center()
            .key(key)
    }

    fn adjacent(&self, s: &Workspace, k: &Kit) -> Option<El> {
        let file = self.file.filter(|f| f.total > 1)?;
        let id = live(s).panels.route_id();
        let button = |key, glyph, label, shortcut, next: Option<usize>| {
            crate::quiet_button(glyph, label)
                .disabled(next.is_none())
                .on_press(move |s: &mut Workspace, tx: &mut Tx| {
                    if live(s).panels.route_id() == id {
                        step(s, next, tx);
                    }
                })
                .build(k)
                .key(key)
                .help(format!("{label} · {shortcut}"))
                .opacity(if next.is_some() { 1. } else { 0.35 })
        };
        // The monospaced counter reserves the final page's width, so Next
        // stays put across both selection changes and digit boundaries.
        let digits = file.total.to_string().len();
        Some(
            row()
                .center_y()
                .gap(4.)
                .child(button(
                    "recorded-prev",
                    &rune_kit::glyphs::CHEVRON_LEFT,
                    "Previous recorded file",
                    "[",
                    file.previous,
                ))
                .child(ui::metadata(
                    format!("{:digits$} / {}", file.position, file.total),
                    k,
                ))
                .child(button(
                    "recorded-next",
                    &rune_kit::glyphs::CHEVRON_RIGHT,
                    "Next recorded file",
                    "]",
                    file.next,
                )),
        )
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
            .children(if detail { None } else { self.adjacent(s, k) })
            .child(rune::el().grow(1.))
            .children(self.file.map(|_| {
                self.attach_button(s, self.diff.selection().map_or(0, |range| range.file), k)
            }))
            .children(self.file.filter(|f| detail || f.total > 1).map(|file| {
                Button::new(if file.total > 1 {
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
                    let selection = edits.diff.selection();
                    let ordinal = selection.map_or(edits.diff.visible_file(), |r| r.file);
                    replace(s, None);
                    // Repeated edits can share a path. Match the original
                    // capture and the specific diff within that capture.
                    let edits = current_mut(s);
                    if let Some(first) = edits.sources.iter().position(|&i| i == file.source) {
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
            }))
    }

    fn navigator(&self, s: &Workspace, k: &Kit, compact: bool) -> El {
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
                    .key(format!("recorded-file-{i}"))
                    .focusable(true)
                    .focus_selected(selected)
                    .focus_ring(1.5, -1., k.c.border_focus)
                    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                        if live(s).panels.route_id() == id {
                            let diff = diff_mut(s);
                            diff.set_collapsed(i, false);
                            diff.scroll_to_file(i, tx);
                            tx.focus("recorded-diff", false);
                        }
                    }),
            );
        }
        let list = super::scroll(files).scroll_bar(k).key("recorded-files");
        if compact {
            let height = (self.diff.files().len() as f32 * 30.0).clamp(30.0, 126.0);
            col().w_full().h(height).min_h(0.).child(list)
        } else {
            col().w(232.).h_full().min_h(0.).child(list)
        }
    }

    pub(super) fn view(&self, s: &Workspace, k: &Kit) -> El {
        let compact = live(s).window_width.get() < 860.;
        let mut body = if compact {
            col().w_full().grow(1.).min_h(0.).gap(10.)
        } else {
            row().w_full().grow(1.).min_h(0.).gap(12.)
        };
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
                body = body.child(self.navigator(s, k, compact));
            }
        }
        let mut diff = code_view::patch(k, |s| &current(s).expect("recorded edits").diff, diff_mut);
        if self.file.is_none() {
            let kit = k.clone();
            diff = diff.header_actions(move |s, i| {
                row().children(current(s).map(|edits| edits.attach_button(s, i, &kit)))
            });
        }
        let diff_el = diff
            .key("recorded-diff")
            .labels(|label| matches!(label, DiffLabel::List).then(|| "Recorded changes".into()))
            // Have Rune redraw the navigator when scrolling across file boundaries.
            .on_visible_file(|_, _| {})
            .scroll_bar(true)
            .build(s, k);
        let diff = if compact {
            diff_el.w_full().min_h(0.).grow(1.)
        } else {
            diff_el.w(0.).grow(1.).min_w(0.)
        }
        .focusable(true)
        .on_key(|s: &mut Workspace, ev, tx| {
            // Let a multi-diff capture exhaust its own files first.
            if code_view::key(diff_mut(s), ev, tx) {
                return true;
            }
            if let Key::Text(key) = &ev.key
                && !ev.mods.cmd
                && !ev.mods.ctrl
                && !ev.mods.alt
                && let Some(file) = current(s).and_then(|edits| edits.file)
            {
                return match key.as_str() {
                    "[" => step(s, file.previous, tx),
                    "]" => step(s, file.next, tx),
                    _ => false,
                };
            }
            false
        });
        col()
            .w_full()
            .h_full()
            .min_h(0.)
            .gap(8.)
            .child(self.toolbar(s, k))
            .child(body.child(diff))
    }
}

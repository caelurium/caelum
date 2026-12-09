use std::collections::HashSet;
use std::ops::Range;

use caelum_core::application::{Entry, EntryKind, Session, presentation};
use rune::{El, col, row, text};
use rune_kit::{Kit, glyphs};

use crate::{Workspace, live::live_mut, quiet_button, ui};

const MIN_FOLD_STEPS: usize = 3;

#[derive(Clone)]
pub(super) enum Row {
    Entry(Range<usize>),
    FoldedWork {
        start: usize,
        key: String,
        steps: usize,
        duration_ms: Option<u64>,
    },
}

impl Row {
    pub(super) fn start(&self) -> usize {
        match self {
            Self::Entry(range) => range.start,
            Self::FoldedWork { start, .. } => *start,
        }
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Entry(range) => range.len(),
            Self::FoldedWork { steps, .. } => *steps,
        }
    }
}

fn is_failed(entry: &Entry) -> bool {
    let status = entry.metadata["status"].as_str().unwrap_or_default();
    status.eq_ignore_ascii_case("error")
        || status.eq_ignore_ascii_case("failed")
        || entry.metadata["exitCode"].as_i64().is_some_and(|c| c != 0)
        || entry.metadata["error"]
            .as_str()
            .is_some_and(|e| !e.trim().is_empty())
}

fn foldable_step(entries: &[Entry], range: &Range<usize>) -> bool {
    if range.len() != 1 {
        return false;
    }
    let Some(entry) = entries.get(range.start) else {
        return false;
    };
    matches!(entry.kind(), EntryKind::Tool | EntryKind::Reasoning)
        && entry.complete()
        && !is_failed(entry)
}

pub(super) fn fold(
    entries: &[Entry],
    rows: Vec<Range<usize>>,
    expanded: &HashSet<(usize, String)>,
    session: &Session,
    index: usize,
) -> Vec<Row> {
    let mut out = Vec::with_capacity(rows.len());
    let mut i = 0;
    while i < rows.len() {
        if !foldable_step(entries, &rows[i]) {
            out.push(Row::Entry(rows[i].clone()));
            i += 1;
            continue;
        }
        let mut end = i + 1;
        while end < rows.len() && foldable_step(entries, &rows[end]) {
            end += 1;
        }
        let steps = end - i;
        let followed_by_answer = rows
            .get(end)
            .and_then(|r| entries.get(r.start))
            .is_some_and(|e| e.kind() == EntryKind::Assistant && e.complete());
        if steps >= MIN_FOLD_STEPS && followed_by_answer {
            let start = rows[i].start;
            let key = format!("work-fold-{}", session.transcript_id(&entries[start]));
            if !expanded.contains(&(index, key.clone())) {
                let summed: u64 = rows[i..end]
                    .iter()
                    .filter_map(|r| entries[r.start].metadata["durationMs"].as_u64())
                    .sum();
                let duration_ms = (summed > 0).then_some(summed);
                out.push(Row::FoldedWork {
                    start,
                    key,
                    steps,
                    duration_ms,
                });
                i = end;
                continue;
            }
        }
        for row in &rows[i..end] {
            out.push(Row::Entry(row.clone()));
        }
        i = end;
    }
    out
}

pub(super) fn folded_row(
    index: usize,
    key: String,
    steps: usize,
    duration_ms: Option<u64>,
    padding: f32,
    prefix: &str,
    k: &Kit,
) -> El {
    let label = match duration_ms {
        Some(ms) => format!("Worked for {} · {steps} steps", presentation::duration(ms)),
        None => format!("Worked · {steps} steps"),
    };
    let toggle_key = key.clone();
    let button = k
        .interactive(
            row()
                .center_y()
                .gap(6.0)
                .px(6.0)
                .py(4.0)
                .radius(6.0)
                .child(text(&label).font(k.ty.small_medium).color(k.c.text_muted))
                .child(ui::disclosure(false, k)),
        )
        .key(format!("{prefix}-{key}"))
        .role("button")
        .label(&label)
        .help("Show intermediate steps")
        .expanded(false)
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace| {
            live_mut(s).expanded.insert((index, toggle_key.clone()));
        });
    col().w_full().px(padding).py(4.0).child(button)
}

pub(super) fn dismissible_notice(
    title: &str,
    detail: &str,
    action: Option<El>,
    dismiss_label: &str,
    dismiss_key: impl Into<String>,
    on_dismiss: impl Fn(&mut Workspace) + 'static,
    k: &Kit,
) -> El {
    row()
        .w_full()
        .center_y()
        .gap(12.0)
        .px(14.0)
        .py(10.0)
        .radius(8.0)
        .fill(k.c.layer_01)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .center_y()
                        .gap(7.0)
                        .child(rune::el().size(6.0, 6.0).radius(3.0).fill(k.c.danger.fg))
                        .child(
                            text(title)
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base)
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        ),
                )
                .child(ui::caption(detail, k).selectable(true).wrap()),
        )
        .children(action)
        .child(
            quiet_button(&glyphs::CLOSE, dismiss_label)
                .on_press(on_dismiss)
                .build(k)
                .key(dismiss_key),
        )
}

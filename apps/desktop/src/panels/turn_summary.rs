use std::{collections::HashMap, rc::Rc};

use caelum_core::application::Entry;
use caelum_core::application::presentation::{self, TurnFile, TurnSummary};
use rune::{El, col, icon, row, text};
use rune_kit::{Kit, diff::DiffView};

use crate::live::{live, live_mut};
use crate::{Workspace, theme, ui};

const MAX_RECORDED_DIFFS: usize = 48;
const MAX_CACHED_SUMMARIES: usize = 64;
const RECORDED_DIFF_HEIGHT: f32 = 240.0;

#[derive(Default)]
pub(crate) struct SummaryCache {
    entries: HashMap<(usize, usize), CachedSummary>,
}

struct CachedSummary {
    key: SummaryKey,
    summary: Option<Rc<TurnSummary>>,
}

#[derive(PartialEq, Eq)]
struct SummaryKey {
    rows_generation: u64,
    entries_len: usize,
    entries_ptr: usize,
    entry_id_ptr: usize,
}

impl SummaryCache {
    fn get_or_build(
        &mut self,
        index: usize,
        position: usize,
        session: &caelum_core::application::Session,
    ) -> Option<Rc<TurnSummary>> {
        let entries = &session.conversation.entries;
        let entry = entries.get(position)?;
        let key = SummaryKey {
            rows_generation: session.conversation.rows_generation(),
            entries_len: entries.len(),
            entries_ptr: entries.as_ptr() as usize,
            entry_id_ptr: entry.id.as_ptr() as usize,
        };
        if let Some(cached) = self.entries.get(&(index, position))
            && cached.key == key
        {
            return cached.summary.clone();
        }
        let summary = presentation::turn_summary(entries, position).map(Rc::new);
        if self.entries.len() >= MAX_CACHED_SUMMARIES
            && !self.entries.contains_key(&(index, position))
        {
            self.entries.clear();
        }
        self.entries.insert(
            (index, position),
            CachedSummary {
                key,
                summary: summary.clone(),
            },
        );
        summary
    }
}

/// Assistant-turn footer: timing plus the recorded edit/check summary for the turn.
pub fn footer(
    s: &Workspace,
    k: &Kit,
    index: usize,
    position: usize,
    row_id: &str,
    entry: &Entry,
) -> Option<El> {
    let mut parts = Vec::new();
    if let Some(latency) = latency(s, k, index, position, row_id, entry) {
        parts.push(latency);
    }
    if let Some(summary) = summary(s, k, index, position, row_id) {
        parts.push(summary);
    }
    (!parts.is_empty()).then(|| col().w_full().gap(8.0).children(parts))
}

fn latency(
    s: &Workspace,
    k: &Kit,
    index: usize,
    position: usize,
    row_id: &str,
    entry: &Entry,
) -> Option<El> {
    if !entry.complete() {
        return None;
    }
    let session = &live(s).app.sessions[index];
    let source = session.previous_scope(entry).unwrap_or(&session.scope);
    let agent = entry.metadata["agent"].as_str().map(|id| {
        live(s)
            .app
            .choices
            .get(source)
            .and_then(|choices| choices.agents.iter().find(|agent| agent.id == id))
            .map_or(id, |agent| agent.name.as_str())
    });
    let duration = entry.metadata["outputDurationMs"]
        .as_u64()
        .map(presentation::duration);
    let details = match (agent, duration.as_deref()) {
        (Some(agent), Some(duration)) => Some(format!("{agent} · {duration}")),
        (Some(agent), None) => Some(agent.to_owned()),
        (None, Some(duration)) => Some(duration.to_owned()),
        (None, None) => None,
    }?;
    Some(crate::panels::turn_latency(
        s,
        k,
        index,
        position,
        row_id,
        &details,
        duration.is_some(),
    ))
}

fn summary(s: &Workspace, k: &Kit, index: usize, position: usize, row_id: &str) -> Option<El> {
    let live = live(s);
    let session = live.app.sessions.get(index)?;
    let summary = live
        .caches
        .turn_summaries
        .borrow_mut()
        .get_or_build(index, position, session)?;
    let root = format!("turn-summary-{index}-{row_id}");
    let checks = check_row(&summary, k);
    let mut strip = col().w_full().gap(4.0).key(root);

    if summary.files.len() >= 3 {
        let toggle = format!("turn-summary-toggle-{index}-{row_id}");
        let open = live.expanded.contains(&(index, toggle.clone()));
        let mut header = row()
            .w_full()
            .center_y()
            .gap(7.0)
            .child(icon(&ui::EDIT, 14.0).color(k.c.icon_muted).a11y_hidden())
            .child(
                text(format!("{} files", summary.files.len()))
                    .font(k.ty.small_medium)
                    .color(k.c.text_base),
            )
            .children(summary_counts(&summary, k))
            .children(checks)
            .child(rune::el().grow(1.0))
            .child(ui::disclosure(open, k));
        header = k
            .interactive(header)
            .key(toggle.clone())
            .role("button")
            .label(format!("{} changed files", summary.files.len()))
            .help(if open {
                "Hide changed files"
            } else {
                "Show changed files"
            })
            .expanded(open)
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| {
                let expanded = &mut live_mut(s).expanded;
                if !expanded.remove(&(index, toggle.clone())) {
                    expanded.insert((index, toggle.clone()));
                }
            });
        strip = strip.child(header);
        if open {
            strip = strip.child(file_list(s, k, index, row_id, &summary));
        }
    } else {
        if let Some(checks) = checks {
            strip = strip.child(checks);
        }
        if !summary.files.is_empty() {
            strip = strip.child(file_list(s, k, index, row_id, &summary));
        }
    }
    Some(strip)
}

fn file_list(s: &Workspace, k: &Kit, index: usize, row_id: &str, summary: &Rc<TurnSummary>) -> El {
    let mut list = col().w_full().gap(1.0);
    for (ordinal, file) in summary.files.iter().enumerate() {
        list = list.child(file_row(s, k, index, row_id, ordinal, summary, file));
        if let Some(diff) = recorded_diff(s, k, index, row_id, ordinal, file) {
            list = list.child(diff);
        }
    }
    list
}

fn file_row(
    s: &Workspace,
    k: &Kit,
    index: usize,
    row_id: &str,
    ordinal: usize,
    summary: &Rc<TurnSummary>,
    file: &TurnFile,
) -> El {
    let key = format!("turn-summary-file-{index}-{row_id}-{ordinal}");
    let open = live(s).expanded.contains(&(index, key.clone()));
    let patch = !file.patch.trim().is_empty();
    let (directory, name) = file
        .path
        .split_at(file.path.rfind('/').map_or(0, |i| i + 1));
    let mut line = row()
        .w_full()
        .min_w(0.0)
        .center_y()
        .gap(7.0)
        .py(2.0)
        .child(icon(&ui::FILE, 13.0).color(k.c.icon_muted).a11y_hidden())
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(6.0)
                .child(
                    text(name)
                        .font(k.ty.small_medium)
                        .color(k.c.text_base)
                        .truncate(),
                )
                .children((!directory.is_empty()).then(|| {
                    ui::caption(directory, k)
                        .truncate_head()
                        .grow(1.0)
                        .min_w(0.0)
                })),
        )
        .children(
            file.counts()
                .map(|(added, removed)| line_counts(added, removed, k)),
        )
        .children(patch.then(|| ui::disclosure(open, k)));
    line = line
        .pl(20.0)
        .key(key.clone())
        .role("group")
        .help(&file.path);
    if !patch {
        return line;
    }
    let summary = Rc::clone(summary);
    let owner_id = row_id.to_owned();
    k.interactive(line)
        .key(key.clone())
        .role("button")
        .label(format!("Open recorded diff for {}", file.path))
        .expanded(open)
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace| {
            if let Some(file) = summary.files.get(ordinal) {
                toggle_file(s, index, &owner_id, &key, file);
            }
        })
}

fn toggle_file(s: &mut Workspace, index: usize, row_id: &str, key: &str, file: &TurnFile) {
    let owner = (index, row_id.to_owned(), file.path.clone());
    let live = live_mut(s);
    if live.expanded.remove(&(index, key.to_owned())) {
        return;
    }
    if file.patch.trim().is_empty() {
        return;
    }
    if !live.panels.turn_summary_diffs.contains_key(&owner) {
        if live.panels.turn_summary_diffs.len() >= MAX_RECORDED_DIFFS {
            live.panels.turn_summary_diffs.clear();
        }
        let mut document = crate::code_view::Document::default();
        document.patch(&file.path, &file.patch);
        live.panels.turn_summary_diffs.insert(owner, document);
    }
    live.expanded.insert((index, key.to_owned()));
}

fn recorded_diff(
    s: &Workspace,
    k: &Kit,
    index: usize,
    row_id: &str,
    ordinal: usize,
    file: &TurnFile,
) -> Option<El> {
    let key = format!("turn-summary-file-{index}-{row_id}-{ordinal}");
    if !live(s).expanded.contains(&(index, key)) {
        return None;
    }
    let owner = (index, row_id.to_owned(), file.path.clone());
    let document = live(s).panels.turn_summary_diffs.get(&owner)?;
    let height = crate::code_view::inline_height(&document.diff).clamp(64.0, RECORDED_DIFF_HEIGHT);
    let palette = theme::inline_diff(k);
    let get = owner.clone();
    let edit = owner.clone();
    let keyboard = owner.clone();
    let diff_key = format!("turn-summary-diff-{index}-{row_id}-{ordinal}");
    let view = DiffView::new(
        move |s: &Workspace| &live(s).panels.turn_summary_diffs[&get].diff,
        move |s: &mut Workspace| {
            &mut live_mut(s)
                .panels
                .turn_summary_diffs
                .get_mut(&edit)
                .expect("recorded turn diff")
                .diff
        },
    )
    .key(format!("{diff_key}/view"))
    .scroll_bar(true)
    .build(s, &palette)
    .focusable(true)
    .on_key(move |s: &mut Workspace, ev, tx| {
        crate::code_view::key(
            &mut live_mut(s)
                .panels
                .turn_summary_diffs
                .get_mut(&keyboard)
                .expect("recorded turn diff")
                .diff,
            ev,
            tx,
        )
    });
    Some(
        col().key(diff_key).w_full().pl(20.0).pr(4.0).pb(2.0).child(
            col()
                .w_full()
                .h(height)
                .min_h(0.0)
                .padding(1.0)
                .radius(6.0)
                .clip_rounded(6.0)
                .fill(k.c.bg_base)
                .border(1.0, k.c.border_muted)
                .child(view),
        ),
    )
}

fn check_row(summary: &TurnSummary, k: &Kit) -> Option<El> {
    let passed = summary.passed();
    let failed = summary.failed();
    let neutral = summary.neutral();
    if passed + failed + neutral == 0 {
        return None;
    }
    let (color, label) = if failed > 0 {
        let passed = if passed > 0 {
            format!(" · {passed} passed")
        } else {
            String::new()
        };
        (
            k.c.danger.fg,
            format!("{} check{} failed{passed}", failed, plural(failed)),
        )
    } else if passed > 0 {
        let neutral = if neutral > 0 {
            format!(" · {neutral} neutral")
        } else {
            String::new()
        };
        (
            k.c.success.fg,
            format!("{} check{} passed{neutral}", passed, plural(passed)),
        )
    } else {
        (
            k.c.text_muted,
            format!("{} check{} neutral", neutral, plural(neutral)),
        )
    };
    Some(
        row()
            .gap(6.0)
            .center_y()
            .child(
                rune::el()
                    .size(6.0, 6.0)
                    .radius(3.0)
                    .fill(color)
                    .a11y_hidden(),
            )
            .child(ui::caption(label, k)),
    )
}

fn summary_counts(summary: &TurnSummary, k: &Kit) -> Option<El> {
    summary
        .files
        .iter()
        .any(|file| file.additions.is_some() || file.deletions.is_some())
        .then(|| line_counts(summary.additions(), summary.deletions(), k))
}

fn line_counts(added: u64, removed: u64, k: &Kit) -> El {
    row()
        .center_y()
        .gap(6.0)
        .child(ui::caption(format!("+{added}"), k).color(if added == 0 {
            k.c.text_muted
        } else {
            k.c.success.fg
        }))
        .child(
            ui::caption(format!("−{removed}"), k).color(if removed == 0 {
                k.c.text_muted
            } else {
                k.c.danger.fg
            }),
        )
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

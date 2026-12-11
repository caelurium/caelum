use std::{collections::HashMap, rc::Rc};

use caelum_core::application::Entry;
use caelum_core::application::presentation::{self, TurnFile, TurnSummary};
use caelum_core::checkpoints::check_turn_patch_format;
use rune::{El, col, icon, row, text};
use rune_kit::{Kit, diff::DiffView};

use crate::live::{live, live_mut};
use crate::{Workspace, quiet_button, theme, ui};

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

/// Recorded edits belong to the answer; keep its actions and timing on one line.
pub fn footer(
    s: &Workspace,
    k: &Kit,
    index: usize,
    position: usize,
    row_id: &str,
    entry: &Entry,
) -> Option<El> {
    let summary = summary(s, k, index, position, row_id);
    let mut actions = actions(s, k, index, position, row_id, entry)?;
    let footer = col().w_full().gap(4.0).children(summary);
    if let Some((trigger, detail)) = latency(s, k, index, position, row_id, entry) {
        if presentation::completed_at(entry).is_some() {
            actions = actions.child(
                text("·")
                    .font(k.ty.small)
                    .color(k.c.text_faint)
                    .a11y_hidden(),
            );
        }
        actions = actions.child(trigger);
        Some(footer.child(actions).children(detail))
    } else {
        Some(footer.child(actions))
    }
}

fn actions(
    s: &Workspace,
    k: &Kit,
    index: usize,
    position: usize,
    row_id: &str,
    entry: &Entry,
) -> Option<El> {
    let session = live(s).app.sessions.get(index)?;
    let copy_key = format!("copy-response-{index}-{row_id}");
    let feedback_key = copy_key.clone();
    let body = presentation::entry_text(entry);
    let mut bar = row()
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(2.0)
        .key(format!("response-actions-{index}-{row_id}"))
        .child(
            crate::copy_feedback::button(s, &copy_key, "Copy response")
                .on_press_tx(move |s: &mut Workspace, tx| {
                    crate::copy_feedback::text(s, tx, feedback_key.clone(), body.clone());
                })
                .build(k)
                .key(copy_key),
        );
    if let Some(target) = fork_target(session, position) {
        let blocker = live(s).app.history_blocker(index);
        let mut fork = quiet_button(&ui::FORK, "Fork conversation")
            .disabled(blocker.is_some())
            .on_press(move |s: &mut Workspace| {
                crate::commands::history(
                    s,
                    index,
                    caelum_core::application::HistoryAction::Fork,
                    Some(target.clone()),
                );
            })
            .build(k)
            .key(format!("fork-response-{index}-{row_id}"));
        if let Some(blocker) = blocker {
            fork = fork.help(blocker);
        }
        bar = bar.child(fork);
    }
    let bookmarked = session.is_bookmarked(&entry.id);
    let bookmark_id = entry.id.clone();
    bar = bar.child(
        quiet_button(
            &ui::BOOKMARK,
            if bookmarked {
                "Remove bookmark"
            } else {
                "Bookmark message"
            },
        )
        .on_press(move |s: &mut Workspace| {
            live_mut(s).app.toggle_bookmark(index, bookmark_id.clone());
        })
        .build(k)
        .color(if bookmarked {
            k.c.text_accent
        } else {
            k.c.icon_muted
        })
        .key(format!("bookmark-response-{index}-{row_id}")),
    );
    if let Some(at) = presentation::completed_at(entry) {
        bar = bar.child(
            text(presentation::relative(at, live(s).feed.displayed_at()))
                .font(k.ty.small)
                .color(k.c.text_faint)
                .pl(6.0)
                .key(format!("response-time-{index}-{row_id}")),
        );
    }
    Some(bar)
}

/// The history entry that opens this turn, only when the active provider can target it.
fn fork_target(session: &caelum_core::application::Session, position: usize) -> Option<String> {
    let prompt = presentation::turn_prompt(&session.conversation.entries, position)?;
    if session.previous_scope(prompt).is_some() || prompt.optimistic() {
        return None;
    }
    match session.scope.provider {
        caelum_core::application::Provider::OpenCode if prompt.id.starts_with("opencode-") => {
            Some(prompt.id.clone())
        }
        caelum_core::application::Provider::Codex if prompt.id.starts_with("codex-") => {
            Some(prompt.id.clone())
        }
        _ => None,
    }
}

fn latency(
    s: &Workspace,
    k: &Kit,
    index: usize,
    position: usize,
    row_id: &str,
    entry: &Entry,
) -> Option<(El, Option<El>)> {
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
    let recorded = recorded_actions(s, k, index, position, row_id, &summary);
    let mut strip = col().w_full().gap(2.0).key(root);
    if !summary.files.is_empty() {
        strip = strip.mt(6.0).child(ui::divider(k).mb(4.0));
    }

    if summary.files.len() >= 3 {
        let toggle = format!("turn-summary-toggle-{index}-{row_id}");
        let open = live.expanded.contains(&(index, toggle.clone()));
        let mut toggle_row = row()
            .center_y()
            .min_h(28.0)
            .flex_wrap()
            .gap(7.0)
            .grow(1.0)
            .min_w(0.0)
            .child(ui::disclosure(open, k))
            .child(
                text(format!("Edited {} files", summary.files.len()))
                    .font(theme::row_title(k))
                    .color(k.c.text_base)
                    .truncate(),
            )
            .children(counts(&summary).map(|(a, d)| diff_counts(a, d, k)))
            .children(checks);
        toggle_row = k
            .interactive(toggle_row)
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
        strip = strip.child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(toggle_row)
                .children(recorded),
        );
        if open {
            strip = strip.child(file_list(s, k, index, row_id, &summary));
        }
    } else if let [file] = summary.files.as_slice() {
        strip = strip
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(6.0)
                    .child(file_row(s, k, index, row_id, 0, &summary, file).grow(1.))
                    .children(recorded),
            )
            .children(checks)
            .children(recorded_diff(s, k, index, row_id, 0, file));
    } else {
        if !summary.files.is_empty() {
            strip = strip.child(file_list(s, k, index, row_id, &summary));
        }
        if checks.is_some() || !recorded.is_empty() {
            strip = strip.child(
                row()
                    .w_full()
                    .flex_wrap()
                    .center_y()
                    .gap(4.0)
                    .children(checks)
                    .child(rune::el().grow(1.0))
                    .children(recorded),
            );
        }
    }
    Some(strip)
}

fn recorded_actions(
    s: &Workspace,
    k: &Kit,
    index: usize,
    position: usize,
    row_id: &str,
    summary: &Rc<TurnSummary>,
) -> Vec<El> {
    let mut actions = Vec::new();
    if let Some(checkpoint) = checkpoint_for_turn(s, index, position, summary)
        && summary
            .files
            .iter()
            .all(|file| check_turn_patch_format(&file.patch).is_ok())
    {
        let checkpoint_id = checkpoint.id.clone();
        let summary = Rc::clone(summary);
        actions.push(inline_action(
            k,
            "Undo",
            &format!("turn-summary-undo-{index}-{row_id}"),
            "Review and restore the edits recorded for this turn",
            move |s: &mut Workspace| {
                let edits = summary
                    .files
                    .iter()
                    .map(|file| caelum_core::checkpoints::TurnEdit {
                        path: file.path.clone(),
                        patch: file.patch.clone(),
                    })
                    .collect();
                crate::commands::open_turn_checkpoint(s, index, &checkpoint_id, edits);
            },
        ));
    }
    if summary
        .files
        .iter()
        .any(|file| !file.patch.trim().is_empty())
    {
        let summary = Rc::clone(summary);
        let owner = row_id.to_owned();
        actions.push(inline_action(
            k,
            "Review",
            &format!("turn-summary-review-{index}-{row_id}"),
            "Open every recorded diff from this turn",
            move |s: &mut Workspace| review_turn(s, index, &owner, &summary),
        ));
    }
    actions
}

fn checkpoint_for_turn(
    s: &Workspace,
    index: usize,
    position: usize,
    summary: &TurnSummary,
) -> Option<caelum_core::checkpoints::TurnCheckpoint> {
    if summary.files.is_empty() {
        return None;
    }
    let session = live(s).app.sessions.get(index)?;
    let entries = &session.conversation.entries;
    let assistant = entries.get(position)?;
    if entries
        .get(position + 1..)?
        .iter()
        .any(|entry| entry.kind() == caelum_core::application::EntryKind::User)
    {
        return None;
    }
    if assistant.id.starts_with("handoff-") || session.previous_scope(assistant).is_some() {
        return None;
    }
    let prompt = presentation::turn_prompt(entries, position)?;
    if prompt.optimistic()
        || prompt.id.starts_with("handoff-")
        || session.previous_scope(prompt).is_some()
    {
        return None;
    }
    let turn_id = assistant.metadata["turnId"].as_str();
    let prompt = caelum_core::application::split_context(&prompt.text).0;
    caelum_core::checkpoints::for_turn(&session.checkpoints, prompt, turn_id).cloned()
}

fn inline_action(
    k: &Kit,
    label: &str,
    key: &str,
    help: &str,
    on_press: impl Fn(&mut Workspace) + 'static,
) -> El {
    k.interactive(
        text(label)
            .font(k.ty.ui_medium)
            .color(k.c.text_muted)
            .px(5.0)
            .py(4.0)
            .radius(4.0),
    )
    .key(key.to_owned())
    .role("button")
    .label(label.to_owned())
    .help(help.to_owned())
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
    .on_press(on_press)
}

fn review_turn(s: &mut Workspace, index: usize, row_id: &str, summary: &Rc<TurnSummary>) {
    live_mut(s)
        .expanded
        .insert((index, format!("turn-summary-toggle-{index}-{row_id}")));
    for (ordinal, file) in summary.files.iter().enumerate() {
        if file.patch.trim().is_empty() {
            continue;
        }
        let key = format!("turn-summary-file-{index}-{row_id}-{ordinal}");
        open_file(s, index, row_id, &key, file);
    }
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
    let mut line = row()
        .w_full()
        .min_w(0.0)
        .center_y()
        .gap(7.0)
        .min_h(28.0)
        .child(icon(&ui::FILE, 13.0).color(k.c.icon_muted).a11y_hidden())
        .child(crate::code_view::file_label(&file.path, k).grow(1.0))
        .children(file.counts().map(|(a, d)| diff_counts(a, d, k)))
        .children(patch.then(|| ui::disclosure(open, k)));
    if summary.files.len() >= 3 {
        line = line.pl(20.0);
    }
    line = line.key(key.clone()).role("group");
    if !patch {
        return line;
    }
    let summary = Rc::clone(summary);
    let owner_id = row_id.to_owned();
    k.interactive(line)
        .key(key.clone())
        .role("button")
        .label(format!("Open recorded diff for {}", file.path))
        .help(&file.path)
        .expanded(open)
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace| {
            if let Some(file) = summary.files.get(ordinal) {
                toggle_file(s, index, &owner_id, &key, file);
            }
        })
}

fn open_file(s: &mut Workspace, index: usize, row_id: &str, key: &str, file: &TurnFile) {
    if file.patch.trim().is_empty() {
        return;
    }
    let owner = (index, row_id.to_owned(), file.path.clone());
    let live = live_mut(s);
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

fn toggle_file(s: &mut Workspace, index: usize, row_id: &str, key: &str, file: &TurnFile) {
    if live_mut(s).expanded.remove(&(index, key.to_owned())) {
        return;
    }
    open_file(s, index, row_id, key, file);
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

fn diff_counts(additions: u64, deletions: u64, k: &Kit) -> El {
    row()
        .center_y()
        .gap(5.0)
        .child(
            text(format!("+{additions}"))
                .font(k.ty.small_medium)
                .color(k.c.success.fg),
        )
        .child(
            text(format!("-{deletions}"))
                .font(k.ty.small_medium)
                .color(k.c.danger.fg),
        )
}

fn counts(summary: &TurnSummary) -> Option<(u64, u64)> {
    let additions = summary.files.iter().filter_map(|file| file.additions);
    let deletions = summary.files.iter().filter_map(|file| file.deletions);
    let additions: u64 = additions.sum();
    let deletions: u64 = deletions.sum();
    (summary.files.iter().any(|file| file.additions.is_some())
        || summary.files.iter().any(|file| file.deletions.is_some()))
    .then_some((additions, deletions))
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

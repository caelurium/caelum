use std::collections::{HashMap, HashSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use caelum_core::application::{
    Entry, EntryKind, Session,
    presentation::{self, Outcome},
};
use rune::{El, col, row, text};
use rune_kit::{Kit, glyphs};

use crate::{Workspace, live::live_mut, quiet_button, ui};

const MIN_FOLD_STEPS: usize = 3;
const MAX_CACHED_FOLDS: usize = 16;
pub(super) const KEY_PREFIX: &str = "work-fold-";

#[derive(Clone)]
pub(crate) enum Row {
    Entry(Range<usize>),
    FoldedWork {
        start: usize,
        key: String,
        children: Vec<String>,
        steps: usize,
        duration_ms: Option<u64>,
        expanded: bool,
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
            // The expanded disclosure is a header row; its entries are rows of their own.
            Self::FoldedWork {
                steps, expanded, ..
            } => {
                if *expanded {
                    0
                } else {
                    *steps
                }
            }
        }
    }
}

pub(crate) fn key(session: &Session, entry: &Entry) -> String {
    format!("{KEY_PREFIX}{}", session.transcript_id(entry))
}

fn foldable_step(entries: &[Entry], range: &Range<usize>) -> bool {
    if range.len() != 1 {
        return false;
    }
    let Some(entry) = entries.get(range.start) else {
        return false;
    };
    if !matches!(entry.kind(), EntryKind::Tool | EntryKind::Reasoning)
        || !entry.complete()
        || entry.background()
        || entry.name == "subagent"
    {
        return false;
    }
    matches!(
        presentation::entry_outcome(entry),
        Outcome::Success | Outcome::Neutral | Outcome::Unknown
    )
}

fn turn_finished(
    entries: &[Entry],
    rows: &[Range<usize>],
    run_end: usize,
    session: &Session,
) -> bool {
    let after = rows.get(run_end.saturating_sub(1)).map_or(0, |row| row.end);
    let boundary = entries[after..]
        .iter()
        .position(|entry| entry.kind() == EntryKind::User)
        .map_or(entries.len(), |offset| after + offset);
    if boundary == entries.len() && session.working() {
        return false;
    }
    let mut answer = false;
    for entry in &entries[after..boundary] {
        if !entry.complete() {
            return false;
        }
        answer |= entry.kind() == EntryKind::Assistant && presentation::entry_visible(entry);
    }
    answer
}

fn duration(
    entries: &[Entry],
    rows: &[Range<usize>],
    run: Range<usize>,
    answer: Option<&Entry>,
) -> Option<u64> {
    let first = rows
        .get(run.start)
        .and_then(|row| entries.get(row.start))
        .and_then(|entry| entry.started_at);
    let end = rows
        .get(run.end.saturating_sub(1))
        .and_then(|row| entries.get(row.start))
        .and_then(|entry| entry.metadata["ended"].as_u64())
        .or_else(|| {
            answer.and_then(|entry| {
                entry
                    .started_at
                    .or(entry.metadata["outputStartedAt"].as_u64())
            })
        });
    if let Some((start, end)) = first.zip(end)
        && end > start
    {
        return Some(end - start);
    }
    let summed: u64 = rows[run.clone()]
        .iter()
        .filter_map(|row| entries.get(row.start))
        .filter_map(presentation::entry_duration)
        .sum();
    (summed > 0).then_some(summed)
}

pub(super) fn fold(
    entries: &[Entry],
    rows: &[Range<usize>],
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
        if end - i >= MIN_FOLD_STEPS && turn_finished(entries, rows, end, session) {
            let run = i..end;
            let start = rows[i].start;
            let key = key(session, &entries[start]);
            let children: Vec<_> = rows[run.clone()]
                .iter()
                .filter_map(|row| entries.get(row.start))
                .map(|entry| session.transcript_id(entry).into_owned())
                .collect();
            let open = expanded.contains(&(index, key.clone()))
                || children
                    .iter()
                    .any(|child| expanded.contains(&(index, child.clone())));
            let answer = rows.get(end).and_then(|row| entries.get(row.start));
            out.push(Row::FoldedWork {
                start,
                key,
                children,
                steps: run.len(),
                duration_ms: duration(entries, rows, run.clone(), answer),
                expanded: open,
            });
            if open {
                out.extend(rows[run].iter().cloned().map(Row::Entry));
            }
            i = end;
            continue;
        }
        out.extend(rows[i..end].iter().cloned().map(Row::Entry));
        i = end;
    }
    out
}

#[derive(Default)]
pub(crate) struct Cache {
    sessions: HashMap<usize, Cached>,
}

struct Cached {
    key: CacheKey,
    rows: Rc<Vec<Row>>,
    version: u64,
}

#[derive(Hash, PartialEq, Eq)]
struct CacheKey {
    rows_generation: u64,
    working: bool,
    entries_len: usize,
    entries_ptr: usize,
    raw_rows_ptr: usize,
    raw_rows_len: usize,
    raw_rows_hash: u64,
    expanded_hash: u64,
}

impl Cache {
    pub(crate) fn get_or_build(
        &mut self,
        index: usize,
        session: &Session,
        raw_rows: &Rc<Vec<Range<usize>>>,
        raw_rows_hash: u64,
        expanded: &HashSet<(usize, String)>,
    ) -> (Rc<Vec<Row>>, u64) {
        let key = CacheKey {
            rows_generation: session.conversation.rows_generation(),
            working: session.working(),
            entries_len: session.conversation.entries.len(),
            entries_ptr: session.conversation.entries.as_ptr() as usize,
            raw_rows_ptr: Rc::as_ptr(raw_rows) as usize,
            raw_rows_len: raw_rows.len(),
            raw_rows_hash,
            expanded_hash: expanded_hash(index, expanded),
        };
        if let Some(cached) = self.sessions.get(&index)
            && cached.key == key
        {
            return (cached.rows.clone(), cached.version);
        }
        let rows = Rc::new(fold(
            &session.conversation.entries,
            raw_rows,
            expanded,
            session,
            index,
        ));
        let mut version = DefaultHasher::new();
        key.hash(&mut version);
        rows.len().hash(&mut version);
        for row in rows.iter() {
            row.start().hash(&mut version);
            row.len().hash(&mut version);
            if let Row::FoldedWork { key, expanded, .. } = row {
                key.hash(&mut version);
                expanded.hash(&mut version);
            }
        }
        let version = version.finish();
        if self.sessions.len() >= MAX_CACHED_FOLDS && !self.sessions.contains_key(&index) {
            self.sessions.clear();
        }
        self.sessions.insert(
            index,
            Cached {
                key,
                rows: rows.clone(),
                version,
            },
        );
        (rows, version)
    }
}

fn expanded_hash(index: usize, expanded: &HashSet<(usize, String)>) -> u64 {
    let mut hash = 0u64;
    for (owner, key) in expanded {
        if *owner != index {
            continue;
        }
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        hash ^= hasher.finish();
    }
    hash
}

pub(super) fn folded_row(
    index: usize,
    work: &Row,
    padding: f32,
    prefix: &str,
    density: crate::theme::Density,
    k: &Kit,
) -> El {
    let Row::FoldedWork {
        key,
        children,
        steps,
        duration_ms,
        expanded,
        ..
    } = work
    else {
        return col();
    };
    let label = match duration_ms {
        Some(ms) => format!("Worked for {}", presentation::duration(*ms)),
        None => "Worked".into(),
    };
    let anchor = format!("{prefix}-{key}");
    let help = if *expanded {
        "Hide intermediate steps".to_owned()
    } else {
        format!(
            "Show {steps} intermediate step{}",
            if *steps == 1 { "" } else { "s" }
        )
    };
    let toggle_key = key.clone();
    let children = children.clone();
    let open = *expanded;
    let button = k
        .interactive(
            row()
                .center_y()
                .gap(6.0)
                .px(6.0)
                .py(4.0)
                .radius(6.0)
                .child(text(&label).font(k.ty.small_medium).color(k.c.text_muted))
                .child(ui::disclosure(*expanded, k)),
        )
        .key(anchor.clone())
        .role("button")
        .label(&label)
        .description(&help)
        .help(&help)
        .expanded(*expanded)
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press_tx(move |s: &mut Workspace, tx| {
            tx.keep_on_screen(anchor.clone());
            let set = &mut live_mut(s).expanded;
            if open {
                set.remove(&(index, toggle_key.clone()));
                for child in &children {
                    set.remove(&(index, child.clone()));
                }
            } else {
                set.insert((index, toggle_key.clone()));
            }
        });
    col()
        .w_full()
        .px(padding)
        .py(density.folded_py)
        .child(button)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::rows_cache::RowsCache;
    use caelum_core::application::{Provider, Scope, Workspace as Application};
    use serde_json::json;

    fn app(entries: Vec<Entry>) -> (Application, usize) {
        let mut app = Application::default();
        let index = app.new_session(Scope {
            project: "/project".into(),
            provider: Provider::OpenCode,
        });
        app.sessions[index].conversation.entries = entries;
        (app, index)
    }

    fn rows(entries: &[Entry]) -> Vec<Range<usize>> {
        (0..entries.len()).map(|i| i..i + 1).collect()
    }

    fn tool(id: &str, start: u64, end: u64) -> Entry {
        let mut entry = Entry::new(id.into(), EntryKind::Tool, String::new(), true);
        entry.name = "bash".into();
        entry.started_at = Some(start);
        entry.metadata = json!({"ended": end, "durationMs": end - start});
        entry
    }

    fn turn() -> Vec<Entry> {
        let mut entries = vec![
            Entry::new(
                "prompt".into(),
                EntryKind::User,
                "Fix the retry".into(),
                true,
            ),
            Entry::new(
                "think".into(),
                EntryKind::Reasoning,
                "Check the timer".into(),
                true,
            ),
            tool("read", 2000, 5000),
            tool("run", 6000, 54000),
            tool("patch", 55000, 74000),
        ];
        entries[1].started_at = Some(1000);
        entries[1].metadata = json!({"ended": 3000});
        let mut answer = Entry::new(
            "answer".into(),
            EntryKind::Assistant,
            "The retry path is fixed.".into(),
            true,
        );
        answer.started_at = Some(75000);
        answer.metadata = json!({"outputDurationMs": 75000, "ended": 75000});
        entries.push(answer);
        entries
    }

    #[test]
    fn folds_completed_work_with_canonical_elapsed_and_toggles_in_both_directions() {
        let entries = turn();
        let raw = rows(&entries);
        let (app, index) = app(entries);
        let session = &app.sessions[index];
        let mut expanded = HashSet::new();

        let folded = fold(
            &session.conversation.entries,
            &raw,
            &expanded,
            session,
            index,
        );
        assert_eq!(folded.len(), 3);
        assert!(matches!(
            &folded[1],
            Row::FoldedWork {
                steps: 4,
                duration_ms: Some(73000),
                expanded: false,
                ..
            }
        ));

        expanded.insert((index, key(session, &session.conversation.entries[1])));
        let open = fold(
            &session.conversation.entries,
            &raw,
            &expanded,
            session,
            index,
        );
        assert_eq!(open.len(), 7);
        assert!(matches!(
            &open[1],
            Row::FoldedWork {
                steps: 4,
                expanded: true,
                ..
            }
        ));
        assert_eq!(
            open[2..6].iter().map(Row::start).collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );
        assert_eq!(open[6].start(), 5);

        expanded.clear();
        let closed = fold(
            &session.conversation.entries,
            &raw,
            &expanded,
            session,
            index,
        );
        assert_eq!(closed.len(), 3);
    }

    #[test]
    fn failures_never_fold_and_finished_turns_still_collapse_successes() {
        for variant in ["error", "exit", "interrupted"] {
            let mut entries = turn();
            entries.insert(4, tool("failed", 56000, 60000));
            match variant {
                "error" => entries[4].error = "The command failed".into(),
                "exit" => entries[4].metadata["exit"] = 2.into(),
                _ => {
                    let (mut app, index) = app(Vec::new());
                    app.sessions[index].conversation.history(
                        Provider::Codex,
                        &[json!({"status":"completed","items":[
                            {"id":"prompt","type":"userMessage","content":[{"text":"Fix it"}]},
                            {"id":"a","type":"commandExecution","command":"cargo test","status":"completed"},
                            {"id":"b","type":"commandExecution","command":"cargo check","status":"completed"},
                            {"id":"c","type":"commandExecution","command":"cargo fmt","status":"completed"},
                            {"id":"failed","type":"commandExecution","command":"cargo test","status":"cancelled"},
                            {"id":"answer","type":"agentMessage","text":"Done"}
                        ]})],
                        false,
                    );
                    let session = &app.sessions[index];
                    let raw = rows(&session.conversation.entries);
                    let folded = fold(
                        &session.conversation.entries,
                        &raw,
                        &HashSet::new(),
                        session,
                        index,
                    );
                    assert!(matches!(&folded[1], Row::FoldedWork { steps: 3, .. }));
                    assert_eq!(folded[2].start(), 4);
                    assert!(
                        presentation::entry_outcome(&session.conversation.entries[4])
                            == Outcome::Interrupted
                    );
                    continue;
                }
            }
            let (app, index) = app(entries);
            let session = &app.sessions[index];
            let raw = rows(&session.conversation.entries);
            let folded = fold(
                &session.conversation.entries,
                &raw,
                &HashSet::new(),
                session,
                index,
            );
            assert!(matches!(&folded[1], Row::FoldedWork { steps: 3, .. }));
            assert_eq!(folded[2].start(), 4);
            assert_eq!(
                presentation::entry_outcome(&session.conversation.entries[4]),
                Outcome::Failure
            );
        }
    }

    #[test]
    fn active_work_stays_visible_until_the_turn_finishes() {
        let entries = vec![
            Entry::new("prompt".into(), EntryKind::User, "Fix it".into(), true),
            tool("read", 1000, 2000),
            tool("run", 3000, 4000),
            tool("patch", 5000, 6000),
        ];
        let mut running = Entry::new("verify".into(), EntryKind::Tool, String::new(), false);
        running.name = "bash".into();
        running.started_at = Some(7000);
        let mut entries = entries;
        entries.push(running);
        let (mut app, index) = app(entries);
        app.sessions[index].conversation.set_working(true);
        let session = &app.sessions[index];
        let raw = rows(&session.conversation.entries);
        let folded = fold(
            &session.conversation.entries,
            &raw,
            &HashSet::new(),
            session,
            index,
        );
        assert!(folded.iter().all(|row| matches!(row, Row::Entry(_))));
    }

    #[test]
    fn cache_reuses_rows_until_the_disclosure_changes() {
        let entries = turn();
        let raw = Rc::new(rows(&entries));
        let (app, index) = app(entries);
        let session = &app.sessions[index];
        let mut cache = Cache::default();
        let mut expanded = HashSet::new();

        let (first, first_version) = cache.get_or_build(index, session, &raw, 7, &expanded);
        let (second, second_version) = cache.get_or_build(index, session, &raw, 7, &expanded);
        assert!(Rc::ptr_eq(&first, &second));
        assert_eq!(first_version, second_version);

        expanded.insert((index, key(session, &session.conversation.entries[1])));
        let (open, open_version) = cache.get_or_build(index, session, &raw, 7, &expanded);
        assert!(!Rc::ptr_eq(&first, &open));
        assert_ne!(first_version, open_version);
        assert!(matches!(open[1], Row::FoldedWork { expanded: true, .. }));
        let (open_again, open_again_version) =
            cache.get_or_build(index, session, &raw, 7, &expanded);
        assert!(Rc::ptr_eq(&open, &open_again));
        assert_eq!(open_version, open_again_version);
    }

    #[test]
    fn density_participates_in_raw_row_cache_invalidation() {
        use caelum_core::application::TranscriptDensity;

        let mut entries = vec![Entry::new(
            "prompt".into(),
            EntryKind::User,
            "Run the checks".into(),
            true,
        )];
        for i in 0..34 {
            entries.push(tool(&format!("run-{i}"), 1_000 + i * 100, 1_050 + i * 100));
        }
        entries.push(Entry::new(
            "answer".into(),
            EntryKind::Assistant,
            "All checks passed.".into(),
            true,
        ));
        let (app, index) = app(entries);
        let mut rows_cache = RowsCache::default();
        let (comfortable, _) = rows_cache.get_or_build(
            index,
            &app.sessions[index],
            false,
            TranscriptDensity::Comfortable,
        );
        let (compact, compact_hash) = rows_cache.get_or_build(
            index,
            &app.sessions[index],
            false,
            TranscriptDensity::Compact,
        );
        assert!(!Rc::ptr_eq(&comfortable, &compact));
        let (again, again_hash) = rows_cache.get_or_build(
            index,
            &app.sessions[index],
            false,
            TranscriptDensity::Compact,
        );
        assert!(Rc::ptr_eq(&compact, &again));
        assert_eq!(compact_hash, again_hash);
    }

    #[test]
    fn live_idle_transitions_invalidate_folds_without_rebuilding_raw_rows_or_other_sessions() {
        let mut entries = vec![Entry::new(
            "prompt".into(),
            EntryKind::User,
            "Run the checks".into(),
            true,
        )];
        for i in 0..34 {
            entries.push(tool(&format!("run-{i}"), 1_000 + i * 100, 1_050 + i * 100));
        }
        let mut answer = Entry::new(
            "answer".into(),
            EntryKind::Assistant,
            "All checks passed.".into(),
            true,
        );
        answer.started_at = Some(5_000);
        answer.metadata = json!({"ended": 5_100});
        entries.push(answer);
        let (mut app, index) = app(entries);
        app.sessions[index].conversation.set_working(true);
        let other = app.new_session(Scope {
            project: "/project".into(),
            provider: Provider::OpenCode,
        });
        app.sessions[other].conversation.entries = turn();

        let mut rows_cache = RowsCache::default();
        let mut folds = Cache::default();
        let expanded = HashSet::new();
        let (raw, rows_hash) = rows_cache.get_or_build(
            index,
            &app.sessions[index],
            false,
            caelum_core::application::TranscriptDensity::Comfortable,
        );
        assert!(app.sessions[index].conversation.entries.len() > 32);
        let (live, live_version) =
            folds.get_or_build(index, &app.sessions[index], &raw, rows_hash, &expanded);
        assert!(live.iter().all(|row| matches!(row, Row::Entry(_))));
        let (same_raw, same_hash) = rows_cache.get_or_build(
            index,
            &app.sessions[index],
            false,
            caelum_core::application::TranscriptDensity::Comfortable,
        );
        assert!(Rc::ptr_eq(&raw, &same_raw));
        assert_eq!(rows_hash, same_hash);
        let (same_live, same_live_version) =
            folds.get_or_build(index, &app.sessions[index], &raw, rows_hash, &expanded);
        assert!(Rc::ptr_eq(&live, &same_live));
        assert_eq!(live_version, same_live_version);

        let (other_raw, other_hash) = rows_cache.get_or_build(
            other,
            &app.sessions[other],
            false,
            caelum_core::application::TranscriptDensity::Comfortable,
        );
        let (other_fold, other_version) = folds.get_or_build(
            other,
            &app.sessions[other],
            &other_raw,
            other_hash,
            &expanded,
        );

        app.sessions[index].conversation.set_working(false);
        let (idle_raw, idle_hash) = rows_cache.get_or_build(
            index,
            &app.sessions[index],
            false,
            caelum_core::application::TranscriptDensity::Comfortable,
        );
        assert!(Rc::ptr_eq(&raw, &idle_raw));
        assert_eq!(rows_hash, idle_hash);
        let (idle, idle_version) =
            folds.get_or_build(index, &app.sessions[index], &idle_raw, idle_hash, &expanded);
        assert!(!Rc::ptr_eq(&live, &idle));
        assert_ne!(live_version, idle_version);
        assert!(matches!(idle[1], Row::FoldedWork { steps: 34, .. }));

        let (other_again, other_again_version) = folds.get_or_build(
            other,
            &app.sessions[other],
            &other_raw,
            other_hash,
            &expanded,
        );
        assert!(Rc::ptr_eq(&other_fold, &other_again));
        assert_eq!(other_version, other_again_version);

        app.sessions[index].conversation.set_working(true);
        let (active_raw, active_hash) = rows_cache.get_or_build(
            index,
            &app.sessions[index],
            false,
            caelum_core::application::TranscriptDensity::Comfortable,
        );
        assert!(Rc::ptr_eq(&raw, &active_raw));
        assert_eq!(rows_hash, active_hash);
        let (active, active_version) = folds.get_or_build(
            index,
            &app.sessions[index],
            &active_raw,
            active_hash,
            &expanded,
        );
        assert_ne!(idle_version, active_version);
        assert!(active.iter().all(|row| matches!(row, Row::Entry(_))));
    }
}

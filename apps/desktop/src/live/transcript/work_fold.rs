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

use crate::{
    Workspace,
    activity::group::{self, Disclosure, Step},
    live::live_mut,
    quiet_button, ui,
};

const MAX_CACHED_FOLDS: usize = 16;
const KEY_PREFIX: &str = "work-fold-";

pub(crate) enum Row {
    Entry(Range<usize>),
    Step(Range<usize>),
    // Only folded groups need disclosure data. Keep ordinary rows to three words.
    FoldedWork {
        start: usize,
        group: Box<Disclosure>,
    },
}

const _: () = assert!(size_of::<Row>() <= 3 * size_of::<usize>());

impl Row {
    pub(super) fn start(&self) -> usize {
        match self {
            Self::Entry(range) | Self::Step(range) => range.start,
            Self::FoldedWork { start, .. } => *start,
        }
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Entry(range) | Self::Step(range) => range.len(),
            // The expanded disclosure is a header row; its entries are rows of their own.
            Self::FoldedWork { group, .. } if group.expanded() => 0,
            Self::FoldedWork { group, .. } => group.counts.len(),
        }
    }
}

pub(crate) fn key(session: &Session, entry: &Entry) -> String {
    format!("{KEY_PREFIX}{}", session.transcript_id(entry))
}

fn step(entries: &[Entry], range: &Range<usize>) -> Option<(Step, Outcome)> {
    if range.len() != 1 {
        return None;
    }
    let entry = entries.get(range.start)?;
    let kind = Step::entry(entry)?;
    match presentation::entry_outcome(entry) {
        Outcome::Interrupted => None,
        outcome => Some((kind, outcome)),
    }
}

fn duration(entries: &[Entry], rows: &[Range<usize>], run: Range<usize>) -> Option<u64> {
    // Parallel calls can finish out of order. Don't count the wait for a later prompt.
    let steps = || rows[run.clone()].iter().map(|r| &entries[r.start]);
    let first = steps().filter_map(|step| step.started_at).min();
    let end = steps()
        .filter_map(|step| step.metadata["ended"].as_u64())
        .max()
        .or_else(|| {
            let answer = entries.get(rows.get(run.end)?.start)?;
            if answer.kind() != EntryKind::Assistant {
                return None;
            }
            answer
                .started_at
                .or(answer.metadata["outputStartedAt"].as_u64())
        });
    if let Some((start, end)) = first.zip(end)
        && end > start
    {
        return Some(end - start);
    }
    let summed: u64 = steps().filter_map(presentation::entry_duration).sum();
    (summed > 0).then_some(summed)
}

pub(super) fn fold(
    entries: &[Entry],
    rows: &[Range<usize>],
    expanded: &HashSet<(usize, String)>,
    session: &Session,
    index: usize,
) -> Vec<Row> {
    // Keep inspected results visible as groups form or grow.
    // Each id has at most two keys in the set: the step and its disclosure.
    let mut open = HashMap::<&str, [Option<&str>; 2]>::new();
    for (owner, key) in expanded {
        if *owner == index {
            if let Some(id) = key.strip_prefix(KEY_PREFIX) {
                open.entry(id).or_default()[1] = Some(key);
            } else {
                open.entry(key).or_default()[0] = Some(key);
            }
        }
    }
    let mut out = Vec::with_capacity(rows.len());
    for (run, counts) in group::runs(rows, |r| step(entries, r)) {
        let Some(mut counts) = counts else {
            out.extend(rows[run].iter().cloned().map(Row::Entry));
            continue;
        };
        // Hidden rows and multi-entry steps can separate row and entry offsets.
        counts.running = counts.running.map(|i| rows[i].start);
        let start = rows[run.start].start;
        let mut open_keys = Vec::new();
        if !open.is_empty() {
            for r in &rows[run.clone()] {
                if let Some(keys) = open.get(session.transcript_id(&entries[r.start]).as_ref()) {
                    open_keys.extend(keys.iter().flatten().map(|k| (*k).to_owned()));
                }
            }
        }
        let group = Disclosure {
            key: key(session, &entries[start]),
            counts,
            duration_ms: duration(entries, rows, run.clone()),
            open_keys,
        };
        let expanded = group.expanded();
        out.push(Row::FoldedWork {
            start,
            group: Box::new(group),
        });
        if expanded {
            out.extend(rows[run].iter().cloned().map(Row::Step));
        }
    }
    out
}

#[derive(Default)]
pub(crate) struct Cache {
    sessions: HashMap<usize, Cached>,
}

struct Cached {
    raw_rows: Rc<Vec<Range<usize>>>,
    raw_rows_hash: u64,
    fold: Option<FoldKey>,
    rows: Rc<Vec<Row>>,
    version: u64,
}

#[derive(PartialEq, Eq)]
struct FoldKey {
    rows_generation: u64,
    entries_len: usize,
    entries_ptr: usize,
    last_complete: bool,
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
        group_tool_calls: bool,
    ) -> (Rc<Vec<Row>>, u64) {
        let entries = &session.conversation.entries;
        let key = group_tool_calls.then(|| FoldKey {
            rows_generation: session.conversation.rows_generation(),
            entries_len: entries.len(),
            entries_ptr: entries.as_ptr() as usize,
            last_complete: entries.last().is_some_and(Entry::complete),
            expanded_hash: expanded_hash(index, expanded),
        });
        // RowsCache rebuilds small transcripts on every commit. Their ids may
        // be unchanged even when a hidden entry has shifted the actual ranges.
        if let Some(cached) = self.sessions.get(&index)
            && cached.fold == key
            && cached.raw_rows_hash == raw_rows_hash
            && (Rc::ptr_eq(&cached.raw_rows, raw_rows) || cached.raw_rows == *raw_rows)
        {
            return (cached.rows.clone(), cached.version);
        }
        let rows = Rc::new(if group_tool_calls {
            fold(entries, raw_rows, expanded, session, index)
        } else {
            raw_rows.iter().cloned().map(Row::Entry).collect()
        });
        let version = if group_tool_calls {
            folded_version(raw_rows_hash, &rows)
        } else {
            raw_rows_hash
        };
        if self.sessions.len() >= MAX_CACHED_FOLDS && !self.sessions.contains_key(&index) {
            self.sessions.clear();
        }
        self.sessions.insert(
            index,
            Cached {
                raw_rows: raw_rows.clone(),
                raw_rows_hash,
                fold: key,
                rows: rows.clone(),
                version,
            },
        );
        (rows, version)
    }
}

// Rune uses this only to reconcile virtual row keys. Tool progress can
// change the disclosure's contents without changing any of those keys.
fn folded_version(raw_rows_hash: u64, rows: &[Row]) -> u64 {
    let mut version = DefaultHasher::new();
    raw_rows_hash.hash(&mut version);
    for (i, row) in rows.iter().enumerate() {
        if let Row::FoldedWork { group, .. } = row {
            i.hash(&mut version);
            row.len().hash(&mut version);
            group.key.hash(&mut version);
        }
    }
    version.finish()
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

pub(super) fn toggle(s: &mut Workspace, index: usize, group: &Disclosure) {
    let set = &mut live_mut(s).expanded;
    if group.expanded() {
        for key in &group.open_keys {
            set.remove(&(index, key.clone()));
        }
    } else {
        set.insert((index, group.key.clone()));
    }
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
                .key(dismiss_key.into()),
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
        assert_eq!(folded[1].len(), 4);
        assert!(matches!(
            &folded[1],
            Row::FoldedWork { group, .. } if group.duration_ms == Some(73000)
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
        assert_eq!(open[1].len(), 0);
        assert!(open[2..6].iter().all(|row| matches!(row, Row::Step(_))));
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
    fn failures_stay_in_the_group_but_interruptions_end_it() {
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
                    assert_eq!(folded[1].len(), 3);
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
            assert_eq!(folded[1].len(), 5);
            assert_eq!(folded[2].start(), 6);
            assert_eq!(
                presentation::entry_outcome(&session.conversation.entries[4]),
                Outcome::Failure
            );
        }
    }

    #[test]
    fn out_of_order_results_keep_one_group_and_an_inspected_step_open() {
        let entries = vec![
            Entry::new("prompt".into(), EntryKind::User, "Fix it".into(), true),
            tool("read", 1000, 2000),
            tool("run", 3000, 4000),
            tool("patch", 5000, 6000),
            Entry::new(
                "opencode-tool-slow".into(),
                EntryKind::Tool,
                String::new(),
                false,
            ),
            tool("check", 7000, 8000),
            tool("lint", 8000, 9000),
            tool("test", 9000, 10000),
        ];
        let (mut app, index) = app(entries);
        app.sessions[index].conversation.set_working(true);
        let session = &app.sessions[index];
        let raw = rows(&session.conversation.entries);
        let expanded = HashSet::from([
            (index, key(session, &session.conversation.entries[5])),
            (index, key(session, &session.conversation.entries[7])),
            (index, "test".to_owned()),
        ]);
        let before = fold(
            &session.conversation.entries,
            &raw,
            &expanded,
            session,
            index,
        );
        let Row::FoldedWork { group: running, .. } = &before[1] else {
            panic!()
        };
        assert_eq!(running.counts.len(), 7);
        assert_eq!(running.open_keys.len(), 3);
        assert_eq!(before[5].start(), 4);
        app.sessions[index].conversation.apply(
            Provider::OpenCode,
            "session.tool.success",
            &json!({"id":"slow","name":"bash","_created":14000}),
        );
        let session = &app.sessions[index];
        let after = fold(
            &session.conversation.entries,
            &raw,
            &expanded,
            session,
            index,
        );
        let Row::FoldedWork { group, .. } = &after[1] else {
            panic!()
        };
        assert_eq!(group.key, running.key);
        assert_eq!(group.counts.len(), running.counts.len());
        assert_eq!(group.duration_ms, Some(13000));
        assert_eq!(group.open_keys, running.open_keys);
        assert_eq!(
            after[2..].iter().map(Row::start).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6, 7]
        );
    }

    #[test]
    fn cache_reuses_rows_until_the_disclosure_or_grouping_preference_changes() {
        let entries = turn();
        let raw = Rc::new(rows(&entries));
        let (app, index) = app(entries);
        let session = &app.sessions[index];
        let mut cache = Cache::default();
        let mut expanded = HashSet::new();

        let (first, first_version) = cache.get_or_build(index, session, &raw, 7, &expanded, true);
        let (second, second_version) = cache.get_or_build(index, session, &raw, 7, &expanded, true);
        assert!(Rc::ptr_eq(&first, &second));
        assert_eq!(first_version, second_version);

        expanded.insert((index, key(session, &session.conversation.entries[1])));
        let (open, open_version) = cache.get_or_build(index, session, &raw, 7, &expanded, true);
        assert!(!Rc::ptr_eq(&first, &open));
        assert_ne!(first_version, open_version);
        assert_eq!(open[1].len(), 0);
        let (open_again, open_again_version) =
            cache.get_or_build(index, session, &raw, 7, &expanded, true);
        assert!(Rc::ptr_eq(&open, &open_again));
        assert_eq!(open_version, open_again_version);

        let (flat, flat_version) = cache.get_or_build(index, session, &raw, 7, &expanded, false);
        assert_ne!(flat_version, open_version);
        assert_eq!(flat.len(), raw.len());
        assert!(flat.iter().all(|r| matches!(r, Row::Entry(_))));
        expanded.clear();
        let (same_flat, _) = cache.get_or_build(index, session, &raw, 7, &expanded, false);
        assert!(Rc::ptr_eq(&flat, &same_flat));
    }

    #[test]
    fn short_transcripts_reuse_folds_but_refresh_outcomes_without_rekeying() {
        let mut entries = turn();
        entries[4] = Entry::new("patch".into(), EntryKind::Tool, String::new(), false);
        let (mut app, index) = app(entries);
        let mut raw = RowsCache::default();
        let mut cache = Cache::default();
        let expanded = HashSet::new();
        let mut render = |session: &Session| {
            let (rows, hash) = raw.get_or_build(index, session, false);
            cache.get_or_build(index, session, &rows, hash, &expanded, true)
        };
        let session = &mut app.sessions[index];
        let (first, version) = render(session);
        assert!(matches!(
            &first[1],
            Row::FoldedWork { group, .. } if group.counts.running == Some(4)
        ));
        let (again, _) = render(session);
        assert!(Rc::ptr_eq(&first, &again));

        session.conversation.settle();
        let (updated, updated_version) = render(session);
        assert!(matches!(
            &updated[1],
            Row::FoldedWork { group, .. } if group.counts.running.is_none()
        ));
        assert_eq!(version, updated_version);
    }

    #[test]
    fn equal_visible_ids_do_not_hide_a_change_in_entry_offsets() {
        let (app, index) = app(turn());
        let session = &app.sessions[index];
        let mut cache = Cache::default();
        let expanded = HashSet::new();
        let mut render = |start| {
            let raw = Rc::new(vec![0..1, start..start + 1]);
            cache
                .get_or_build(index, session, &raw, 7, &expanded, false)
                .0
        };
        assert_eq!(render(1)[1].start(), 1);
        assert_eq!(render(2)[1].start(), 2);
    }

    #[test]
    fn peaceful_mode_changes_which_raw_rows_are_visible() {
        let entries = (0..34).map(|i| tool(&format!("run-{i}"), 1, 2)).collect();
        let (app, index) = app(entries);
        let session = &app.sessions[index];
        let mut rows_cache = RowsCache::default();
        let (normal, _) = rows_cache.get_or_build(index, session, false);
        let (peaceful, _) = rows_cache.get_or_build(index, session, true);
        assert_eq!(normal.len(), 34);
        assert!(peaceful.is_empty());
    }

    #[test]
    fn live_idle_transitions_keep_the_same_groups_and_do_not_rebuild_other_sessions() {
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
        let (raw, rows_hash) = rows_cache.get_or_build(index, &app.sessions[index], false);
        assert!(app.sessions[index].conversation.entries.len() > 32);
        let (live, live_version) = folds.get_or_build(
            index,
            &app.sessions[index],
            &raw,
            rows_hash,
            &expanded,
            true,
        );
        assert_eq!(live[1].len(), 34);
        let (same_raw, same_hash) = rows_cache.get_or_build(index, &app.sessions[index], false);
        assert!(Rc::ptr_eq(&raw, &same_raw));
        assert_eq!(rows_hash, same_hash);
        let (same_live, same_live_version) = folds.get_or_build(
            index,
            &app.sessions[index],
            &raw,
            rows_hash,
            &expanded,
            true,
        );
        assert!(Rc::ptr_eq(&live, &same_live));
        assert_eq!(live_version, same_live_version);

        let (other_raw, other_hash) = rows_cache.get_or_build(other, &app.sessions[other], false);
        let (other_fold, other_version) = folds.get_or_build(
            other,
            &app.sessions[other],
            &other_raw,
            other_hash,
            &expanded,
            true,
        );

        app.sessions[index].conversation.set_working(false);
        let (idle_raw, idle_hash) = rows_cache.get_or_build(index, &app.sessions[index], false);
        assert!(Rc::ptr_eq(&raw, &idle_raw));
        assert_eq!(rows_hash, idle_hash);
        let (idle, idle_version) = folds.get_or_build(
            index,
            &app.sessions[index],
            &idle_raw,
            idle_hash,
            &expanded,
            true,
        );
        assert!(Rc::ptr_eq(&live, &idle));
        assert_eq!(live_version, idle_version);

        let (other_again, other_again_version) = folds.get_or_build(
            other,
            &app.sessions[other],
            &other_raw,
            other_hash,
            &expanded,
            true,
        );
        assert!(Rc::ptr_eq(&other_fold, &other_again));
        assert_eq!(other_version, other_again_version);

        app.sessions[index].conversation.set_working(true);
        let (active_raw, active_hash) = rows_cache.get_or_build(index, &app.sessions[index], false);
        assert!(Rc::ptr_eq(&raw, &active_raw));
        assert_eq!(rows_hash, active_hash);
        let (active, active_version) = folds.get_or_build(
            index,
            &app.sessions[index],
            &active_raw,
            active_hash,
            &expanded,
            true,
        );
        assert_eq!(idle_version, active_version);
        assert!(Rc::ptr_eq(&idle, &active));
    }
}

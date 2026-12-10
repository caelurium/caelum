use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    ops::Range,
    rc::Rc,
};

use caelum_core::application::{EntryKind, Session, TranscriptDensity};
use rune::Span;
use rune_kit::{Kit, syntax};

#[derive(Default)]
pub(crate) struct Caches {
    pub(crate) rows: RefCell<RowsCache>,
    pub(crate) turn_summaries: RefCell<crate::panels::SummaryCache>,
    pub(crate) folds: RefCell<super::transcript::work_fold::Cache>,
}

#[derive(Default)]
pub(crate) struct RowsCache {
    sessions: HashMap<usize, CachedRows>,
    subagents: HashMap<usize, CachedSubagents>,
}

struct CachedSubagents {
    key: SubagentKey,
    has_any: bool,
    running: usize,
}

#[derive(PartialEq, Eq)]
struct SubagentKey {
    rows_generation: u64,
    entries_len: usize,
    entries_ptr: usize,
    last_id_ptr: usize,
    last_complete: bool,
}

struct CachedRows {
    key: RowsKey,
    visible: Rc<Vec<Range<usize>>>,
    rows_hash: u64,
}

#[derive(PartialEq, Eq)]
struct RowsKey {
    peaceful: bool,
    density: TranscriptDensity,
    rows_generation: u64,
    entries_len: usize,
    entries_ptr: usize,
    first_id_ptr: usize,
    last_id_ptr: usize,
    last_complete: bool,
    remote_id_ptr: usize,
}

impl RowsCache {
    pub(crate) fn has_subagents(&mut self, index: usize, session: &Session) -> bool {
        self.subagent_stats(index, session).0
    }

    pub(crate) fn running_subagents(&mut self, index: usize, session: &Session) -> usize {
        self.subagent_stats(index, session).1
    }

    fn subagent_stats(&mut self, index: usize, session: &Session) -> (bool, usize) {
        let entries = &session.conversation.entries;
        let key = SubagentKey {
            rows_generation: session.conversation.rows_generation(),
            entries_len: entries.len(),
            entries_ptr: entries.as_ptr() as usize,
            last_id_ptr: entries.last().map_or(0, |e| e.id.as_ptr() as usize),
            last_complete: entries.last().is_some_and(|e| e.complete()),
        };
        if let Some(cached) = self.subagents.get(&index)
            && cached.key == key
        {
            return (cached.has_any, cached.running);
        }
        let has_any = entries
            .iter()
            .any(|e| e.kind() == EntryKind::Tool && e.name == "subagent");
        let running = if has_any {
            caelum_core::application::subagents::running(entries)
        } else {
            0
        };
        if self.subagents.len() >= 128 && !self.subagents.contains_key(&index) {
            self.subagents.clear();
        }
        self.subagents.insert(
            index,
            CachedSubagents {
                key,
                has_any,
                running,
            },
        );
        (has_any, running)
    }

    pub(crate) fn get_or_build(
        &mut self,
        index: usize,
        session: &Session,
        peaceful: bool,
        density: TranscriptDensity,
    ) -> (Rc<Vec<Range<usize>>>, u64) {
        let entries = &session.conversation.entries;
        let key = RowsKey {
            peaceful,
            density,
            rows_generation: session.conversation.rows_generation(),
            entries_len: entries.len(),
            entries_ptr: entries.as_ptr() as usize,
            first_id_ptr: entries.first().map_or(0, |e| e.id.as_ptr() as usize),
            last_id_ptr: entries.last().map_or(0, |e| e.id.as_ptr() as usize),
            last_complete: entries.last().is_some_and(|e| e.complete()),
            remote_id_ptr: session
                .remote_id
                .as_deref()
                .map_or(0, |id| id.as_ptr() as usize),
        };
        let hit = entries.len() > 32 && self.sessions.get(&index).is_some_and(|c| c.key == key);
        if !hit {
            let mut hasher = DefaultHasher::new();
            index.hash(&mut hasher);
            peaceful.hash(&mut hasher);
            let visible: Rc<Vec<_>> = Rc::new(
                crate::subagents::transcript_rows(entries)
                    .filter(|row| {
                        caelum_core::application::presentation::entry_visible_in_mode(
                            &entries[row.start],
                            peaceful,
                        )
                    })
                    .inspect(|row| {
                        session.transcript_id(&entries[row.start]).hash(&mut hasher);
                        row.len().hash(&mut hasher);
                    })
                    .collect(),
            );
            let rows_hash = hasher.finish();
            if self.sessions.len() >= 16 && !self.sessions.contains_key(&index) {
                self.sessions.clear();
            }
            self.sessions.insert(
                index,
                CachedRows {
                    key,
                    visible,
                    rows_hash,
                },
            );
        }
        let cached = &self.sessions[&index];
        (cached.visible.clone(), cached.rows_hash)
    }
}

type HighlightTokens = Rc<[(Range<usize>, syntax::Paint)]>;

thread_local! {
    static HIGHLIGHT_CACHE: RefCell<HashMap<u64, HighlightTokens>> =
        RefCell::new(HashMap::new());
}

pub(crate) fn highlight(k: &Kit, language: Option<&str>, text: &str) -> Vec<Span> {
    let mut hasher = DefaultHasher::new();
    language.hash(&mut hasher);
    text.hash(&mut hasher);
    let key = hasher.finish();
    let theme = syntax::SyntaxTheme::from_kit(k);
    HIGHLIGHT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(tokens) = cache.get(&key) {
            return theme.spans(tokens, 0);
        }
        let tokens = syntax::highlight(language, text);
        let spans = theme.spans(&tokens, 0);
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert(key, tokens);
        spans
    })
}

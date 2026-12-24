use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    ops::Range,
    rc::Rc,
};

use caelum_core::application::{EntryKind, Session, subagents};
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
    launches: Vec<usize>,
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
        !self.subagent_launches(index, session).is_empty()
    }

    /// Cache each child's launch, not its input state. A request can arrive or
    /// clear without changing the parent transcript, even on a resumed child.
    pub(crate) fn subagent_launches(&mut self, index: usize, session: &Session) -> &[usize] {
        let entries = &session.conversation.entries;
        let key = SubagentKey {
            rows_generation: session.conversation.rows_generation(),
            entries_len: entries.len(),
            entries_ptr: entries.as_ptr() as usize,
            last_id_ptr: entries.last().map_or(0, |e| e.id.as_ptr() as usize),
            last_complete: entries.last().is_some_and(|e| e.complete()),
        };
        if self.subagents.get(&index).is_none_or(|c| c.key != key) {
            let mut launches = HashMap::new();
            for (i, entry) in entries.iter().enumerate() {
                if entry.kind() != EntryKind::Tool || entry.name != "subagent" {
                    continue;
                }
                let id = subagents::child_id(entry).unwrap_or(&entry.id);
                // Prefer the latest live launch over a finished join.
                let previous = launches.entry(id).or_insert(i);
                if !entry.complete() || entries[*previous].complete() {
                    *previous = i;
                }
            }
            if self.subagents.len() >= 128 && !self.subagents.contains_key(&index) {
                self.subagents.clear();
            }
            self.subagents.insert(
                index,
                CachedSubagents {
                    key,
                    launches: launches.into_values().collect(),
                },
            );
        }
        &self.subagents[&index].launches
    }

    pub(crate) fn get_or_build(
        &mut self,
        index: usize,
        session: &Session,
        peaceful: bool,
    ) -> (Rc<Vec<Range<usize>>>, u64) {
        let entries = &session.conversation.entries;
        let key = RowsKey {
            peaceful,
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
    let theme = crate::theme::syntax(k);
    HIGHLIGHT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(tokens) = cache.get(&key) {
            return theme.spans(tokens, 0);
        }
        let tokens = syntax::Highlighter::builtin().highlight(language, text);
        let spans = theme.spans(&tokens, 0);
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert(key, tokens);
        spans
    })
}

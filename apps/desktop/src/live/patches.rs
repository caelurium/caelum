//! Patch inputs alone determine preview content. Output, timing and status events
//! should not reformat tool details or disturb a native diff's selection/scroll.
use super::Live;
use caelum_core::application::{Entry, EntryKind, presentation::Tool};
use rune::Tx;
use std::collections::HashMap;
use std::time::Duration;

#[cfg(test)]
mod tests;

type Key = (usize, String);
const MAX_ENTRIES: usize = 48;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const SCROLL_SETTLE_SECS: f64 = 0.08;

#[derive(Default)]
pub(super) struct Inputs {
    values: HashMap<Key, Source>,
    bytes: usize,
    last_scroll: [Option<(usize, u32)>; 2],
    scroll_settle_at: Option<f64>,
}

struct Source {
    position: usize,
    kind: EntryKind,
    name: String,
    input: String,
}

impl Source {
    fn bytes(&self) -> usize {
        self.name.len() + self.input.len()
    }
}

impl Inputs {
    fn unchanged(&mut self, key: &Key, position: usize, entry: &Entry) -> bool {
        let Some(cached) = self.values.get_mut(key) else {
            return false;
        };
        cached.position = position;
        cached.kind == entry.kind() && cached.name == entry.name && cached.input == entry.input
    }

    fn remove(&mut self, key: &Key) {
        if let Some(source) = self.values.remove(key) {
            self.bytes -= key.1.len() + source.bytes();
        }
    }

    fn remember(&mut self, key: &Key, position: usize, entry: &Entry) {
        self.remove(key);
        let bytes = key
            .1
            .len()
            .saturating_add(entry.name.len())
            .saturating_add(entry.input.len());
        if self.values.len() < MAX_ENTRIES && bytes <= MAX_BYTES - self.bytes {
            self.values.insert(
                key.clone(),
                Source {
                    position,
                    kind: entry.kind(),
                    name: entry.name.clone(),
                    input: entry.input.clone(),
                },
            );
            self.bytes += bytes;
        }
    }

    fn retain(&mut self, visible: impl Fn(&Key) -> bool) {
        self.values.retain(|key, source| {
            if visible(key) {
                true
            } else {
                self.bytes -= key.1.len() + source.bytes();
                false
            }
        });
    }
}

impl Live {
    pub(super) fn sync_patches_for_poll(&mut self, tx: &mut Tx) -> bool {
        let primary = (self.panels.screen == crate::panels::Screen::Conversation)
            .then_some(self.app.selected)
            .flatten();
        let current = [primary, self.secondary_session()].map(|index| {
            let index = index?;
            let position = self.reading.get(index)?.current();
            (position.offset[1] < position.max[1] - 1.0)
                .then_some((index, position.offset[1].to_bits()))
        });
        let previous = std::mem::replace(&mut self.patch_inputs.last_scroll, current);
        if current == [None, None] {
            self.patch_inputs.scroll_settle_at = None;
        } else if previous
            .into_iter()
            .zip(current)
            .any(|pair| matches!(pair, (Some((i, old)), Some((j, new))) if i == j && old != new))
        {
            self.patch_inputs.scroll_settle_at = Some(self.clock + SCROLL_SETTLE_SECS);
        }
        if let Some(deadline) = self.patch_inputs.scroll_settle_at {
            if self.clock < deadline {
                tx.wake_after(Duration::from_secs_f64((deadline - self.clock).max(0.001)));
                return false;
            }
            self.patch_inputs.scroll_settle_at = None;
        }
        self.sync_patches()
    }

    pub(super) fn sync_patches(&mut self) -> bool {
        let visible = |key: &Key| {
            self.visible_entries.contains(key) || self.secondary_visible_entries.contains(key)
        };
        self.patch_inputs.retain(visible);
        let mut changed = false;
        for key @ (index, id) in self.visible_entries.union(&self.secondary_visible_entries) {
            if self.collapsed_patches.contains(key) {
                continue;
            }
            let position = self
                .patch_inputs
                .values
                .get(key)
                .map(|source| source.position);
            let entry = self.app.sessions.get(*index).and_then(|session| {
                let entries = &session.conversation.entries;

                position
                    .and_then(|i| {
                        entries
                            .get(i)
                            .filter(|e| session.transcript_id(e) == id.as_str())
                            .map(|e| (i, e))
                    })
                    .or_else(|| {
                        entries
                            .iter()
                            .enumerate()
                            .find(|(_, e)| session.transcript_id(e) == id.as_str())
                    })
            });
            let Some((position, entry)) = entry else {
                self.patch_inputs.remove(key);
                changed |= self.patches.remove(key).is_some();
                continue;
            };
            if self.patch_inputs.unchanged(key, position, entry) {
                continue;
            }
            let tool = Tool::from_entry(entry, 0);
            if tool.patch.is_empty() {
                changed |= self.patches.remove(key).is_some();
            } else {
                changed |= self.patches.entry(key.clone()).or_default().patch(
                    tool.paths.first().map(String::as_str).unwrap_or("Patch"),
                    &tool.patch,
                );
            }

            self.patch_inputs.remember(key, position, entry);
        }
        if self.patches.len() > MAX_ENTRIES {
            self.patches.retain(|key, _| visible(key));
        }
        changed
    }
}

use std::{collections::BTreeMap, ops::Range, sync::Arc};

use super::{Pending, Session, Workspace};
use crate::application::{
    paste, AttachmentKind, Command, PasteKind, Reply, Scope, Task, TaskReply,
};

struct Loading {
    scope: Scope,
    range: Range<usize>,
    original: String,
    kind: PasteKind,
    label: String,
}

#[derive(Default)]
pub(super) struct State {
    loading: BTreeMap<u64, Loading>,
    replaced: Option<Range<usize>>,
}

impl Session {
    pub fn loading_pastes(&self) -> impl Iterator<Item = (u64, PasteKind, &str)> {
        self.paste
            .loading
            .iter()
            .filter(|(_, p)| p.scope == self.scope)
            .map(|(&id, p)| (id, p.kind, p.label.as_str()))
    }

    pub fn keep_paste_as_text(&mut self, request: u64) {
        self.paste.loading.remove(&request);
    }

    pub fn sync_side_draft_text(&mut self, text: &str) {
        if self.side_draft != text {
            if !text.is_empty() && self.side_exchange().is_none() {
                self.note_draft_edit();
            }
            text.clone_into(&mut self.side_draft);
        }
    }

    pub(super) fn note_draft_edit(&mut self) {
        // One edit invalidates the reservation; a later prune rearms this hook.
        if let Some(guard) = self.prune_guard.take() {
            guard.mark_busy(&self.scope.project);
        }
    }

    /// Mirror a native edit, retaining pending lookups only for untouched text.
    pub fn sync_draft_text(&mut self, text: &str) {
        if self.draft == text {
            return;
        }
        if !text.is_empty() {
            self.note_draft_edit();
        }
        if !self.paste.loading.is_empty() || self.attachments.iter().any(|a| a.can_restore_paste())
        {
            let old = self.draft.as_bytes();
            let new = text.as_bytes();
            let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
            let suffix = old[start..]
                .iter()
                .rev()
                .zip(new[start..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            self.rebase_pastes(start..old.len() - suffix, new.len() - start - suffix);
        }
        text.clone_into(&mut self.draft);
    }

    fn rebase_pastes(&mut self, old: Range<usize>, inserted: usize) {
        self.paste.loading.retain(|_, p| {
            if old.end <= p.range.start {
                p.range = p.range.start - old.len() + inserted..p.range.end - old.len() + inserted;
                true
            } else {
                old.start >= p.range.end
            }
        });
        for original in self
            .attachments
            .iter_mut()
            .filter_map(|a| a.original_paste.as_mut())
        {
            if original.at > old.start {
                original.at = original.at.saturating_sub(old.end) + old.start + inserted;
            }
        }
    }

    pub(super) fn reserved_attachments(&self) -> usize {
        self.attaching + self.attachments.len() + self.paste.loading.len()
    }

    /// The editor replays this deletion in its own undo history.
    pub fn take_replaced_paste(&mut self) -> Option<Range<usize>> {
        self.paste.replaced.take()
    }

    /// Convert a captured chip back to its exact pasted text, including URL fragments.
    pub fn restore_paste(&mut self, id: &str) -> Option<(usize, Arc<str>)> {
        let i = self
            .attachments
            .iter()
            .position(|a| a.id == id && a.can_restore_paste())?;
        let original = self.attachments.remove(i).original_paste?;
        let at = self.draft.floor_char_boundary(original.at);
        self.rebase_pastes(at..at, original.text.len());
        self.draft.insert_str(at, &original.text);
        Some((at, original.text))
    }
}

impl Workspace {
    /// Observe a paste into the given selection. Until the snapshot arrives its text
    /// stays in the draft and can be edited, sent, or saved normally.
    pub fn paste_text(&mut self, index: usize, selection: Range<usize>, text: &str) -> Option<u64> {
        let (kind, label) = paste::describe(text)?;
        let session = &mut self.sessions[index];
        if session.archived()
            || session.forgotten()
            || session.draft.get(selection.clone()).is_none()
        {
            return None;
        }
        let original = text.replace("\r\n", "\n");
        self.worktree_lifecycle
            .guard
            .mark_busy(&session.scope.project);
        let range = selection.start..selection.start + original.len();
        session.rebase_pastes(selection.clone(), original.len());
        session.draft.replace_range(selection, &original);
        if session.reserved_attachments() >= 16 {
            session.attachment_error(label, "Attach at most 16 items per message".into());
            return None;
        }
        session.attachment_errors.retain(|(name, _)| *name != label);
        let scope = session.scope.clone();
        let task = Task::HydratePaste {
            project: scope.project.clone(),
            text: original.clone(),
        };
        let request = self.request(Command::Task(task), Pending::HydratePaste(index));
        self.sessions[index].paste.loading.insert(
            request,
            Loading {
                scope,
                range,
                original,
                kind,
                label,
            },
        );
        Some(request)
    }

    pub(super) fn finish_paste(
        &mut self,
        index: usize,
        request: u64,
        result: Result<Reply, String>,
    ) {
        let session = &mut self.sessions[index];
        let Some(paste) = session.paste.loading.remove(&request) else {
            return;
        };
        if session.scope != paste.scope
            || session.draft.get(paste.range.clone()) != Some(&paste.original)
            || session.archived()
            || session.forgotten()
        {
            return;
        }
        match result {
            Ok(Reply::Task(TaskReply::Hydrated(mut attachment)))
                if attachment.kind == AttachmentKind::Paste =>
            {
                attachment.paste_kind = Some(paste.kind);
                attachment.original_paste = Some(paste::Original {
                    at: paste.range.start,
                    text: paste.original.into(),
                });
                if self.attach(index, attachment) {
                    let session = &mut self.sessions[index];
                    session.rebase_pastes(paste.range.clone(), 0);
                    session.draft.replace_range(paste.range.clone(), "");
                    session.paste.replaced = Some(paste.range);
                }
            }
            other => session.attachment_error(
                paste.label,
                other
                    .err()
                    .unwrap_or_else(|| "Unexpected paste response".into()),
            ),
        }
    }
}

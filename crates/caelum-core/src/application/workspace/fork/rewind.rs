//! Validate a rewind against its provider turn and the reviewed working tree.
use super::super::controls::Status;
use super::{Command, FilePreview, ForkBoundary, Pending, Phase, Request, Workspace};

impl Workspace {
    pub(super) fn matching_git_checkpoint(
        &self,
        index: usize,
        turn: &str,
        prompt_label: &str,
    ) -> Option<String> {
        let session = self.sessions.get(index)?;
        if let Some(cp) = session
            .checkpoints
            .iter()
            .find(|cp| cp.turn_id.as_deref() == Some(turn))
        {
            return Some(cp.tree_oid.clone());
        }
        let excerpt: String = prompt_label.trim().chars().take(140).collect();
        // Old snapshots lack a provider turn ID. A matching excerpt is usable
        // only if both complete, unfiltered histories identify a single turn.
        let picker = self.fork_picker()?;
        if picker.has_older()
            || picker.target_entry.is_some()
            || picker
                .points
                .iter()
                .filter(|p| p.label.chars().take(140).eq(excerpt.chars()))
                .count()
                != 1
        {
            return None;
        }
        let mut candidates = session.checkpoints.iter().filter(|cp| {
            cp.turn_id.is_none() && !excerpt.is_empty() && cp.prompt_excerpt == excerpt
        });
        let cp = candidates.next()?;
        candidates.next().is_none().then(|| cp.tree_oid.clone())
    }

    pub fn confirm_rewind(&mut self, files: bool) {
        let Some(p) = self.fork_picker() else { return };
        let Some(point) = p.confirmation() else {
            return;
        };
        if files
            && !matches!(p.file_preview(),Some(FilePreview::Available {paths, ..}) if !paths.is_empty())
        {
            return;
        }
        if files && self.checkout_active(&p.source.scope.project) {
            self.fork.as_mut().unwrap().error =
                Some("Wait for active work in this checkout, then confirm again.".into());
            return;
        }
        let (before, provider_files, restore) = match &point.boundary {
            ForkBoundary::CodexBefore(id) => {
                let restore = if files {
                    let Some(FilePreview::Available {
                        working_tree: Some(expected),
                        ..
                    }) = p.file_preview()
                    else {
                        return;
                    };
                    let Some(tree_oid) = self
                        .matching_git_checkpoint(p.index, id, &point.label)
                        .filter(|tree| Some(tree) == p.git_checkpoint.as_ref())
                    else {
                        return;
                    };
                    Some(crate::application::Task::RestoreCheckpoint {
                        project: p.source.scope.project.clone(),
                        tree_oid,
                        expected_worktree: Some(expected.clone()),
                        paths: None,
                        edits: None,
                    })
                } else {
                    None
                };
                (id.clone(), false, restore)
            }
            ForkBoundary::OpenCodeBefore(id) => (id.clone(), files, None),
            _ => return,
        };
        let index = p.index;
        let tip = p.tip.clone().expect("checkpoint from history");
        let admission = self.fork_source(index).and_then(|key| {
            if self.sessions[index].loading() {
                Err("Wait for history to finish loading, then confirm again.")
            } else {
                Ok(key)
            }
        });
        let source = match admission {
            Ok(key) => key,
            Err(e) => {
                self.fork.as_mut().unwrap().error = Some(e.into());
                return;
            }
        };
        self.sessions[index].controls = Status::Rewinding;
        let id = self.request(
            Command::Rewind {
                key: source.clone(),
                before,
                tip,
                files: provider_files,
            },
            Pending::Fork(Request::Rewind {
                index,
                source,
                restore,
            }),
        );
        let p = self.fork.as_mut().unwrap();
        p.error = None;
        p.phase = Phase::Creating(id);
    }
}

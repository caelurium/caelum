use super::{Pending, Workspace};
use crate::application::{Attachment, AttachmentKind, CodexPermissions, Command, Provider, Task};

impl Workspace {
    pub fn options_changed(&mut self, index: usize) {
        self.sessions[index].options_dirty = true;
    }

    pub fn set_effort(&mut self, index: usize, effort: Option<String>) {
        let session = &mut self.sessions[index];

        session.options.effort =
            effort.or_else(|| (session.scope.provider == Provider::OpenCode).then(String::new));
        self.options_changed(index);
    }

    pub fn set_permissions(&mut self, index: usize, permissions: CodexPermissions) {
        let scope = self.sessions[index].scope.clone();
        if scope.provider != Provider::Codex {
            return;
        }
        if permissions == CodexPermissions::FullAccess
            && self.sessions[index]
                .projects
                .as_ref()
                .is_some_and(|p| !p.is_empty())
        {
            self.sessions[index].error =
                Some("Remove additional projects before choosing full access.".into());
            return;
        }
        self.sessions[index].options.permissions = Some(permissions);
        self.options_changed(index);
        // Local provider defaults are shared across all projects.
        if crate::remote::native::checkout_id(&scope.project).is_none() {
            return;
        }
        self.edit_provider_options(&scope, |o| o.permissions = Some(permissions));
        if matches!(
            permissions,
            CodexPermissions::AutoWorkspace | CodexPermissions::FullAccess
        ) {
            self.apply_rules(&self.approvals.clone());
        }
    }

    pub fn set_home_permissions(&mut self, permissions: CodexPermissions) {
        let Some(scope) = self.home_scope() else {
            return;
        };
        if scope.provider != Provider::Codex {
            return;
        }
        let mut options = self.home_options();
        options.permissions = Some(permissions);
        self.home.draft.provider = Some(scope.provider);
        self.home.draft.options = options;
        if crate::remote::native::checkout_id(&scope.project).is_some() {
            self.edit_provider_options(&scope, |o| o.permissions = Some(permissions));
        }
    }

    pub fn attach(&mut self, index: usize, attachment: Attachment) -> bool {
        self.sessions[index].attachments.retain(|f| {
            !(f.kind == attachment.kind
                && match f.kind {
                    AttachmentKind::Image => f.content == attachment.content,
                    AttachmentKind::Paste => f.id == attachment.id,
                    _ => {
                        f.path == attachment.path
                            && f.start_line == attachment.start_line
                            && f.end_line == attachment.end_line
                    }
                })
        });
        if self.sessions[index].attachments.len() >= 16 {
            self.sessions[index].attachment_error(
                attachment.path,
                "Attach at most 16 items per message".into(),
            );
            return false;
        }
        self.sessions[index]
            .attachment_errors
            .retain(|(path, _)| *path != attachment.path);
        self.worktree_lifecycle
            .guard
            .mark_busy(&self.sessions[index].scope.project);
        self.sessions[index].attachments.push(attachment);
        true
    }

    /// Pending reads for this draft, in request order. Side-question completions
    /// have their own presentation and must not appear in the main composer.
    pub fn attachment_reads(&self, index: usize) -> Vec<(u64, &str)> {
        let mut reads: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(request, pending)| match pending {
                Pending::Attachment(owner, name)
                | Pending::Mention {
                    index: owner,
                    name,
                    side: false,
                    ..
                } if *owner == index => Some((*request, name.as_str())),
                _ => None,
            })
            .collect();
        reads.sort_unstable_by_key(|(request, _)| *request);
        reads
    }

    pub fn attach_file(&mut self, index: usize, path: String) {
        let task = Task::file_preview(&self.sessions[index].scope.project, &path);
        self.queue_attachment(index, path, task);
    }

    pub fn attach_image(&mut self, index: usize, name: String, bytes: Vec<u8>) {
        let task = Task::EncodeImage {
            project: self.sessions[index].scope.project.clone(),
            bytes,
        };
        self.queue_attachment(index, name, task);
    }

    fn queue_attachment(&mut self, index: usize, name: String, task: Task) {
        let session = &mut self.sessions[index];
        if session.reserved_attachments() >= 16 {
            session.attachment_error(name, "Attach at most 16 items per message".into());
            return;
        }
        session.attachment_errors.retain(|(path, _)| *path != name);
        self.worktree_lifecycle
            .guard
            .mark_busy(&session.scope.project);
        session.attaching += 1;
        self.request(Command::Task(task), Pending::Attachment(index, name));
    }

    pub fn complete_mention(
        &mut self,
        index: usize,
        token: crate::application::Completion,
        path: String,
        project: String,
        replacement: String,
    ) -> Option<u64> {
        self.mention(index, false, token, path, project, replacement)
    }

    pub fn complete_side_mention(
        &mut self,
        index: usize,
        token: crate::application::Completion,
        path: String,
        project: String,
        replacement: String,
    ) -> Option<u64> {
        self.mention(index, true, token, path, project, replacement)
    }

    pub fn mention_pending(&self, request: u64) -> bool {
        matches!(self.pending.get(&request), Some(Pending::Mention { .. }))
    }

    fn mention(
        &mut self,
        index: usize,
        side: bool,
        token: crate::application::Completion,
        path: String,
        project: String,
        replacement: String,
    ) -> Option<u64> {
        let session = &mut self.sessions[index];
        if session.attaching > 0 || (side && session.side_exchange().is_some()) {
            return None;
        }
        let draft = if side {
            &session.side_draft
        } else {
            &session.draft
        };
        if token.start > token.end || draft.get(token.start..token.end).is_none() {
            return None;
        }
        let draft = draft.clone();
        self.worktree_lifecycle
            .guard
            .mark_busy(&session.scope.project);
        session.attaching += 1;
        if side {
            session.set_side_context_error(None);
        } else {
            session.attachment_errors.retain(|(name, _)| *name != path);
        }
        session.completion_generation += 1;
        let pending = Pending::Mention {
            index,
            side,
            name: path.clone(),
            generation: session.completion_generation,
            draft,
            token: token.clone(),
            replacement,
        };
        let task = if token.kind == crate::application::CompletionKind::PullRequest {
            Task::AttachPullRequest { project, url: path }
        } else {
            Task::File { project, path }
        };
        Some(self.request(Command::Task(task), pending))
    }

    pub fn cancel_mentions(&mut self, index: usize) {
        let requests: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(id, p)| {
                matches!(p,Pending::Mention {index:i,..} if *i==index).then_some(*id)
            })
            .collect();
        for id in &requests {
            self.pending.remove(id);
        }
        self.outgoing.retain(|(id, _)| !requests.contains(id));
        self.sessions[index].attaching = self.sessions[index]
            .attaching
            .saturating_sub(requests.len());
        self.sessions[index].completion_generation += 1;
    }
}

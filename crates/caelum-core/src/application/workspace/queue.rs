use super::{submission::Origin, Pending, Workspace};
use crate::application::{inbox::Mutation, Command, Provider};

impl Workspace {
    pub fn resume_queue(&mut self, index: usize) {
        if !self.sessions[index].interactive() {
            return;
        }
        self.sessions[index].queue_state = super::QueueState::Active;
        self.resume_queue_inner(index);
    }

    /// Submit a prompt immediately ahead of queued work, interrupting an active turn if needed.
    pub fn send_now(&mut self, index: usize, prompt: String) -> bool {
        if index >= self.sessions.len() || !self.sessions[index].interactive() {
            return false;
        }
        self.send_with_priority(index, prompt, true)
    }

    pub(super) fn send_with_priority(
        &mut self,
        index: usize,
        prompt: String,
        prioritize: bool,
    ) -> bool {
        let scope = self.sessions[index].scope.clone();
        let skills = match self.resolve_skills(&scope, &prompt) {
            Ok(ids) => ids,
            Err(error) => {
                self.sessions[index].error = Some(error);
                return false;
            }
        };
        let accepted = self.send_draft_inner(index, prompt, skills, prioritize);
        if accepted {
            self.sessions[index].paste = Default::default();
        }
        accepted
    }

    /// Promote a local queued message to the front and dispatch it immediately,
    /// interrupting the active turn if one is running.
    pub fn send_queued_now(&mut self, index: usize, position: usize) -> bool {
        if index >= self.sessions.len() {
            return false;
        }
        let session = &self.sessions[index];
        if !session.interactive()
            || !session.inbox.items.is_empty()
            || position >= session.queue.len()
        {
            return false;
        }
        if let Some(blocker) = self.worktree_prune_blocker(&session.scope.project) {
            self.sessions[index].error = Some(blocker.into());
            return false;
        }
        if position > 0 {
            let item = self.sessions[index].queue.remove(position);
            self.sessions[index].queue.insert(0, item);
        }
        self.promote_front(index);
        true
    }

    pub(super) fn promote_front(&mut self, index: usize) {
        self.sessions[index].queue_state = super::QueueState::Active;
        self.sessions[index].error = None;
        if self.sessions[index].working() {
            self.cancel_keeping_queue(index);
        } else {
            if !self.sessions[index].loaded() || self.sessions[index].disconnected {
                self.refresh(index);
            }
            self.advance_queue(index);
        }
    }

    pub(super) fn resume_queue_inner(&mut self, index: usize) {
        if self.sessions[index].queue_state.is_paused() {
            self.sessions[index].queue_state = super::QueueState::Active;
        }
        self.sessions[index].error = None;
        if !self.sessions[index].loaded() || self.sessions[index].disconnected {
            self.refresh(index);
        }
        self.advance_queue(index);
    }

    pub fn refresh_inbox(&mut self, index: usize) {
        let session = &self.sessions[index];
        if session.scope.provider != Provider::OpenCode
            || !session.interactive()
            || !session.scope.provider_available()
            || self
                .pending
                .values()
                .any(|p| matches!(p, Pending::Inbox(i, _) if *i == index))
        {
            return;
        }
        if let Some(key) = session.key() {
            self.request(
                Command::Inbox(key),
                Pending::Inbox(index, session.inbox.revision),
            );
        }
    }

    pub fn retry_queued(&mut self, index: usize, id: &str) {
        if !self.sessions[index].interactive() {
            return;
        }
        if let Some(blocker) = self.worktree_prune_blocker(&self.sessions[index].scope.project) {
            self.sessions[index].error = Some(blocker.into());
            return;
        }
        if self.sessions[index]
            .inbox
            .items
            .iter()
            .any(|item| item.id == id && item.removing())
        {
            self.remove_queued(index, id);
            return;
        }
        let session = &mut self.sessions[index];
        let Some(key) = session.key() else {
            return;
        };
        let Some(item) = session
            .inbox
            .items
            .iter()
            .find(|v| v.id == id && !v.pending() && v.error().is_some())
        else {
            return;
        };
        let command = Command::Enqueue(key, id.into(), item.text.clone(), item.skills.clone());
        let request = self.request(command, Pending::Enqueue(index, id.into()));
        self.sessions[index]
            .inbox
            .start_mutation(id, request, Mutation::Enqueue);
    }

    pub fn remove_queued(&mut self, index: usize, id: &str) {
        if !self.sessions[index].interactive() {
            return;
        }
        let session = &mut self.sessions[index];
        let Some(key) = session.key() else {
            return;
        };
        if !session
            .inbox
            .items
            .iter()
            .any(|v| v.id == id && !v.pending())
        {
            return;
        }
        let request = self.request(
            Command::RemoveQueued(key, id.into()),
            Pending::RemoveQueued(index, id.into()),
        );
        self.sessions[index]
            .inbox
            .start_mutation(id, request, Mutation::Remove);
    }

    pub(super) fn advance_queue(&mut self, index: usize) {
        // Every completion revisits every session. Only sendable prompts
        // and prune notices need to wait for an in-flight inbox read.
        let session = &self.sessions[index];
        let blocker = self.worktree_prune_blocker(&session.scope.project);
        if blocker.is_none()
            && (session.queue.is_empty()
                || session.queue_paused()
                || !session.inbox.items.is_empty()
                || session.error.is_some()
                || !session.can_send())
        {
            return;
        }
        if self
            .pending
            .values()
            .any(|p| matches!(p, Pending::Inbox(i, _) if *i == index))
        {
            return;
        }
        if let Some(blocker) = blocker {
            self.sessions[index].error = Some(blocker.into());
            return;
        }
        let session = &mut self.sessions[index];
        let queued = session.queue.remove(0);
        let dirty = session.options_dirty || session.options != queued.options;
        self.submit_prompt(index, queued, Origin::Queue);
        self.sessions[index].options_dirty = dirty;
    }
}

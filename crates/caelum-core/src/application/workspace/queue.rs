use super::{
    submission::{Attempt, Intent, Origin},
    Pending, Session, Workspace,
};
use crate::application::{inbox::Mutation, Command, Provider, QueuedPrompt, SessionKey, Steering};

/// A Send now request belongs to its caller, never to the editable FIFO.
pub(super) enum Priority {
    Ready(Attempt),
    Steering {
        request: u64,
        key: SessionKey,
        turn: Option<String>,
        attempt: Attempt,
    },
}

impl Session {
    pub fn can_send_now(&self) -> bool {
        self.can_submit()
            && self.priority.is_none()
            && self.question_wait.is_none()
            && (!self.working() || self.remote_id.is_some() || self.submitting())
    }

    pub fn can_steer(&self) -> bool {
        self.conversation.working()
            && self.remote_id.is_some()
            && !self.stopping()
            && !self.disconnected
            && match self.scope.provider {
                Provider::Codex => self.conversation.active_codex_turn().is_some(),
                Provider::OpenCode => true,
                Provider::Antigravity => false,
            }
    }

    pub(super) fn steering(&self) -> bool {
        matches!(self.priority, Some(Priority::Steering { .. }))
    }

    pub(super) fn priority_attempt(&self) -> Option<&Attempt> {
        match self.priority.as_ref()? {
            Priority::Ready(attempt) | Priority::Steering { attempt, .. } => Some(attempt),
        }
    }

    pub(super) fn cancel_priority(&mut self) {
        if let Some(Priority::Steering { attempt, .. }) = &mut self.priority {
            // As with turn admission, stop only after the provider has replied.
            attempt.intent = Intent::Stop;
            self.pause_queue();
        } else if let Some(Priority::Ready(attempt)) = self.priority.take() {
            self.pause_queue();
            self.recover_prompt(attempt);
        }
    }
}

impl Workspace {
    /// Ordinary messages wait behind active work, history/inbox reads and earlier prompts.
    pub fn will_queue(&self, index: usize) -> bool {
        let session = &self.sessions[index];
        session.working()
            || session.priority.is_some()
            || session.question_wait.is_some()
            || session.loading()
            || !session.queue.is_empty()
            || !session.inbox.items.is_empty()
            || self
                .pending
                .values()
                .any(|p| matches!(p, Pending::Inbox(i, _) if *i == index))
    }

    pub fn resume_queue(&mut self, index: usize) {
        if !self.sessions[index].interactive() {
            return;
        }
        self.sessions[index].queue_state = super::QueueState::Active;
        self.resume_queue_inner(index);
    }

    /// Steer the active turn, or start a turn ahead of ordinary queued work.
    pub fn send_now(&mut self, index: usize, prompt: String) -> bool {
        if !self.sessions.get(index).is_some_and(Session::can_send_now) {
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
        let accepted = self.send_draft_inner(index, prompt, None, prioritize);
        if accepted {
            self.sessions[index].paste = Default::default();
        }
        accepted
    }

    /// Send the captured prompt without touching the independent editor draft.
    pub fn send_queued_now(&mut self, index: usize, position: usize) -> bool {
        let Some(session) = self.sessions.get(index) else {
            return false;
        };
        if !session.can_send_now() || position >= session.queue.len() {
            return false;
        }
        let prompt = self.sessions[index].queue.remove(position);
        if !self.validate_prompt(index, &prompt) {
            self.sessions[index].queue.insert(position, prompt);
            return false;
        }
        self.prioritize(index, prompt, Origin::Queue);
        true
    }

    pub(super) fn submit_now(
        &mut self,
        index: usize,
        prompt: QueuedPrompt,
        origin: Origin,
    ) -> bool {
        if !self.validate_prompt(index, &prompt) {
            return false;
        }
        self.prioritize(index, prompt, origin);
        true
    }

    fn prioritize(&mut self, index: usize, prompt: QueuedPrompt, origin: Origin) {
        let attempt = self.attempt(index, prompt, origin);
        let session = &mut self.sessions[index];
        session.error = None;
        if let Some(id) = &attempt.message_id {
            // OpenCode reports even direct prompts through inbox events.
            // The optimistic transcript entry already represents this ID.
            session.inbox.settle(id);
        }
        session.priority = Some(Priority::Ready(attempt));
        if !session.loaded() || session.disconnected {
            self.refresh(index);
        }
        self.advance_queue(index);
    }

    fn advance_priority(&mut self, index: usize) {
        let session = &mut self.sessions[index];
        if session.stopping() || session.steering() || session.attaching != 0 {
            return;
        }
        // The control lane can overtake an initial OpenCode prompt still being
        // prepared by the send worker. Wait for admission before steering it.
        if session.scope.provider == Provider::OpenCode
            && session.pending_prompt().is_some()
            && session.conversation.awaiting_provider()
        {
            return;
        }
        if !session.loaded() || session.disconnected {
            if !session.loading() {
                session.cancel_priority();
            }
            return;
        }
        let Some(Priority::Ready(attempt)) = session.priority.take() else {
            return;
        };
        if !session.can_send_now() || !self.validate_prompt(index, &attempt.prompt) {
            self.sessions[index].recover_prompt(attempt);
            return;
        }
        let session = &mut self.sessions[index];
        // A refresh of an already loaded session predates this explicit send.
        // Invalidate its owner so a late history reply cannot settle the new work.
        session.cancel_history_read();
        if !session.working() {
            self.start_attempt(index, attempt);
        } else if session.can_steer() && !attempt.prompt.provider_command {
            self.steer(index, attempt);
        } else {
            session.priority = Some(Priority::Ready(attempt));
            self.cancel_keeping_queue(index);
        }
    }

    fn steer(&mut self, index: usize, attempt: Attempt) {
        let session = &mut self.sessions[index];
        let key = session.key().expect("steerable session");
        let turn = session.conversation.active_codex_turn().map(str::to_owned);
        let target = match &attempt.message_id {
            Some(id) => Steering::OpenCode {
                message_id: id.clone(),
                skills: attempt.prompt.skills.clone(),
            },
            None => Steering::Codex {
                expected_turn_id: turn.clone().expect("active Codex turn"),
                skills: attempt.prompt.skills.clone(),
            },
        };
        session.record_activity(crate::application::presentation::now());
        session.revision += 1;
        session
            .conversation
            .optimistic_steer(attempt.entry_id.clone(), attempt.prompt.text.clone());
        let command = Command::Steer(key.clone(), attempt.prompt.text.clone(), target);
        let request = self.request(command, Pending::Steer(index));
        self.sessions[index].priority = Some(Priority::Steering {
            request,
            key,
            turn,
            attempt,
        });
    }

    pub(super) fn complete_steer(&mut self, index: usize, id: u64, result: Result<(), String>) {
        let session = &mut self.sessions[index];
        if !matches!(session.priority, Some(Priority::Steering { request, .. }) if request == id) {
            return;
        }
        let Some(Priority::Steering {
            key, turn, attempt, ..
        }) = session.priority.take()
        else {
            unreachable!();
        };
        let stop = matches!(attempt.intent, Intent::Stop);
        if let Err(error) = result {
            // An echoed user entry wins over a lost RPC acknowledgement.
            if session.conversation.remove_pending_user(&attempt.entry_id) {
                let changed_turn = turn
                    .as_deref()
                    .zip(session.conversation.active_codex_turn())
                    .is_some_and(|(expected, active)| expected != active);
                if stop
                    || changed_turn
                    || session.key().as_ref() != Some(&key)
                    || session.disconnected
                    || !session.can_submit()
                {
                    session.recover_prompt(attempt);
                    session.error = Some(error);
                } else {
                    session.priority = Some(Priority::Ready(attempt));
                    self.cancel_keeping_queue(index);
                    return;
                }
            }
        }
        if stop && session.working() {
            self.cancel(index);
        } else if !session.working() {
            self.refresh(index);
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
        if self.sessions[index].priority.is_some() {
            self.advance_priority(index);
            return;
        }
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
        let queued = self.sessions[index].queue.remove(0);
        self.submit_prompt(index, queued, Origin::Queue);
    }
}

use super::{Pending, Session, Workspace};
use crate::application::{Command, Provider, QueuedPrompt, SessionKey, Summary};
use caelum_protocol::{ApprovalPrompt, QuestionPrompt};

#[derive(Default)]
pub(super) enum Submission {
    #[default]
    Idle,
    CheckingHandoff {
        request: u64,
        attempt: Attempt,
    },
    Creating {
        request: u64,
        attempt: Attempt,
    },
    Admitting {
        request: u64,
        key: SessionKey,
        revision: u64,
        attempt: Attempt,
    },
    Stopping {
        request: u64,
    },
}

pub(super) struct Attempt {
    pub(super) prompt: QueuedPrompt,
    message_id: Option<String>,
    origin: Origin,
    pub(super) intent: Intent,
}

fn opencode_message_id() -> String {
    format!("msg_caelum_{}", uuid::Uuid::new_v4().simple())
}

pub(super) enum Origin {
    Direct,
    Template(String),
    Queue,
}

pub(super) enum Intent {
    Continue,
    Stop,
}

/// Antigravity ends the asking turn and starts a separate turn for the answer.
/// The question broker can report the form opening or closing on either side
/// of those provider events.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum QuestionWait {
    Form,
    AnswerTurn(u64),
}

pub(super) struct NativeCommand {
    request: u64,
    prompt: String,
}

impl Session {
    pub(super) fn owns_question(&self, prompt: &QuestionPrompt) -> bool {
        prompt.project_path == self.scope.project
            && prompt.provider == self.scope.provider.as_str()
            && Some(&prompt.session_id) == self.remote_id.as_ref()
    }

    pub fn submitting(&self) -> bool {
        self.pending_prompt().is_some()
    }

    pub fn stopping(&self) -> bool {
        matches!(
            self.submission,
            Submission::Stopping { .. }
                | Submission::CheckingHandoff {
                    attempt: Attempt {
                        intent: Intent::Stop,
                        ..
                    },
                    ..
                }
                | Submission::Creating {
                    attempt: Attempt {
                        intent: Intent::Stop,
                        ..
                    },
                    ..
                }
                | Submission::Admitting {
                    attempt: Attempt {
                        intent: Intent::Stop,
                        ..
                    },
                    ..
                }
        )
    }

    pub fn commanding(&self) -> bool {
        self.native_command.is_some()
    }

    pub(super) fn pending_prompt(&self) -> Option<&QueuedPrompt> {
        match &self.submission {
            Submission::CheckingHandoff { attempt, .. }
            | Submission::Creating { attempt, .. }
            | Submission::Admitting { attempt, .. } => Some(&attempt.prompt),
            _ => None,
        }
    }

    pub(super) fn restorable_prompt(&self) -> Option<&QueuedPrompt> {
        self.pending_prompt()
    }

    fn recover_prompt(&mut self, attempt: Attempt) {
        match attempt.origin {
            Origin::Direct => self.failed_prompt = Some(attempt.prompt.text),
            Origin::Template(invocation) => {
                let (_, attachments) = crate::application::split_context(&attempt.prompt.text);
                self.failed_prompt = Some(crate::application::composer::with_context(
                    &invocation,
                    &attachments,
                ));
            }
            Origin::Queue => self.queue.insert(0, attempt.prompt),
        }
    }
}

impl Workspace {
    /// Ordinary messages wait behind active work, history/inbox reads and earlier prompts.
    pub fn will_queue(&self, index: usize) -> bool {
        let session = &self.sessions[index];
        session.working()
            || session.question_wait.is_some()
            || session.loading()
            || !session.queue.is_empty()
            || !session.inbox.items.is_empty()
            || self
                .pending
                .values()
                .any(|p| matches!(p, Pending::Inbox(i, _) if *i == index))
    }

    pub fn send(&mut self, index: usize, prompt: String) -> bool {
        let scope = self.sessions[index].scope.clone();
        let skills = match self.resolve_skills(&scope, &prompt) {
            Ok(ids) => ids,
            Err(error) => {
                self.sessions[index].error = Some(error);
                return false;
            }
        };
        let accepted = self.send_draft(index, prompt, skills);
        if accepted {
            self.sessions[index].paste = Default::default();
        }
        accepted
    }

    pub(super) fn send_draft(&mut self, index: usize, prompt: String, skills: Vec<String>) -> bool {
        if let Some(blocker) = self.worktree_prune_blocker(&self.sessions[index].scope.project) {
            self.sessions[index].error = Some(blocker.into());
            return false;
        }
        let target = crate::templates::Target::Checkout(self.sessions[index].scope.project.clone());
        let expanded = match self.templates.expand(&target, &prompt) {
            Ok(value) => value,
            Err(error) => {
                self.sessions[index].error = Some(error);
                return false;
            }
        };
        let (prompt, origin) = match expanded {
            Some(text) => (text, Origin::Template(prompt)),
            None => (prompt, Origin::Direct),
        };
        if prompt.trim().is_empty() && self.sessions[index].attachments.is_empty() {
            return false;
        }
        let queued = self.will_queue(index);
        let session = &mut self.sessions[index];
        if !session.can_submit() {
            return false;
        }
        let native_command = prompt
            .trim()
            .strip_prefix('/')
            .filter(|_| matches!(origin, Origin::Direct) && !prompt.trim().starts_with("//"));
        if let Some(command) = native_command {
            let name = command.split_whitespace().next().unwrap_or_default();
            if !self
                .provider_commands
                .get(&session.scope)
                .is_some_and(|commands| commands.iter().any(|c| c.name == name))
            {
                session.error =
                    Some(
                        if self.pending.values().any(
                            |p| matches!(p, Pending::Commands(scope) if scope == &session.scope),
                        ) {
                            "Commands are loading. Try again when discovery finishes.".into()
                        } else {
                            format!("Unknown command /{name}")
                        },
                    );
                return false;
            }
        }
        let provider_command =
            native_command.is_some() && session.scope.provider == Provider::OpenCode;
        let prompt = crate::application::composer::with_context(&prompt, &session.attachments);
        if let Some(key) = session.key().filter(|_| native_command.is_some()) {
            session.error = None;
            session.attachments.clear();
            session.draft.clear();
            session.options_dirty = false;
            let command = if provider_command {
                Command::RunOpenCodeCommand(key, prompt.clone(), session.options.clone())
            } else {
                Command::Send(key, prompt.clone(), session.options.clone(), skills, None)
            };
            let request = self.request(command, Pending::Control(index));
            self.sessions[index].native_command = Some(NativeCommand { request, prompt });
            return true;
        }
        if session.working()
            && session.scope.provider == Provider::OpenCode
            && !session.options_dirty
            && session.queue.is_empty()
            && !session.queue_paused()
        {
            if let Some(key) = session.key() {
                let id = opencode_message_id();
                session.attachments.clear();
                session.draft.clear();
                let request = self.request(
                    Command::Enqueue(key, id.clone(), prompt.clone(), skills.clone()),
                    Pending::Enqueue(index, id.clone()),
                );
                self.sessions[index]
                    .inbox
                    .enqueue(id, prompt, skills, request);
                return true;
            }
        }
        let prompt = QueuedPrompt {
            skills,
            text: prompt,
            options: session.options.clone(),
            provider_command,
        };
        if queued {
            session.queue.push(prompt);
            session.attachments.clear();
            session.draft.clear();
            return true;
        }
        let accepted = self.submit_prompt(index, prompt, origin);
        if accepted {
            self.sessions[index].attachments.clear();
            self.sessions[index].draft.clear();
        }
        accepted
    }

    pub fn needs_input(&self, session: &Session) -> bool {
        self.has_question(session) || self.pending_approval(session, true).is_some()
    }

    pub fn pending_approval_for(&self, index: usize) -> Option<&ApprovalPrompt> {
        let session = self.sessions.get(index)?;
        let active = session.working() || session.stopping() || !session.shells.is_empty();
        self.pending_approval(session, active)
    }

    pub(in crate::application) fn pending_approval(
        &self,
        session: &Session,
        project_approvals: bool,
    ) -> Option<&ApprovalPrompt> {
        self.approvals.iter().find(|p| {
            p.project_path == session.scope.project
                && p.provider == session.scope.provider.as_str()
                && match &p.session_id {
                    Some(id) => Some(id) == session.remote_id.as_ref(),
                    None => project_approvals,
                }
        })
    }

    pub fn has_question(&self, session: &Session) -> bool {
        self.questions.iter().any(|p| session.owns_question(p))
    }

    pub fn review_blocker(&self, index: usize, project: &str) -> Option<&'static str> {
        let session = self.sessions.get(index)?;
        if session.scope.project != project {
            return Some("Choose a session in this checkout");
        }
        if session.working() {
            return Some("Wait for the current turn to finish");
        }
        if self.needs_input(session) {
            return Some("Answer the session’s pending request first");
        }
        if !session.can_send() || session.remote_id.is_none() {
            return Some("Connect an active session to address feedback");
        }
        if !session.queue.is_empty() || !session.inbox.items.is_empty() {
            return Some("Finish queued messages first");
        }
        None
    }

    /// Send review feedback to its captured destination, retaining the independent composer draft.
    pub fn address_review(&mut self, index: usize, project: &str, url: &str) -> bool {
        if index >= self.sessions.len() || self.review_blocker(index, project).is_some() {
            return false;
        }
        let Some(prompt) = self
            .services
            .reviews
            .get(&(project.into(), url.into()))
            .and_then(|r| r.address_prompt())
        else {
            return false;
        };
        self.send_raw(index, prompt)
    }

    /// Submit literal text without borrowing the user's editor, attachments or
    /// selection. Failed deliveries remain in the queue, never in the draft.
    pub fn send_background(&mut self, index: usize, text: String) -> Result<(), String> {
        let session = self.sessions.get(index).ok_or("Unknown session")?;
        if text.trim().is_empty() {
            return Err("Empty prompt".into());
        }
        if !session.can_submit() || session.queue_paused() || session.error.is_some() {
            return Err("Session is not accepting prompts".into());
        }
        if let Some(reason) = self.worktree_prune_blocker(&session.scope.project) {
            return Err(reason.into());
        }
        let refresh = (!session.loaded() || session.disconnected) && !session.loading();
        let prompt = QueuedPrompt {
            skills: Vec::new(),
            provider_command: false,
            text,
            options: session.options.clone(),
        };
        self.sessions[index].queue.push(prompt);
        if refresh {
            self.refresh(index);
        }
        self.advance_queue(index);
        Ok(())
    }

    pub(super) fn send_raw(&mut self, index: usize, text: String) -> bool {
        let prompt = QueuedPrompt {
            skills: Vec::new(),
            provider_command: false,
            text,
            options: self.sessions[index].options.clone(),
        };
        self.submit_prompt(index, prompt, Origin::Direct)
    }

    pub(super) fn submit_prompt(
        &mut self,
        index: usize,
        prompt: QueuedPrompt,
        origin: Origin,
    ) -> bool {
        let blocked = self.worktree_prune_blocker(&self.sessions[index].scope.project);
        let session = &mut self.sessions[index];
        if prompt.text.trim().is_empty() || !session.can_send() || blocked.is_some() {
            if let Some(reason) = blocked {
                session.error = Some(reason.into());
            }
            return false;
        }
        let now = crate::application::presentation::now();
        if session.remote_id.is_some() {
            session
                .title_state
                .prompt_started(session.last_activity, now);
        }
        session.record_activity(now);
        // Preserve the last outcome until the provider accepts the new turn.
        session.focus.cancel_live();
        session.error = None;
        session.options_dirty = false;
        session.revision += 1;
        session
            .conversation
            .begin_turn(prompt.options.agent.clone(), now);
        // OpenCode echoes this ID in both inbox delivery and history, even
        // when it resizes or re-encodes an attached image.
        let message_id = (session.scope.provider == Provider::OpenCode && !prompt.provider_command)
            .then(opencode_message_id);
        let entry_id = match &message_id {
            Some(id) => format!("opencode-{id}"),
            None => format!("local-{}", self.next_request + 1),
        };
        session
            .conversation
            .optimistic(entry_id, prompt.text.clone());
        let attempt = Attempt {
            prompt,
            message_id,
            origin,
            intent: Intent::Continue,
        };
        if let Some(key) = session.key() {
            self.admit_prompt(index, key, attempt);
        } else {
            let text = &attempt.prompt.text;
            if session.provider_switch.threads.is_empty() && !session.title_state.manual() {
                session.title = text
                    .lines()
                    .next()
                    .unwrap_or(text)
                    .chars()
                    .take(60)
                    .collect();
            }
            if session.native_handoff.is_some() {
                self.check_native_start(index, attempt);
            } else {
                let command = Command::Start(session.scope.clone(), attempt.prompt.options.clone());
                let request = self.request(command, Pending::Start(index));
                self.sessions[index].submission = Submission::Creating { request, attempt };
            }
        }
        true
    }

    fn admit_prompt(&mut self, index: usize, key: SessionKey, attempt: Attempt) {
        let s = &self.sessions[index];
        let text = if let Some(thread) = s
            .provider_switch
            .threads
            .last()
            .filter(|_| s.provider_switch.needs_context)
        {
            thread.context.prompt(&attempt.prompt.text)
        } else {
            attempt.prompt.text.clone()
        };
        self.admit_prompt_text(index, key, text, attempt);
    }

    fn admit_first_prompt(&mut self, index: usize, key: SessionKey, attempt: Attempt) {
        if let Some(handoff) = &self.sessions[index].native_handoff {
            let text = handoff.chat.prompt(&attempt.prompt.text);
            self.admit_prompt_text(index, key, text, attempt);
        } else {
            self.admit_prompt(index, key, attempt);
        }
    }

    fn admit_prompt_text(&mut self, index: usize, key: SessionKey, text: String, attempt: Attempt) {
        let revision = self.sessions[index].revision;
        let command = if attempt.prompt.provider_command
            && key.scope.provider == Provider::OpenCode
            && text == attempt.prompt.text
        {
            Command::RunOpenCodeCommand(key.clone(), text, attempt.prompt.options.clone())
        } else {
            Command::Send(
                key.clone(),
                text,
                attempt.prompt.options.clone(),
                attempt.prompt.skills.clone(),
                attempt.message_id.clone(),
            )
        };
        let request = self.request(command, Pending::Send(index));
        self.sessions[index].submission = Submission::Admitting {
            request,
            key,
            revision,
            attempt,
        };
    }

    pub(super) fn fail_submission(&mut self, index: usize, attempt: Attempt, error: String) {
        let session = &mut self.sessions[index];
        session.pause_queue();
        session.conversation.settle();
        session.conversation.remove_optimistic();
        session.recover_prompt(attempt);
        session.error = Some(error);
    }

    pub fn cancel(&mut self, index: usize) {
        let session = &mut self.sessions[index];
        if !session.working() || session.stopping() {
            if matches!(
                session.queue_state,
                super::QueueState::Waiting(_) | super::QueueState::Retrying { .. }
            ) {
                session.queue_state = super::QueueState::Paused;
            }
            return;
        }
        session.pause_queue();
        let previous_revision = session.revision;
        session.revision += 1;
        match &mut session.submission {
            Submission::CheckingHandoff { attempt, .. } | Submission::Creating { attempt, .. } => {
                attempt.intent = Intent::Stop;
            }
            Submission::Admitting {
                attempt, revision, ..
            } => {
                attempt.intent = Intent::Stop;
                if *revision == previous_revision {
                    *revision = session.revision;
                }
            }
            Submission::Idle => {
                if let Some(key) = session.key() {
                    self.stop_provider(index, key);
                }
            }
            Submission::Stopping { .. } => {}
        }
    }

    pub(super) fn stop_provider(&mut self, index: usize, key: SessionKey) {
        let request = self.request(Command::Cancel(key), Pending::Cancel(index));
        self.sessions[index].submission = Submission::Stopping { request };
    }

    pub(super) fn complete_creation(
        &mut self,
        index: usize,
        id: u64,
        result: Result<Summary, String>,
    ) {
        let session = &mut self.sessions[index];
        if !matches!(session.submission, Submission::Creating { request, .. } if request == id) {
            return;
        }
        let Submission::Creating { attempt, .. } = std::mem::take(&mut session.submission) else {
            unreachable!();
        };
        let result = result.and_then(|summary| {
            (session.scope == summary.key.scope)
                .then_some(summary.key)
                .ok_or_else(|| "Provider created a session in a different project".to_string())
        });
        match result {
            Ok(key) => {
                session.remote_id = Some(key.id.clone());
                match attempt.intent {
                    Intent::Continue => self.admit_first_prompt(index, key, attempt),
                    Intent::Stop => {
                        session.conversation.settle();
                        session.conversation.remove_optimistic();
                        session.recover_prompt(attempt);
                    }
                }
            }
            Err(error) => {
                session.conversation.settle();
                session.conversation.remove_optimistic();
                let now = crate::application::presentation::now();
                if matches!(attempt.intent, Intent::Continue)
                    && super::auto_resume::classify_retryable_error(&error, now).is_some()
                {
                    session.queue.insert(0, attempt.prompt);
                    self.schedule_auto_resume(index, &error, now);
                } else {
                    session.pause_queue();
                    session.recover_prompt(attempt);
                    session.error = Some(error);
                }
            }
        }
    }

    pub(super) fn complete_admission(&mut self, index: usize, id: u64, result: Result<(), String>) {
        let session = &mut self.sessions[index];
        if !matches!(session.submission, Submission::Admitting { request, .. } if request == id) {
            return;
        }
        let Submission::Admitting {
            key,
            revision,
            attempt,
            ..
        } = std::mem::take(&mut session.submission)
        else {
            unreachable!();
        };
        if result.is_ok() {
            session.provider_switch.needs_context = false;
            if matches!(
                session.queue_state,
                super::QueueState::Waiting(_) | super::QueueState::Retrying { .. }
            ) {
                session.queue_state = super::QueueState::Active;
            }
        }
        match result {
            Ok(()) if matches!(attempt.intent, Intent::Stop) => self.stop_provider(index, key),
            Ok(()) => {
                if !session.working() {
                    self.refresh(index);
                }
            }
            Err(error) => {
                if session.revision == revision {
                    session.conversation.set_working(false);
                }
                let had_optimistic = session
                    .conversation
                    .entries
                    .iter()
                    .any(|entry| entry.optimistic());
                let now = crate::application::presentation::now();
                if had_optimistic
                    && matches!(attempt.intent, Intent::Continue)
                    && super::auto_resume::classify_retryable_error(&error, now).is_some()
                {
                    session.conversation.remove_optimistic();
                    session.queue.insert(0, attempt.prompt);
                    self.schedule_auto_resume(index, &error, now);
                } else {
                    if had_optimistic {
                        session.conversation.remove_optimistic();
                        session.recover_prompt(attempt);
                    }
                    session.pause_queue();
                    session.error = Some(error);
                }
            }
        }
    }

    pub(super) fn complete_stop(&mut self, index: usize, id: u64, result: Result<(), String>) {
        let session = &mut self.sessions[index];
        if !matches!(session.submission, Submission::Stopping { request } if request == id) {
            return;
        }
        session.submission = Submission::Idle;
        match result {
            Ok(()) => {
                session.revision += 1;
                session.conversation.settle();
                self.refresh(index);
            }
            Err(error) => session.error = Some(error),
        }
    }

    pub(super) fn complete_native_command(
        &mut self,
        index: usize,
        id: u64,
        result: Result<(), String>,
    ) {
        let session = &mut self.sessions[index];
        if session
            .native_command
            .as_ref()
            .is_none_or(|command| command.request != id)
        {
            return;
        }
        let command = session.native_command.take().unwrap();
        if let Err(error) = result {
            session.error = Some(error);
            session.failed_prompt = Some(command.prompt);
        }
    }

    pub fn answer(
        &mut self,
        prompt: QuestionPrompt,
        answer: Option<crate::questions::Answer>,
    ) -> Option<u64> {
        if self.block_pruned_turn(&prompt.project_path) {
            return None;
        }
        if let Some(answer) = &answer {
            let checked = crate::application::forms::validate(&prompt, answer);
            if !checked.errors.is_empty() {
                return None;
            }
        }
        let continuation = if answer.is_some()
            && prompt.provider == Provider::Antigravity.as_str()
            && self.questions.contains(&prompt)
        {
            self.sessions.iter().position(|s| s.owns_question(&prompt))
        } else {
            None
        };
        let owner = Pending::Request {
            approval_attempt: None,
            provider: prompt.provider.clone(),
            project: prompt.project_path.clone(),
            session: Some(prompt.session_id.clone()),
        };
        let request = self.request(Command::Answer(prompt, answer), owner);
        if let Some(index) = continuation {
            self.sessions[index].question_wait = Some(QuestionWait::AnswerTurn(request));
        }
        Some(request)
    }
}

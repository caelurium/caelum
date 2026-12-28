use super::{controls::NativeCommand, Pending, Session, Workspace};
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
    AwaitingAcpStop,
}

pub(super) struct Attempt {
    pub(super) prompt: QueuedPrompt,
    pub(super) entry_id: String,
    pub(super) message_id: Option<String>,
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

impl Session {
    pub(super) fn owns_question(&self, prompt: &QuestionPrompt) -> bool {
        prompt.project_path == self.scope.project
            && prompt.provider == self.scope.provider.as_str()
            && Some(&prompt.session_id) == self.remote_id.as_ref()
    }

    pub fn submitting(&self) -> bool {
        self.pending_prompt().is_some() || self.steering()
    }

    pub fn stopping(&self) -> bool {
        matches!(
            self.submission,
            Submission::Stopping { .. } | Submission::AwaitingAcpStop
        ) || self
            .active_attempt()
            .is_some_and(|a| matches!(a.intent, Intent::Stop))
            || self
                .priority_attempt()
                .is_some_and(|a| matches!(a.intent, Intent::Stop))
    }

    pub fn commanding(&self) -> bool {
        self.native_command.is_some()
    }

    fn active_attempt(&self) -> Option<&Attempt> {
        match &self.submission {
            Submission::CheckingHandoff { attempt, .. }
            | Submission::Creating { attempt, .. }
            | Submission::Admitting { attempt, .. } => Some(attempt),
            _ => None,
        }
    }

    pub(super) fn pending_prompt(&self) -> Option<&QueuedPrompt> {
        self.active_attempt().map(|attempt| &attempt.prompt)
    }

    pub(super) fn restorable_prompt(&self) -> Option<&QueuedPrompt> {
        self.pending_prompt()
            .or_else(|| self.priority_attempt().map(|a| &a.prompt))
    }

    pub(super) fn recover_prompt(&mut self, attempt: Attempt) {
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
    pub fn send(&mut self, index: usize, prompt: String) -> bool {
        self.send_with_priority(index, prompt, false)
    }

    pub(super) fn send_draft(&mut self, index: usize, prompt: String, skills: Vec<String>) -> bool {
        self.send_draft_inner(index, prompt, Some(skills), false)
    }

    pub(super) fn send_draft_inner(
        &mut self,
        index: usize,
        prompt: String,
        skills: Option<Vec<String>>,
        prioritize: bool,
    ) -> bool {
        if let Some(blocker) = self.worktree_prune_blocker(&self.sessions[index].scope.project) {
            self.sessions[index].error = Some(blocker.into());
            return false;
        }
        let scope = self.sessions[index].scope.clone();
        let target = crate::templates::Target::Checkout(scope.project.clone());
        let (prompt, origin) = match self.templates.expand(&target, &prompt) {
            Ok(Some(text)) => (text, Origin::Template(prompt)),
            Ok(None) => (prompt, Origin::Direct),
            Err(error) => {
                self.sessions[index].error = Some(error);
                return false;
            }
        };
        // Resolve mentions in the rendered prompt, before adding attachment contents.
        // Home may already have resolved them against its original checkout.
        let skills = match skills {
            Some(ids) if matches!(origin, Origin::Direct) => ids,
            _ => match self.resolve_skills(&scope, &prompt) {
                Ok(ids) => ids,
                Err(error) => {
                    self.sessions[index].error = Some(error);
                    return false;
                }
            },
        };
        if prompt.trim().is_empty() && self.sessions[index].attachments.is_empty() {
            return false;
        }
        let queued = self.will_queue(index);
        if !self.sessions[index].can_submit() {
            return false;
        }
        let native_command = prompt
            .trim()
            .strip_prefix('/')
            .filter(|_| matches!(origin, Origin::Direct) && !prompt.trim().starts_with("//"));
        if let Some(command) = native_command {
            if scope.provider == Provider::Codex {
                return match crate::application::commands::CodexCommand::parse(command) {
                    Ok(command) => self.run_codex_command(index, command, Some(prompt)),
                    Err(error) => {
                        self.sessions[index].error = Some(error);
                        false
                    }
                };
            }
            let name = command.split_whitespace().next().unwrap_or_default();
            if let Err(error) = self.require_command(index, name) {
                self.sessions[index].error = Some(error);
                return false;
            }
        }
        let provider_command = native_command.is_some() && scope.provider == Provider::OpenCode;
        let prompt = if native_command.is_some() && scope.provider == Provider::Antigravity {
            prompt.trim().to_owned()
        } else if scope.provider == Provider::Antigravity {
            super::skills::acp_prompt(prompt, &skills)
        } else {
            prompt
        };
        let session = &mut self.sessions[index];
        let prompt = crate::application::composer::with_context(&prompt, &session.attachments);
        // ACP slash commands are ordinary session/prompt turns, including their
        // admission, checkpoints, queuing and completion (Reply::Sent).
        if let Some(key) = session.key().filter(|_| provider_command) {
            session.error = None;
            session.attachments.clear();
            session.draft.clear();
            session.options_dirty = false;
            let command = Command::RunOpenCodeCommand(
                key,
                prompt.clone(),
                session.options.clone(),
                session.projects.clone(),
            );
            let request = self.request(command, Pending::Control(index));
            self.sessions[index].native_command = Some(NativeCommand {
                request,
                prompt: Some(prompt),
            });
            return true;
        }
        if !prioritize
            && session.working()
            && session.scope.provider == Provider::OpenCode
            && session.projects.is_none()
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
        let accepted = if prioritize {
            self.submit_now(index, prompt, origin)
        } else if queued {
            session.queue.push(prompt);
            true
        } else {
            self.submit_prompt(index, prompt, origin)
        };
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
            session.interactive()
                && p.project_path == session.scope.project
                && p.provider == session.scope.provider.as_str()
                && match &p.session_id {
                    Some(id) => Some(id) == session.remote_id.as_ref(),
                    None => project_approvals,
                }
        })
    }

    pub fn has_question(&self, session: &Session) -> bool {
        session.interactive() && self.questions.iter().any(|p| session.owns_question(p))
    }

    pub fn review_blocker(&self, index: usize, project: &str) -> Option<&'static str> {
        let session = self.sessions.get(index)?;
        if session.scope.project != project
            && !session
                .projects
                .iter()
                .flatten()
                .any(|b| b.worktree == project && b.access == crate::application::Access::Write)
        {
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
        let prompt = if self.sessions[index].scope.project != project {
            format!(
                "Address this review in checkout {}:\n{prompt}",
                self.checkout_directory(project)
            )
        } else {
            prompt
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
        if let Some(projects) = &session.projects {
            self.validate_projects(&session.scope, projects)?;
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
        if !self.sessions[index].can_send() || !self.validate_prompt(index, &prompt) {
            return false;
        }
        let attempt = self.attempt(index, prompt, origin);
        self.start_attempt(index, attempt);
        true
    }

    pub(super) fn validate_prompt(&mut self, index: usize, prompt: &QueuedPrompt) -> bool {
        if let Some(projects) = &self.sessions[index].projects {
            if let Err(reason) = self.validate_projects(&self.sessions[index].scope, projects) {
                self.sessions[index].error = Some(reason);
                return false;
            }
        }
        if let Some(reason) = self.worktree_prune_blocker(&self.sessions[index].scope.project) {
            self.sessions[index].error = Some(reason.into());
            return false;
        }
        !prompt.text.trim().is_empty()
    }

    pub(super) fn attempt(&self, index: usize, prompt: QueuedPrompt, origin: Origin) -> Attempt {
        // OpenCode echoes this ID in both inbox delivery and history, even
        // when it resizes or re-encodes an attached image.
        let message_id = (self.sessions[index].scope.provider == Provider::OpenCode
            && !prompt.provider_command)
            .then(opencode_message_id);
        let entry_id = match &message_id {
            Some(id) => format!("opencode-{id}"),
            None => format!("local-{}", self.next_request + 1),
        };
        Attempt {
            prompt,
            entry_id,
            message_id,
            origin,
            intent: Intent::Continue,
        }
    }

    pub(super) fn start_attempt(&mut self, index: usize, attempt: Attempt) {
        let session = &mut self.sessions[index];
        let now = crate::application::presentation::now();
        if session.remote_id.is_some() {
            session
                .title_state
                .prompt_started(session.last_activity, now);
        }
        session.draft_only = false;
        session.record_activity(now);
        // Preserve the last outcome until the provider accepts the new turn.
        session.focus.cancel_live();
        session.error = None;
        session.options_dirty = session.options != attempt.prompt.options
            || (matches!(attempt.origin, Origin::Queue) && session.options_dirty);
        session.revision += 1;
        session
            .conversation
            .begin_turn(attempt.prompt.options.agent.clone(), now);
        session
            .conversation
            .optimistic(attempt.entry_id.clone(), attempt.prompt.text.clone());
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
            Command::RunOpenCodeCommand(
                key.clone(),
                text,
                attempt.prompt.options.clone(),
                self.sessions[index].projects.clone(),
            )
        } else {
            Command::Send(
                key.clone(),
                text,
                attempt.prompt.options.clone(),
                attempt.prompt.skills.clone(),
                attempt.message_id.clone(),
                self.sessions[index].projects.clone(),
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
        session.conversation.remove_pending_user(&attempt.entry_id);
        session.recover_prompt(attempt);
        session.error = Some(error);
    }

    pub fn cancel(&mut self, index: usize) {
        self.sessions[index].cancel_priority();
        self.cancel_inner(index, true);
    }

    pub(super) fn cancel_keeping_queue(&mut self, index: usize) {
        self.cancel_inner(index, false);
    }

    fn cancel_inner(&mut self, index: usize, pause: bool) {
        let session = &mut self.sessions[index];
        if !session.interactive() {
            return;
        }
        if !session.working() || session.stopping() {
            if pause
                && matches!(
                    session.queue_state,
                    super::QueueState::Waiting(_) | super::QueueState::Retrying { .. }
                )
            {
                session.queue_state = super::QueueState::Paused;
            }
            return;
        }
        if pause {
            session.pause_queue();
        }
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
            Submission::Stopping { .. } | Submission::AwaitingAcpStop => {}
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
        let Submission::Creating { mut attempt, .. } = std::mem::take(&mut session.submission)
        else {
            unreachable!();
        };
        let result = result.and_then(|summary| {
            (session.scope == summary.key.scope)
                .then_some(summary)
                .ok_or_else(|| "Provider created a session in a different project".to_string())
        });
        match result {
            Ok(summary) => {
                let key = summary.key;
                if session.scope.provider == Provider::Antigravity {
                    crate::antigravity::protocol::merge_options(
                        &mut attempt.prompt.options,
                        summary.options,
                    );
                    if !session.options_dirty {
                        session.options.clone_from(&attempt.prompt.options);
                    }
                } else if let Some(tier) = summary.options.service_tier {
                    if !session.options_dirty {
                        session.options.service_tier = Some(tier.clone());
                    }
                    attempt.prompt.options.service_tier = Some(tier);
                }
                session.remote_id = Some(key.id.clone());
                match attempt.intent {
                    Intent::Continue => self.admit_first_prompt(index, key, attempt),
                    Intent::Stop => {
                        session.conversation.settle();
                        session.conversation.remove_pending_user(&attempt.entry_id);
                        session.recover_prompt(attempt);
                        self.advance_queue(index);
                    }
                }
            }
            Err(error) => {
                session.conversation.settle();
                session.conversation.remove_pending_user(&attempt.entry_id);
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
                let had_optimistic = session.conversation.remove_pending_user(&attempt.entry_id);
                let now = crate::application::presentation::now();
                if had_optimistic
                    && matches!(attempt.intent, Intent::Continue)
                    && super::auto_resume::classify_retryable_error(&error, now).is_some()
                {
                    session.queue.insert(0, attempt.prompt);
                    self.schedule_auto_resume(index, &error, now);
                } else {
                    if had_optimistic {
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
            // session/cancel is a notification. Its write can finish before
            // session/prompt replies; don't load or replace the worker yet.
            Ok(()) if session.scope.provider == Provider::Antigravity && session.working() => {
                session.submission = Submission::AwaitingAcpStop;
            }
            Ok(()) => {
                session.revision += 1;
                session.conversation.settle();
                if session.priority.is_none() {
                    self.refresh(index);
                }
            }
            // A terminal event can beat an "already stopped" error. In that
            // case the replacement is free to start just as on a successful stop.
            Err(_) if session.priority.is_some() && !session.working() && !session.disconnected => {
            }
            Err(error) => {
                session.cancel_priority();
                session.error = Some(error);
            }
        }
    }

    pub fn answer(
        &mut self,
        prompt: QuestionPrompt,
        answer: Option<crate::questions::Answer>,
    ) -> Option<u64> {
        if self.sessions.iter().any(|s| {
            s.external.is_some()
                && s.owns_question(&prompt)
                && (!s.can_answer_request() || !self.questions.contains(&prompt))
        }) {
            return None;
        }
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

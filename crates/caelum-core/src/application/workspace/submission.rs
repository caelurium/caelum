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
    origin: Origin,
    pub(super) intent: Intent,
}

pub(super) enum Origin {
    Direct,
    Swarm(
        crate::application::swarm::Role,
        u32,
        crate::application::swarm::AssignmentContents,
    ),
    Template(String),
    Queue,
}

pub(super) enum Intent {
    Continue,
    Stop,
}

pub(super) struct NativeCommand {
    request: u64,
    prompt: String,
}

impl Session {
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
        match &self.submission {
            // The run reconciles this message by its stable OpenCode ID before offering a retry.
            Submission::Admitting { attempt, .. }
                if matches!(attempt.origin, Origin::Swarm(..)) =>
            {
                None
            }
            _ => self.pending_prompt(),
        }
    }

    pub(super) fn discard_swarm_assignment(&mut self, id: u64) {
        if matches!(&self.submission, Submission::Admitting { request, attempt, .. }
            if *request == id && matches!(attempt.origin, Origin::Swarm(..)))
        {
            self.submission = Submission::Idle;
            self.queue_paused = true;
            self.conversation.settle();
            self.conversation.remove_optimistic();
        }
    }

    fn recover_prompt(&mut self, attempt: Attempt) {
        match attempt.origin {
            Origin::Swarm(..) => {}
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
            || session.loading()
            || !session.queue.is_empty()
            || !session.inbox.items.is_empty()
            || self
                .pending
                .values()
                .any(|p| matches!(p, Pending::Inbox(i, _) if *i == index))
    }

    pub fn send(&mut self, index: usize, prompt: String) -> bool {
        let accepted = self.send_draft(index, prompt);
        if accepted {
            self.sessions[index].paste = Default::default();
        }
        accepted
    }

    fn send_draft(&mut self, index: usize, prompt: String) -> bool {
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
                Command::Send(key, prompt.clone(), session.options.clone())
            };
            let request = self.request(command, Pending::Control(index));
            self.sessions[index].native_command = Some(NativeCommand { request, prompt });
            return true;
        }
        if session.working()
            && session.scope.provider == Provider::OpenCode
            && !session.options_dirty
            && session.queue.is_empty()
            && !session.queue_paused
        {
            if let Some(key) = session.key() {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let id = format!("msg_caelum_{stamp}_{}", self.next_request);
                session.attachments.clear();
                session.draft.clear();
                let request = self.request(
                    Command::Enqueue(key, id.clone(), prompt.clone()),
                    Pending::Enqueue(index, id.clone()),
                );
                self.sessions[index].inbox.enqueue(id, prompt, request);
                return true;
            }
        }
        if queued {
            session.queue.push(QueuedPrompt {
                provider_command,
                text: prompt,
                options: session.options.clone(),
            });
            session.attachments.clear();
            session.draft.clear();
            return true;
        }
        let prompt = QueuedPrompt {
            text: prompt,
            options: session.options.clone(),
            provider_command,
        };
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
        self.questions.iter().any(|p| {
            p.project_path == session.scope.project
                && p.provider == session.scope.provider.as_str()
                && Some(&p.session_id) == session.remote_id.as_ref()
        })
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

    pub(super) fn send_raw(&mut self, index: usize, text: String) -> bool {
        let prompt = QueuedPrompt {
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
        let session = &mut self.sessions[index];
        if prompt.text.trim().is_empty() || !session.can_send() {
            return false;
        }
        session.record_activity(crate::application::presentation::now());
        session.error = None;
        session.options_dirty = false;
        session.revision += 1;
        session.conversation.begin_turn(
            prompt.options.agent.clone(),
            crate::application::presentation::now(),
        );
        session.conversation.optimistic(
            format!("local-{}", self.next_request + 1),
            prompt.text.clone(),
        );
        let attempt = Attempt {
            prompt,
            origin,
            intent: Intent::Continue,
        };
        if let Some(key) = session.key() {
            self.admit_prompt(index, key, attempt);
        } else {
            let text = &attempt.prompt.text;
            if session.provider_switch.threads.is_empty() {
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
        let command = if let Origin::Swarm(role, version, _) = attempt.origin {
            let Some(parent) = self.swarm_lead(index).and_then(|(lead, slot)| {
                let s = &self.sessions[lead];
                Some(s.swarm.run.as_ref()?.owner(slot, &s.key()?)?.id)
            }) else {
                self.fail_submission(
                    index,
                    attempt,
                    "The swarm lead no longer owns this assignment.".into(),
                );
                return;
            };
            Command::SwarmAssignment(key.clone(), text, role, parent, version)
        } else if attempt.prompt.provider_command
            && key.scope.provider == Provider::OpenCode
            && text == attempt.prompt.text
        {
            Command::RunOpenCodeCommand(key.clone(), text, attempt.prompt.options.clone())
        } else {
            let text = if let Some(run) = self.sessions[index].swarm.run.as_ref() {
                format!(
                    "{text}\n\n<caelum-swarm-context>\n{}\n</caelum-swarm-context>",
                    run.orchestrator_context()
                )
            } else {
                text
            };
            Command::Send(key.clone(), text, attempt.prompt.options.clone())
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
        session.queue_paused = true;
        session.conversation.settle();
        session.conversation.remove_optimistic();
        session.recover_prompt(attempt);
        session.error = Some(error);
    }

    pub fn cancel(&mut self, index: usize) {
        let session = &mut self.sessions[index];
        session.auto_resume = super::AutoResume::Idle;
        session.pending_auto_retry = 0;
        if !session.working() || session.stopping() {
            return;
        }
        session.queue_paused = true;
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
                session.queue_paused = true;
                session.conversation.settle();
                session.conversation.remove_optimistic();
                let now = crate::application::presentation::now();
                if matches!(attempt.intent, Intent::Continue)
                    && super::auto_resume::classify_retryable_error(&error, now).is_some()
                {
                    session.queue.insert(0, attempt.prompt);
                    self.schedule_auto_resume(index, &error, now);
                } else {
                    session.pending_auto_retry = 0;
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
            session.pending_auto_retry = 0;
            session.auto_resume = super::AutoResume::Idle;
        }
        let swarm_error = result
            .as_ref()
            .err()
            .filter(|_| session.swarm_worker())
            .cloned();
        match result {
            Ok(()) => {
                let refresh = !session.working();
                if let Origin::Swarm(_, version, contents) = attempt.origin {
                    self.swarm_assignment_accepted(index, version, contents);
                }
                if matches!(attempt.intent, Intent::Stop) {
                    self.stop_provider(index, key);
                } else if refresh {
                    self.refresh(index);
                }
            }
            Err(error) => {
                session.queue_paused = true;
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
                    && !matches!(attempt.origin, Origin::Swarm(..))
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
                    session.pending_auto_retry = 0;
                    session.error = Some(error);
                }
            }
        }
        if let Some(e) = swarm_error {
            self.swarm_admission_error(index, e);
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
                if session.swarm_worker() {
                    self.swarm_turn(index, crate::application::swarm::Turn::Interrupted);
                }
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
        if let Some(answer) = &answer {
            let checked = crate::application::forms::validate(&prompt, answer);
            if !checked.errors.is_empty() {
                return None;
            }
        }
        let owner = Pending::Request {
            provider: prompt.provider.clone(),
            project: prompt.project_path.clone(),
            session: Some(prompt.session_id.clone()),
        };
        Some(self.request(Command::Answer(prompt, answer), owner))
    }
}

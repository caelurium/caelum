use super::{subagents::End, update_summary, Pending, Session, Workspace};
use crate::application::{Command, Entry, Provider, Summary};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use caelum_protocol::SessionHistoryPage;

pub(super) enum State {
    Idle(Availability),
    Resuming(Availability, Read),
    Fetching(Availability, Read),
    Paging(String, Read),
}

pub(super) enum Availability {
    Unloaded,
    Loaded(Option<String>),
}

pub(super) struct Read {
    request: u64,
    revision: u64,
    task_revision: u64,
}

impl Default for State {
    fn default() -> Self {
        Self::Idle(Availability::Loaded(None))
    }
}

impl State {
    fn cancel(&mut self) {
        let available = match std::mem::take(self) {
            Self::Idle(available) | Self::Resuming(available, _) | Self::Fetching(available, _) => {
                available
            }
            Self::Paging(cursor, _) => Availability::Loaded(Some(cursor)),
        };
        *self = Self::Idle(available);
    }

    pub(super) fn request(&self) -> Option<u64> {
        match self {
            Self::Idle(_) => None,
            Self::Resuming(_, read) | Self::Fetching(_, read) | Self::Paging(_, read) => {
                Some(read.request)
            }
        }
    }
}

impl Session {
    pub fn loading(&self) -> bool {
        self.history.request().is_some()
    }

    pub fn loaded(&self) -> bool {
        !matches!(
            self.history,
            State::Idle(Availability::Unloaded)
                | State::Resuming(Availability::Unloaded, _)
                | State::Fetching(Availability::Unloaded, _)
        )
    }

    pub fn next_cursor(&self) -> Option<&str> {
        self.active_cursor().or_else(|| self.previous_cursor())
    }

    pub(super) fn active_cursor(&self) -> Option<&str> {
        match &self.history {
            State::Idle(Availability::Loaded(cursor))
            | State::Resuming(Availability::Loaded(cursor), _)
            | State::Fetching(Availability::Loaded(cursor), _) => cursor.as_deref(),
            State::Paging(cursor, _) => Some(cursor),
            _ => None,
        }
    }

    pub fn invalidate_history(&mut self) {
        self.history = State::Idle(Availability::Unloaded);
        self.history_epoch = uuid::Uuid::new_v4();
    }

    /// A session-local boundary that survives live updates and older page loads.
    /// The epoch changes when history is reset, even if the provider reuses IDs.
    pub fn transcript_cursor(&self, entry: &Entry) -> String {
        let mut bytes = self.history_epoch.as_bytes().to_vec();
        bytes.extend_from_slice(entry.id.as_bytes());
        URL_SAFE_NO_PAD.encode(bytes)
    }

    /// Resolve against the current contiguous tail, excluding the boundary itself.
    pub fn history_before(&self, cursor: &str) -> Option<&[Entry]> {
        let bytes = URL_SAFE_NO_PAD.decode(cursor).ok()?;
        let id = bytes.strip_prefix(self.history_epoch.as_bytes())?;
        let entries = self.contiguous_history();
        let end = entries.iter().rposition(|e| e.id.as_bytes() == id)?;
        Some(&entries[..end])
    }

    pub(super) fn cancel_history_read(&mut self) {
        self.history.cancel();
    }

    pub(super) fn finish_resume(&mut self, request: u64) -> bool {
        if matches!(&self.history, State::Resuming(_, read) if read.request == request) {
            self.cancel_history_read();
            true
        } else {
            false
        }
    }
}

impl Workspace {
    pub fn refresh(&mut self, index: usize) {
        // agy session/load replaces the live prompt and dismisses its questions.
        let session = &self.sessions[index];
        if session.scope.provider == Provider::Antigravity
            && (self.has_question(session)
                || (session.working() && session.loaded() && !session.disconnected))
        {
            return;
        }
        let session = &mut self.sessions[index];
        if !session.scope.provider_available()
            || session.detached()
            || session.question_wait.is_some()
            || session.loading()
            || session.submitting()
            || session.relocation.pending()
            || session.rewinding()
            || session.forgotten()
        {
            return;
        }
        let Some(key) = session.key() else {
            return;
        };
        session.error = None;
        let revision = session.revision;
        let task_revision = session.conversation.task_revision;
        let command = if session.external.is_some() {
            if session.disconnected {
                session.external = Some(super::ExternalSession::Connecting);
            }
            Command::Attach(key)
        } else {
            Command::Resume(key)
        };
        let request = self.request(command, Pending::Resume(index));
        let State::Idle(available) = std::mem::take(&mut self.sessions[index].history) else {
            unreachable!();
        };
        self.sessions[index].history = State::Resuming(
            available,
            Read {
                request,
                revision,
                task_revision,
            },
        );
    }

    pub fn older(&mut self, index: usize) {
        let session = &self.sessions[index];
        if !session.scope.provider_available()
            || session.detached()
            || session.rewinding()
            || session.relocation.pending()
            || session.forgotten()
        {
            return;
        }
        if session.active_cursor().is_none() {
            self.read_previous_page(index);
            return;
        }
        let (Some(key), State::Idle(Availability::Loaded(Some(cursor)))) =
            (session.key(), &session.history)
        else {
            return;
        };
        let cursor = cursor.clone();
        let revision = session.revision;
        let task_revision = session.conversation.task_revision;
        let request = self.request(
            Command::History(key, Some(cursor.clone())),
            Pending::History(index),
        );
        self.sessions[index].history = State::Paging(
            cursor,
            Read {
                request,
                revision,
                task_revision,
            },
        );
    }

    pub(super) fn fail_history(&mut self, index: usize, request: u64, error: String) {
        let session = &mut self.sessions[index];
        if session.history.request() == Some(request) {
            if session.external.is_some() && matches!(session.history, State::Resuming(..)) {
                self.detach_external(index);
                self.sessions[index].error = Some(error);
                return;
            }
            session.cancel_history_read();
            let retrying = matches!(session.queue_state, super::QueueState::Retrying { .. })
                && !session.queue.is_empty();
            if retrying {
                let now = crate::application::presentation::now();
                if super::auto_resume::classify_retryable_error(&error, now).is_some() {
                    self.schedule_auto_resume(index, &error, now);
                    return;
                }
                self.sessions[index].pause_queue();
            }
            self.sessions[index].error = Some(error);
        }
    }

    pub(super) fn complete_resume(
        &mut self,
        request: u64,
        index: usize,
        mut summary: Summary,
        history: Option<SessionHistoryPage>,
    ) {
        let session = &mut self.sessions[index];
        let State::Resuming(
            _,
            Read {
                request: owner,
                revision,
                ..
            },
        ) = &session.history
        else {
            return;
        };
        if *owner != request {
            return;
        }
        let revision = *revision;
        if session.key().as_ref() != Some(&summary.key) {
            self.fail_history(
                index,
                request,
                "Provider returned a different session".into(),
            );
            return;
        }
        if session.revision == revision {
            session.conversation.set_working(summary.working);
        }
        let parent = summary.parent_id.take();
        update_summary(session, summary, request);
        let key = session.key().expect("resumed session");
        if let Some(parent) = parent {
            self.note_provider_parent(index, parent);
        }
        let needs_page = history.is_none();
        if let Some(page) = history {
            self.complete_history(index, request, page);
        }
        if key.scope.provider == Provider::OpenCode {
            self.reconcile_relocated_chat(index, request);
            self.sessions[index].shell_poll_failed = false;
            self.sessions[index].background_dirty = true;
            self.request_shells(index);
            self.refresh_inbox(index);
        }
        if needs_page {
            let request = self.request(Command::History(key, None), Pending::History(index));
            let State::Resuming(available, read) =
                std::mem::take(&mut self.sessions[index].history)
            else {
                unreachable!();
            };
            self.sessions[index].history = State::Fetching(available, Read { request, ..read });
        }
    }

    pub(super) fn complete_history(
        &mut self,
        index: usize,
        request: u64,
        page: SessionHistoryPage,
    ) {
        let session = &mut self.sessions[index];
        let (read, older) = match &session.history {
            State::Resuming(_, read) | State::Fetching(_, read) => (read, false),
            State::Paging(_, read) => (read, true),
            State::Idle(_) => return,
        };
        if read.request != request {
            return;
        }
        let revision = read.revision;
        let loaded = session.loaded();
        // The first page precedes live rows, but can still seed a missing plan.
        // A live plan may have no transcript row (e.g. todo.updated).
        let replay_tasks = !older
            && (loaded || session.conversation.tasks.is_empty())
            && session.conversation.task_revision == read.task_revision;
        session.conversation.history_page(
            session.scope.provider,
            &page.data,
            older || !loaded,
            replay_tasks,
        );
        if session.scope.provider == Provider::OpenCode {
            session.reconcile_shell_history(&mut self.services);
            for message in &page.data {
                if message["type"] == "shell"
                    && message["status"] == "running"
                    && message["shellID"].is_string()
                {
                    session.shell_started(message);
                } else if message["type"] == "user" {
                    if let Some(id) = message["id"].as_str() {
                        session.inbox.settle(id);
                    }
                }
            }
        }
        if !older && session.revision == revision {
            if page.data.is_empty()
                && page.next_cursor.is_none()
                && !session.working()
                && session
                    .conversation
                    .entries
                    .iter()
                    .all(|e| e.previous_thread.is_some())
                && session
                    .provider_switch
                    .threads
                    .last()
                    .is_some_and(|t| !t.context.messages.is_empty())
            {
                session.provider_switch.needs_context = true;
            }
            if session.scope.provider == Provider::OpenCode {
                session
                    .conversation
                    .failure
                    .history(&page.data, page.is_working.unwrap_or(session.working()));
                if session.conversation.failure.notice().is_some() {
                    session.pause_queue();
                }
            }
            if let Some(working) = page.is_working {
                session.conversation.set_working(working);
                if session.scope.provider == Provider::Codex && working {
                    if let Some(turn) = page.data.last().filter(|t| t["status"] == "inProgress") {
                        session.conversation.resume_codex_turn(turn);
                    }
                }
            }
            session.reconcile_brief();
            if page.model.is_some() && !session.options_dirty {
                session.options.model = page.model;
                session.options.effort = page.effort;
            }
            if page.agent.is_some() && !session.options_dirty {
                session.options.agent = page.agent;
            }
        }
        let cursor = if older && page.data.is_empty() {
            None
        } else if older || !loaded {
            page.next_cursor
        } else {
            session.active_cursor().map(str::to_owned)
        };
        session.history = State::Idle(Availability::Loaded(cursor));
        session.disconnected = false;
        // Recover a missed result when inspecting a child after reconnecting.
        // Only the latest, still-current page can attest to its last execution.
        if !older
            && session.revision == revision
            && session.is_subagent()
            && page.is_working == Some(false)
            && !session.working()
        {
            let end = page
                .data
                .last()
                .and_then(|last| End::from_history(session.scope.provider, last));
            if let (Some(key), Some((end, at))) = (session.key(), end) {
                self.subagent_finished(&key.scope.project, &key.id, end, at);
            }
        }
        self.reconcile_codex_children(index);
    }
}

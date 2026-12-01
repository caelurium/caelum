use super::{update_summary, Pending, Session, Workspace};
use crate::application::{Command, Provider, Summary};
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

    fn request(&self) -> Option<u64> {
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
        let awaiting_antigravity_question = self.sessions[index].scope.provider
            == Provider::Antigravity
            && self.has_question(&self.sessions[index]);
        let session = &mut self.sessions[index];
        if !session.scope.provider_available()
            || session.loading()
            || session.submitting()
            || session.relocation.pending()
            || session.rewinding()
            || session.forgotten()
            || awaiting_antigravity_question
        {
            return;
        }
        let Some(key) = session.key() else {
            return;
        };
        session.error = None;
        let revision = session.revision;
        let request = self.request(Command::Resume(key), Pending::Resume(index));
        let State::Idle(available) = std::mem::take(&mut self.sessions[index].history) else {
            unreachable!();
        };
        self.sessions[index].history = State::Resuming(available, Read { request, revision });
    }

    pub fn older(&mut self, index: usize) {
        let session = &self.sessions[index];
        if !session.scope.provider_available()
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
        let request = self.request(
            Command::History(key, Some(cursor.clone())),
            Pending::History(index),
        );
        self.sessions[index].history = State::Paging(cursor, Read { request, revision });
    }

    pub(super) fn fail_history(&mut self, index: usize, request: u64, error: String) {
        let session = &mut self.sessions[index];
        if session.history.request() == Some(request) {
            session.cancel_history_read();
            session.error = Some(error);
        }
    }

    pub(super) fn complete_resume(
        &mut self,
        request: u64,
        index: usize,
        summary: Summary,
        history: Option<SessionHistoryPage>,
    ) {
        let session = &mut self.sessions[index];
        let State::Resuming(
            _,
            Read {
                request: owner,
                revision,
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
        update_summary(session, summary, request);
        let key = session.key().expect("resumed session");
        let needs_page = history.is_none();
        if let Some(page) = history {
            self.complete_history(index, request, page);
        }
        if key.scope.provider == Provider::OpenCode {
            self.request(
                Command::Shells(key.clone()),
                Pending::Shells(index, self.sessions[index].shell_revision),
            );
            self.refresh_inbox(index);
        }
        if needs_page {
            let request = self.request(Command::History(key, None), Pending::History(index));
            let State::Resuming(available, _) = std::mem::take(&mut self.sessions[index].history)
            else {
                unreachable!();
            };
            self.sessions[index].history = State::Fetching(available, Read { request, revision });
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
        session
            .conversation
            .history(session.scope.provider, &page.data, older || !loaded);
        if session.scope.provider == Provider::OpenCode {
            for message in &page.data {
                if message["type"] == "user" {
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
                    session.queue_paused = true;
                }
            }
            if let Some(working) = page.is_working {
                session.conversation.set_working(working);
            }
            if page.model.is_some() && !session.options_dirty {
                session.options.model = page.model;
                session.options.effort = page.effort;
            }
            if page.agent.is_some() && !session.options_dirty {
                session.options.agent = page.agent;
            }
        }
        let cursor = if older || !loaded {
            page.next_cursor
        } else {
            session.active_cursor().map(str::to_owned)
        };
        session.history = State::Idle(Availability::Loaded(cursor));
        session.disconnected = false;
        if !older && session.revision == revision && session.swarm_worker() {
            use crate::application::swarm::{Turn, WorkerState};
            let turn = if session.working() {
                Some(Turn::Running)
            } else if let Some(n) = session.conversation.failure.notice() {
                Some(Turn::Failed(n.message.clone()))
            } else if page
                .data
                .iter()
                .rev()
                .find(|v| v["type"] == "assistant")
                .is_some_and(|v| v["finish"] == "stop" || v["finish"] == "end_turn")
            {
                Some(Turn::Complete)
            } else {
                None
            };
            if let (Some(turn), Some((lead, slot))) = (turn, self.swarm_lead(index)) {
                let worker = &self.sessions[lead].swarm.run.as_ref().unwrap().workers[slot];
                if matches!(
                    worker.state,
                    WorkerState::Child {
                        turn: Turn::Unconfirmed | Turn::Assigned | Turn::Running,
                        ..
                    }
                ) || (turn == Turn::Complete
                    && worker.evidence_blocker().is_some()
                    && matches!(
                        worker.state,
                        WorkerState::Child {
                            turn: Turn::Complete,
                            ..
                        }
                    ))
                {
                    self.swarm_turn(index, turn);
                }
            }
        }
    }
}

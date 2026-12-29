use super::{Provider, Session, SessionKey, Workspace};
use crate::application::Summary;
use caelum_protocol::SessionHistoryPage;

impl super::Scope {
    pub fn external_session(&self, input: &str) -> Option<SessionKey> {
        let input = input.trim();
        let id = input.strip_prefix("opencode://session/").unwrap_or(input);
        (self.provider == Provider::OpenCode
            && self.provider_available()
            && (5..=128).contains(&id.len())
            && id.starts_with("ses_")
            && crate::opencode::valid_session_id(id))
        .then(|| SessionKey {
            scope: self.clone(),
            id: id.into(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalSession {
    Detached,
    Connecting,
    Observing,
    Interactive,
}

impl Session {
    pub fn external(&self) -> Option<ExternalSession> {
        self.external
    }

    pub fn interactive(&self) -> bool {
        match self.external {
            None => true,
            Some(ExternalSession::Interactive) => !self.disconnected,
            _ => false,
        }
    }

    pub(super) fn detached(&self) -> bool {
        self.external == Some(ExternalSession::Detached)
    }
}

impl Workspace {
    /// Reserve the exact local slot before the read so even an unlisted ID
    /// can receive events racing its first history page. Never enqueue Start.
    pub fn attach_external(&mut self, key: SessionKey) -> Option<usize> {
        if key.scope.external_session(&key.id).as_ref() != Some(&key)
            || self.sessions.iter().any(|s| s.has_previous_key(&key))
        {
            return None;
        }
        let index = if let Some(i) = self
            .sessions
            .iter()
            .position(|s| s.key().as_ref() == Some(&key))
        {
            let s = &self.sessions[i];
            if s.forgotten()
                || s.archived()
                || s.is_subagent()
                || s.relocation.pending()
                || s.rewinding()
            {
                return None;
            }
            if s.submitting()
                || s.stopping()
                || s.commanding()
                || s.external == Some(ExternalSession::Connecting)
            {
                return Some(i);
            }
            i
        } else {
            let mut s = Session::new(key.scope);
            s.title = key.id.clone();
            s.remote_id = Some(key.id);
            s.invalidate_history();
            self.push_session(s)
        };
        let s = &mut self.sessions[index];
        s.cancel_history_read();
        s.external = Some(ExternalSession::Connecting);
        if !s.queue.is_empty() {
            s.pause_queue();
        }
        self.refresh(index);
        Some(index)
    }

    pub fn detach_external(&mut self, index: usize) {
        let Some(s) = self.sessions.get_mut(index) else {
            return;
        };
        if s.external.is_none() || s.submitting() || s.stopping() {
            return;
        }
        s.external = Some(ExternalSession::Detached);
        s.attaching_events.clear();
        s.cancel_history_read();
        s.conversation.set_working(false);
        s.detach_shells(&mut self.services);
        s.focus.cancel_live();
        if !s.queue.is_empty() {
            s.pause_queue();
        }
        s.disconnected = false;
        s.error = None;
        s.revision += 1;
        self.pending
            .retain(|_, pending| !pending.location_read(index));
    }

    pub(super) fn complete_attachment(
        &mut self,
        request: u64,
        index: usize,
        summary: Summary,
        history: SessionHistoryPage,
        interactive: bool,
    ) {
        let s = &mut self.sessions[index];
        if s.history.request() != Some(request) || s.external.is_none() || s.detached() {
            return;
        }
        if s.key().as_ref() != Some(&summary.key) || summary.parent_id.is_some() {
            self.fail_history(
                index,
                request,
                "OpenCode returned a different session".into(),
            );
            return;
        }
        s.external = Some(if interactive {
            ExternalSession::Interactive
        } else {
            ExternalSession::Observing
        });
        s.disconnected = false;
        // Even a title or permission event advances the revision and prevents
        // complete_history from applying the activity snapshot. Seed it first,
        // so a staged execution end can still win over the read.
        if !s.attaching_events.is_empty() {
            s.conversation
                .set_working(history.is_working.unwrap_or(summary.working));
        }
        for (method, data) in std::mem::take(&mut s.attaching_events) {
            self.provider_event(
                &summary.key.scope.project,
                Provider::OpenCode,
                &method,
                &data,
            );
        }
        self.complete_resume(request, index, summary, Some(history));
    }
}

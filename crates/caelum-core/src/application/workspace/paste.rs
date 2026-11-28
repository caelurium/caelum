use std::{mem, ops::Range};

use super::{Pending, Session, Workspace};
use crate::application::{paste, Command, Reply, Scope, Task, TaskReply};

pub(super) struct Span {
    scope: Scope,
    range: Range<usize>,
    original: String,
    label: String,
}

impl Span {
    fn matches(&self, scope: &Scope, draft: &str) -> bool {
        &self.scope == scope && draft.get(self.range.clone()) == Some(&self.original)
    }
}

#[derive(Default)]
pub(super) enum State {
    #[default]
    Idle,
    Offered(Span),
    Loading(Span, u64),
    Replaced(Range<usize>),
}

impl Session {
    /// Recognize the native paste before insertion; the clipboard text stays in the draft.
    pub fn offer_paste(&mut self, start: usize, text: &str) {
        if let Some(label) = paste::label(text) {
            let original = text.replace("\r\n", "\n");
            self.paste = State::Offered(Span {
                scope: self.scope.clone(),
                range: start..start.saturating_add(original.len()),
                original,
                label,
            });
        }
    }

    /// The suggestion for this exact span, and whether its snapshot is being fetched.
    pub fn paste_offer(&self, draft: &str) -> Option<(&str, bool)> {
        let (span, loading) = match &self.paste {
            State::Offered(span) => (span, false),
            State::Loading(span, _) => (span, true),
            _ => return None,
        };
        span.matches(&self.scope, draft)
            .then_some((span.label.as_str(), loading))
    }

    pub fn paste_edited(&mut self, draft: &str) {
        if matches!(&self.paste, State::Offered(span) | State::Loading(span, _) if !span.matches(&self.scope, draft))
        {
            self.keep_paste_as_text();
        }
    }

    pub fn keep_paste_as_text(&mut self) {
        self.paste = State::Idle;
    }

    /// The editor can replay this deletion without resetting its selection or undo history.
    pub fn take_replaced_paste(&mut self) -> Option<Range<usize>> {
        let State::Replaced(range) = &self.paste else {
            return None;
        };
        let range = range.clone();
        self.paste = State::Idle;
        Some(range)
    }
}

impl Workspace {
    pub fn hydrate_paste(&mut self, index: usize) {
        let session = &mut self.sessions[index];
        if !matches!(session.paste, State::Offered(_)) {
            return;
        }
        let State::Offered(span) = mem::take(&mut session.paste) else {
            unreachable!()
        };
        if !span.matches(&session.scope, &session.draft) || session.archived() {
            return;
        }
        if session.attaching + session.attachments.len() >= 16 {
            session.attachment_error(span.label, "Attach at most 16 items per message".into());
            return;
        }
        session
            .attachment_errors
            .retain(|(name, _)| *name != span.label);
        let task = Task::HydratePaste {
            project: session.scope.project.clone(),
            text: span.original.clone(),
        };
        let request = self.request(Command::Task(task), Pending::HydratePaste(index));
        self.sessions[index].paste = State::Loading(span, request);
    }

    pub(super) fn finish_paste(
        &mut self,
        index: usize,
        request: u64,
        result: Result<Reply, String>,
    ) {
        let session = &mut self.sessions[index];
        if !matches!(session.paste, State::Loading(_, id) if id == request) {
            return;
        }
        let State::Loading(span, _) = mem::take(&mut session.paste) else {
            unreachable!()
        };
        if !span.matches(&session.scope, &session.draft)
            || session.archived()
            || session.forgotten()
        {
            return;
        }
        match result {
            Ok(Reply::Task(TaskReply::Hydrated(attachment))) => {
                if self.attach(index, attachment) {
                    let session = &mut self.sessions[index];
                    session.draft.replace_range(span.range.clone(), "");
                    session.paste = State::Replaced(span.range);
                }
            }
            other => session.attachment_error(
                span.label,
                other
                    .err()
                    .unwrap_or_else(|| "Unexpected paste response".into()),
            ),
        }
    }
}

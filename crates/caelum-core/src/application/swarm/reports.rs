use super::{Role, Run};
use crate::application::{presentation, Conversation, Entry};
use serde::{Deserialize, Serialize};

/// A stage result saved with the run. Older runs only recorded the text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Confirmation {
    Recorded {
        text: String,
        at: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
    Legacy(String),
}

impl Role {
    fn confirmed_event(self) -> &'static str {
        match self {
            Self::Explore => "Orchestrator confirmed explorer findings; starting writers",
            Self::Write => "Orchestrator confirmed writer changes",
        }
    }
}

impl Run {
    pub(crate) fn brief_due(&self) -> bool {
        self.explorer_confirmation.is_none()
            && !self.explorers_pending()
            && self
                .workers
                .iter()
                .any(|w| w.role == Role::Explore && !w.report.trim().is_empty())
            && self.workers.iter().any(|w| {
                w.role == Role::Write && (w.task.is_some() || w.state == super::WorkerState::Queued)
            })
    }

    fn confirmation(&self, stage: Role) -> Option<&Confirmation> {
        match stage {
            Role::Explore => self.explorer_confirmation.as_ref(),
            Role::Write => self.writer_confirmation.as_ref(),
        }
    }

    pub(super) fn confirmation_text(&self, stage: Role) -> Option<&str> {
        let text = match self.confirmation(stage)? {
            Confirmation::Recorded { text, .. } | Confirmation::Legacy(text) => text.trim(),
        };
        (!text.is_empty()).then_some(text)
    }

    /// Publishes the orchestrator's first result for a stage as a completed lead reply.
    /// An empty result settles the stage without adding a message.
    pub fn finish_confirmation(&mut self, stage: Role, text: String, lead: &mut Conversation) {
        if self.confirmation(stage).is_some() {
            return;
        }
        let confirmation = Confirmation::Recorded {
            text,
            at: presentation::now(),
            after: lead.entries.last().map(|entry| entry.id.clone()),
        };
        match stage {
            Role::Explore => self.explorer_confirmation = Some(confirmation),
            Role::Write => self.writer_confirmation = Some(confirmation),
        }
        if let Some(entry) = self.report_entry(stage) {
            self.record(
                None,
                if stage == Role::Explore && self.workers.iter().any(|w| w.task.is_some()) {
                    "Orchestrator confirmed explorer findings"
                } else {
                    stage.confirmed_event()
                },
            );
            lead.entries.push(entry);
        }
    }

    pub(crate) fn restore_reports(&self, lead: &mut Conversation) {
        for stage in [Role::Explore, Role::Write] {
            if let Some(entry) = self.report_entry(stage) {
                entry.insert_local(&mut lead.entries);
            }
        }
    }

    fn report_entry(&self, stage: Role) -> Option<Entry> {
        let text = self.confirmation_text(stage)?;
        let (at, after) = match self.confirmation(stage)? {
            Confirmation::Recorded { at, after, .. } => (*at, after.clone()),
            Confirmation::Legacy(_) => {
                let at = self
                    .activity
                    .iter()
                    .rev()
                    .find(|event| event.worker.is_none() && event.text == stage.confirmed_event())
                    .map(|event| event.at)
                    .unwrap_or_else(|| match stage {
                        Role::Explore => self.started,
                        Role::Write => self.activity.last().map_or(self.started, |event| event.at),
                    });
                (at, None)
            }
        };
        let kind = match stage {
            Role::Explore => "brief",
            Role::Write => "review",
        };
        Some(Entry::local_reply(
            format!("swarm-{}-{kind}", self.id),
            text.to_owned(),
            at,
            after,
        ))
    }
}

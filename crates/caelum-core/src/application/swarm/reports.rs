use super::{task::TaskResult, Phase, Role, Run, Turn, Worker, WorkerState};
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exploration_round: Option<u64>,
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
        self.notebook.is_none()
            && self.explorer_confirmation.is_none()
            && !self.explorers_pending()
            && self
                .workers
                .iter()
                .any(|w| w.role == Role::Explore && !w.report.trim().is_empty())
            && self.workers.iter().any(|w| {
                w.role == Role::Write && (w.task.is_some() || w.state == super::WorkerState::Queued)
            })
    }

    pub(crate) fn group_report_due(&self) -> bool {
        matches!(self.phase, Phase::Ready { .. } | Phase::Paused { .. })
            && self.notebook.is_some()
            && !self.explorers_pending()
            && self.group_needs_report()
    }

    pub(crate) fn group_needs_report(&self) -> bool {
        let Some(book) = &self.notebook else {
            return false;
        };
        match &self.explorer_confirmation {
            None => true,
            Some(Confirmation::Recorded {
                exploration_round, ..
            }) => *exploration_round != Some(book.round),
            Some(Confirmation::Legacy(_)) => false,
        }
    }

    pub(crate) fn explorers(&self) -> impl Iterator<Item = (usize, &Worker)> {
        self.workers
            .iter()
            .enumerate()
            .filter(|(_, w)| w.role == Role::Explore)
    }

    pub(crate) fn group_reporter(&self) -> Option<usize> {
        self.explorers()
            .filter(|(slot, w)| {
                !self.worker_retired(*slot)
                    && self
                        .setup
                        .placement(*slot)
                        .is_none_or(|r| !self.paused_runners.contains(&r.project))
                    && matches!(
                        w.state,
                        WorkerState::Child {
                            turn: Turn::Complete,
                            ..
                        }
                    )
            })
            .min_by_key(|(_, w)| !w.accepted())
            .map(|(slot, _)| slot)
    }

    pub(crate) fn group_material(&self) -> String {
        let mut material = format!(
            "Shared notebook (working notes, newest first):\n{}\nFinal reports:",
            self.notebook_digest()
        );
        for (slot, w) in self.explorers() {
            let receipt = w.task.as_ref().and_then(|t| {
                let (kind, evidence) = match &t.result {
                    TaskResult::Accepted(s) => ("ACCEPTED", s.as_ref()),
                    TaskResult::Blocked(s) => ("BLOCKED", s.as_str()),
                    TaskResult::Pending | TaskResult::Recovery(_) => return None,
                };
                Some(format!("{kind} #{}.{}: {evidence}", slot + 1, t.attempt))
            });
            let report = w.report.trim();
            let receipt = receipt.as_deref().filter(|s| !report.starts_with(s));
            let snippet: String = receipt
                .into_iter()
                .flat_map(|s| s.chars().chain(['\n']))
                .chain(report.chars())
                .take(480)
                .collect();
            material.push_str(&format!(
                "\n#{}.{} {} [{}]: {snippet}",
                slot + 1,
                w.attempt(),
                w.title,
                self.exploration_gap(slot, w).unwrap_or("accepted")
            ));
        }
        material
    }

    fn exploration_gap(&self, slot: usize, w: &Worker) -> Option<&'static str> {
        if w.accepted() {
            return None;
        }
        Some(if self.worker_retired(slot) {
            "runner lost before acceptance"
        } else {
            match w.state {
                WorkerState::Child {
                    turn: Turn::Complete,
                    ..
                } => w.evidence_blocker().unwrap_or("no final evidence"),
                WorkerState::Failed(_)
                | WorkerState::Child {
                    turn: Turn::Failed(_),
                    ..
                } => "assignment failed",
                _ => "assignment unfinished",
            }
        })
    }

    pub(crate) fn group_reply(&self, synthesis: Option<(usize, &str)>) -> String {
        match synthesis.filter(|(_, s)| !s.trim().is_empty()) {
            Some((slot, text)) => {
                let mut reply = format!("**Explorer group report** · explorer #{}\n\n{}", slot + 1, text.trim());
                let gaps: Vec<_> = self.explorers().filter_map(|(i, w)| {
                    Some(format!("- #{} {}: {}", i + 1, w.title, self.exploration_gap(i, w)?))
                }).collect();
                if !gaps.is_empty() {
                    reply.push_str("\n\n**Assignments without accepted evidence**\n");
                    reply.push_str(&gaps.join("\n"));
                }
                reply
            }
            None => format!("**Explorer group report** · saved findings\n\nNo explorer synthesis was available.\n\n{}", self.group_material()),
        }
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

    /// Publishes one lead reply per stage. Retried explorers revise the same group reply.
    pub fn finish_confirmation(&mut self, stage: Role, text: String, lead: &mut Conversation) {
        let previous = self.confirmation(stage);
        let replacing = previous.is_some();
        let (at, after) = match previous {
            None => (
                presentation::now(),
                lead.entries.last().map(|e| e.id.clone()),
            ),
            Some(Confirmation::Recorded { at, after, .. })
                if stage == Role::Explore && self.group_needs_report() =>
            {
                (*at, after.clone())
            }
            _ => return,
        };
        let confirmation = Confirmation::Recorded {
            text,
            at,
            after,
            exploration_round: self
                .notebook
                .as_ref()
                .filter(|_| stage == Role::Explore)
                .map(|b| b.round),
        };
        match stage {
            Role::Explore => self.explorer_confirmation = Some(confirmation),
            Role::Write => self.writer_confirmation = Some(confirmation),
        }
        if let Some(entry) = self.report_entry(stage) {
            self.record(
                None,
                if stage == Role::Explore && self.notebook.is_some() {
                    "Explorer group report delivered to the orchestrator"
                } else if stage == Role::Explore && self.workers.iter().any(|w| w.task.is_some()) {
                    "Orchestrator confirmed explorer findings"
                } else {
                    stage.confirmed_event()
                },
            );
            if replacing {
                if let Some(old) = lead.entries.iter_mut().find(|e| e.id == entry.id) {
                    *old = entry;
                } else {
                    entry.insert_local(&mut lead.entries);
                }
            } else {
                lead.entries.push(entry);
            }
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

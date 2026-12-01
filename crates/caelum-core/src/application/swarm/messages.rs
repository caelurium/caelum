use super::{pool::Delivery, task::TaskResult, Run};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MessageId {
    Note(u64),
    Handoff(usize, usize),
    Prerequisite {
        from: usize,
        to: usize,
        attempt: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    pub slot: usize,
    pub attempt: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Claim,
    Finding,
    Question,
    Answer,
    Handoff,
    Prerequisite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageStatus {
    Posted,
    Pending,
    Sending,
    ServiceAccepted,
    Unconfirmed,
    NotDelivered,
    InAssignment,
}

/// A shared message within one run. Service acceptance is not a read receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: MessageId,
    pub at: Option<u64>,
    pub from: Peer,
    pub to: Option<Peer>,
    pub kind: MessageKind,
    pub text: Arc<str>,
    pub status: MessageStatus,
    pub reply_to: Option<u64>,
    pub earlier_attempt: bool,
    /// The latest accepted assignment that also carried this inbox handoff.
    pub also_in_assignment: Option<u32>,
    pub work: Option<super::MailState>,
    pub followup_reply: Option<Arc<str>>,
}

#[derive(Default)]
pub(crate) struct Assignment {
    pub text: String,
    pub contents: AssignmentContents,
}

#[derive(Default)]
pub(crate) struct AssignmentContents {
    pub(super) addressed_notes: Vec<u64>,
    pub(super) handoffs: Vec<usize>,
    pub(super) prerequisites: Vec<(usize, u32)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Admission {
    at: u64,
    attempt: u32,
    sources: Vec<(usize, u32)>,
}

impl Run {
    pub(crate) fn assignment_accepted(
        &mut self,
        slot: usize,
        attempt: u32,
        contents: AssignmentContents,
    ) {
        if self.workers[slot].attempt() != attempt
            || self.worker_retired(slot)
            || !matches!(
                self.phase,
                super::Phase::Ready { .. } | super::Phase::Paused { .. }
            )
        {
            return;
        }
        if let Some(book) = &mut self.notebook {
            book.in_assignment(&contents.addressed_notes);
        }
        for n in contents.handoffs {
            self.handoffs[n].in_assignment = Some(attempt);
        }
        let Some(task) = self.workers[slot].task.as_mut() else {
            return;
        };
        if contents.prerequisites.is_empty()
            || task.admissions.back().is_some_and(|a| a.attempt == attempt)
        {
            return;
        }
        if task.admissions.len() == 8 {
            task.admissions.pop_front();
        }
        task.admissions.push_back(Admission {
            at: crate::application::presentation::now(),
            attempt,
            sources: contents.prerequisites,
        });
    }

    pub fn message_count(&self) -> usize {
        self.handoffs.len()
            + self.notebook.as_ref().map_or(0, |b| b.message_count())
            + self
                .workers
                .iter()
                .filter_map(|w| w.task.as_ref())
                .flat_map(|t| &t.admissions)
                .map(|a| a.sources.len())
                .sum::<usize>()
    }

    /// Reads the recorded exchanges without opening worker sessions or scheduling delivery.
    pub fn messages(&self) -> impl Iterator<Item = Message> + '_ {
        let notes = self.notebook.iter().flat_map(|b| b.messages());
        let handoffs = self.handoffs.iter().map(|h| Message {
            id: MessageId::Handoff(h.from, h.to),
            at: h.posted.map(|p| p.at),
            from: Peer {
                slot: h.from,
                attempt: h.posted.map(|p| p.attempt),
            },
            to: Some(Peer {
                slot: h.to,
                attempt: None,
            }),
            kind: MessageKind::Handoff,
            text: h.text.clone(),
            status: match h.delivery {
                Delivery::Pending => MessageStatus::Pending,
                Delivery::Sending => MessageStatus::Sending,
                Delivery::Delivered => MessageStatus::ServiceAccepted,
                Delivery::Unconfirmed => MessageStatus::Unconfirmed,
                Delivery::NotDelivered => MessageStatus::NotDelivered,
            },
            reply_to: None,
            earlier_attempt: false,
            also_in_assignment: h.in_assignment,
            followup_reply: h
                .followup
                .as_ref()
                .filter(|(_, s)| !s.is_empty())
                .map(|(_, s)| s.clone()),
            work: h
                .followup
                .as_ref()
                .map(|(w, _)| *w)
                .or_else(|| self.mail_state_for_handoff(h.from, h.to)),
        });
        let evidence = self
            .workers
            .iter()
            .enumerate()
            .filter_map(|(to, w)| Some((to, w.task.as_ref()?)))
            .flat_map(move |(to, task)| {
                task.admissions.iter().flat_map(move |a| {
                    a.sources.iter().filter_map(move |&(from, version)| {
                        let source = self.workers.get(from)?.task.as_ref()?;
                        let TaskResult::Accepted(text) = &source.result else {
                            return None;
                        };
                        (source.attempt == version).then(|| Message {
                            id: MessageId::Prerequisite {
                                from,
                                to,
                                attempt: a.attempt,
                            },
                            at: Some(a.at),
                            from: Peer {
                                slot: from,
                                attempt: Some(version),
                            },
                            to: Some(Peer {
                                slot: to,
                                attempt: Some(a.attempt),
                            }),
                            kind: MessageKind::Prerequisite,
                            text: text.clone(),
                            status: MessageStatus::InAssignment,
                            reply_to: None,
                            earlier_attempt: a.attempt != task.attempt,
                            also_in_assignment: None,
                            work: None,
                            followup_reply: None,
                        })
                    })
                })
            });
        notes.chain(handoffs).chain(evidence)
    }
}

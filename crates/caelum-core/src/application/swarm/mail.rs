use super::{Delivery, Phase, Role, Run, Turn, Worker, WorkerState};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MailState {
    Queued,
    Claimed,
    Handled,
    NoReply,
    Unconfirmed,
    Unavailable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Mailbox(BTreeMap<usize, Batch>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Batch {
    pub attempt: u32,
    pub items: Items,
    pub message: String,
    pub state: BatchState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Items {
    Questions(Vec<u64>),
    Handoff(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum BatchState {
    Sending,
    Accepted,
    Unconfirmed,
}

#[derive(Debug)]
pub enum MailRead {
    Accepted,
    Unknown,
    Finished {
        succeeded: bool,
        reply: String,
        answers: Vec<String>,
    },
}

impl Worker {
    pub fn assignment_complete(&self) -> bool {
        matches!(
            self.state,
            WorkerState::Child {
                turn: Turn::Complete,
                ..
            }
        ) && self.accepted()
    }
}

impl Mailbox {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(crate) fn get(&self, slot: usize) -> Option<&Batch> {
        self.0.get(&slot)
    }
    pub(crate) fn remove(&mut self, slot: usize) -> Option<Batch> {
        self.0.remove(&slot)
    }
}

impl Run {
    pub(super) fn valid_mailbox(&self) -> bool {
        self.mailbox.0.iter().all(|(&slot, b)| {
            let Some(w) = self.workers.get(slot) else {
                return false;
            };
            let Some(k) = w.state.key() else { return false };
            w.attempt() == b.attempt
                && match &b.items {
                    Items::Handoff(n) => self
                        .handoffs
                        .get(*n)
                        .is_some_and(|h| h.to == slot && h.message(&self.id) == b.message),
                    Items::Questions(ids) => {
                        w.role == Role::Explore
                            && self.notebook.is_some()
                            && ids.len() <= 6
                            && ids.windows(2).all(|p| p[0] < p[1])
                            && ids.last().is_some_and(|rev| {
                                b.message == format!("msg_{}_mail{}v{rev}", k.id, b.attempt)
                            })
                    }
                }
        })
    }
    pub fn mail_state(&self, slot: usize) -> Option<MailState> {
        if self.worker_retired(slot)
            || matches!(self.phase, Phase::Stopped { .. } | Phase::Failed(_))
        {
            return None;
        }
        if let Some(b) = self.mailbox.get(slot) {
            return Some(if b.state == BatchState::Unconfirmed {
                MailState::Unconfirmed
            } else {
                MailState::Claimed
            });
        }
        (self.workers.get(slot)?.assignment_complete() && self.mail_waiting(slot))
            .then_some(MailState::Queued)
    }

    pub(crate) fn mail_waiting(&self, slot: usize) -> bool {
        (self.workers[slot].role == Role::Explore
            && self
                .notebook
                .as_ref()
                .is_some_and(|b| b.can_claim(slot, self.workers[slot].attempt())))
            || self
                .handoffs
                .iter()
                .any(|h| h.to == slot && h.delivery == Delivery::Pending)
    }

    pub(super) fn mail_state_for_handoff(&self, from: usize, to: usize) -> Option<MailState> {
        let batch = self.mailbox.get(to)?;
        let Items::Handoff(n) = batch.items else {
            return None;
        };
        (self.handoffs.get(n)?.from == from).then_some(if batch.state == BatchState::Unconfirmed {
            MailState::Unconfirmed
        } else {
            MailState::Claimed
        })
    }

    pub(crate) fn mail_pending(&self) -> bool {
        !self.mailbox.is_empty() || self.notebook.as_ref().is_some_and(|b| b.queued_questions())
    }

    pub(crate) fn queued_mail(&self) -> bool {
        self.notebook.as_ref().is_some_and(|b| b.queued_questions())
            || self
                .handoffs
                .iter()
                .any(|h| h.delivery == Delivery::Pending)
    }

    pub(crate) fn claim_mail(&mut self, slot: usize) -> Option<(Batch, String)> {
        let w = &self.workers[slot];
        if !matches!(self.phase, Phase::Ready { .. })
            || self.worker_retired(slot)
            || !w.assignment_complete()
            || self.mailbox.get(slot).is_some()
        {
            return None;
        }
        let child = &w.state.key()?.id;
        let attempt = w.attempt();
        let base = self.base().unwrap_or_default().to_owned();
        let (items, message, prompt) = if let Some((n, h)) = self
            .handoffs
            .iter_mut()
            .enumerate()
            .find(|(_, h)| h.to == slot && h.delivery == Delivery::Pending)
        {
            h.delivery = Delivery::Sending;
            (Items::Handoff(n),h.message(&self.id),format!("Finding from worker #{:02} for your assignment at {base}:\n{}\n\nRespond to this follow-up in your current checkout. Keep your original assignment report intact.",h.from+1,h.text))
        } else {
            if w.role != Role::Explore {
                return None;
            }
            let (revs, prompt) = self.notebook.as_mut()?.claim(slot, attempt)?;
            let message = format!("msg_{child}_mail{attempt}v{}", revs.last()?);
            (Items::Questions(revs), message, prompt)
        };
        let batch = Batch {
            attempt,
            items,
            message,
            state: BatchState::Sending,
        };
        self.mailbox.0.insert(slot, batch.clone());
        Some((batch, prompt))
    }

    pub(crate) fn mark_mail(&mut self, slot: usize, state: BatchState) {
        let Some(b) = self.mailbox.0.get_mut(&slot) else {
            return;
        };
        b.state = state;
        match &b.items {
            Items::Handoff(n) => {
                let h = &mut self.handoffs[*n];
                if h.delivery != Delivery::Delivered {
                    h.delivery = match state {
                        BatchState::Sending => Delivery::Sending,
                        BatchState::Accepted => Delivery::Delivered,
                        BatchState::Unconfirmed => Delivery::Unconfirmed,
                    };
                }
            }
            Items::Questions(ids) => {
                if let Some(book) = &mut self.notebook {
                    book.mark_batch(ids, state);
                }
            }
        }
    }

    pub(crate) fn abandon_mail(&mut self, slot: usize) {
        if let Some(b) = self.mailbox.remove(slot) {
            match b.items {
                Items::Handoff(n) => {
                    self.handoffs[n].stop();
                    self.handoffs[n].followup = Some((MailState::Unconfirmed, "".into()));
                }
                Items::Questions(ids) => {
                    if let Some(book) = &mut self.notebook {
                        book.abandon(&ids);
                    }
                }
            }
        }
    }

    pub(crate) fn unsent_mail(&mut self, slot: usize) {
        if let Some(b) = self.mailbox.remove(slot) {
            match b.items {
                Items::Handoff(n) => self.handoffs[n].delivery = Delivery::Pending,
                Items::Questions(ids) => {
                    if let Some(book) = &mut self.notebook {
                        book.requeue(&ids);
                    }
                }
            }
        }
    }

    pub(crate) fn pause_mail(&mut self) {
        for slot in self.mailbox.0.keys().copied().collect::<Vec<_>>() {
            self.mark_mail(slot, BatchState::Unconfirmed);
        }
    }
}

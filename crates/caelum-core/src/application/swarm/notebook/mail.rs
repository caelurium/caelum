use super::*;
use crate::application::{
    presentation::now,
    swarm::{BatchState, MailState},
};

const BATCH_SIZE: usize = 6;

impl Note {
    fn offered_to(&self, slot: usize, attempt: u32) -> bool {
        self.work == Some(MailState::Queued)
            && self.from != slot
            && match self.kind {
                Kind::Open(None) => true,
                Kind::Ask(s, a) | Kind::Open(Some((s, a))) => (s, a) == (slot, attempt),
                _ => false,
            }
    }
}

impl Notebook {
    pub(in crate::application::swarm) fn stop_offers(&mut self) {
        for n in self
            .notes
            .iter_mut()
            .filter(|n| n.work == Some(MailState::Queued))
        {
            n.work = Some(MailState::Unavailable);
        }
    }

    pub(in crate::application::swarm) fn requeue(&mut self, ids: &[u64]) {
        for n in self.notes.iter_mut().filter(|n| ids.contains(&n.revision)) {
            n.work = Some(MailState::Queued);
        }
    }
    pub(in crate::application::swarm) fn queued_questions(&self) -> bool {
        self.notes.iter().any(|n| n.work == Some(MailState::Queued))
    }

    pub(in crate::application::swarm) fn can_claim(&self, slot: usize, attempt: u32) -> bool {
        self.notes.iter().any(|n| n.offered_to(slot, attempt))
    }

    pub(in crate::application::swarm) fn claim(
        &mut self,
        slot: usize,
        attempt: u32,
    ) -> Option<(Vec<u64>, String)> {
        let mut ids = Vec::new();
        let mut prompt=format!("Swarm follow-up for explorer #{}.{attempt}. Your original assignment is complete. Investigate these peer questions in your read-only checkout. Reply with one standalone ANSWER line per question; cite actual paths or state what you could not verify.\n",slot+1);
        for n in self
            .notes
            .iter_mut()
            .filter(|n| n.offered_to(slot, attempt))
            .take(BATCH_SIZE)
        {
            n.work = Some(MailState::Claimed);
            if n.kind == Kind::Open(None) {
                n.kind = Kind::Open(Some((slot, attempt)));
            }
            ids.push(n.revision);
            let _ = writeln!(
                prompt,
                "\n@{} from #{}.{}: {}\nReply: NOTE #{}.{attempt} ANSWER #{}.{} @{}: your answer",
                n.revision,
                n.from + 1,
                n.attempt,
                n.text,
                slot + 1,
                n.from + 1,
                n.attempt,
                n.revision
            );
        }
        (!ids.is_empty()).then_some((ids, prompt))
    }

    pub(in crate::application::swarm) fn mark_batch(&mut self, ids: &[u64], state: BatchState) {
        for n in self.notes.iter_mut().filter(|n| ids.contains(&n.revision)) {
            if state == BatchState::Accepted {
                n.receipt = Some(Receipt::Service);
            }
            n.work = Some(if state == BatchState::Unconfirmed {
                MailState::Unconfirmed
            } else {
                MailState::Claimed
            });
        }
    }

    pub(in crate::application::swarm) fn abandon(&mut self, ids: &[u64]) {
        for n in self.notes.iter_mut().filter(|n| ids.contains(&n.revision)) {
            n.work = Some(MailState::Unconfirmed);
        }
    }

    pub(crate) fn finish_answers(
        &mut self,
        slot: usize,
        attempt: u32,
        ids: &[u64],
        lines: &[String],
    ) -> Vec<usize> {
        let mut notify = Vec::new();
        for &id in ids {
            let Some(q) = self
                .notes
                .iter_mut()
                .find(|n| n.revision == id && n.kind.to() == Some(slot))
            else {
                continue;
            };
            q.receipt = Some(Receipt::Service);
            let (from, version) = (q.from, q.attempt);
            let prefix = format!(
                "NOTE #{}.{attempt} ANSWER #{}.{version} @{id}:",
                slot + 1,
                from + 1
            );
            let Some(answer) = lines
                .iter()
                .filter_map(|s| s.trim().strip_prefix(&prefix).map(str::trim))
                .find(|s| !s.is_empty() && s.len() <= NOTE_BYTES && *s != "your answer")
            else {
                q.work = Some(MailState::NoReply);
                continue;
            };
            q.work = Some(MailState::Handled);
            self.revision += 1;
            self.notes.push(Note {
                revision: self.revision,
                from: slot,
                attempt,
                kind: Kind::Answer(from, version),
                text: (*answer).into(),
                at: Some(now()),
                reply_to: Some(id),
                receipt: None,
                work: None,
            });
            self.readers.entry(from).or_default().requested = self.revision;
            if !notify.contains(&from) {
                notify.push(from);
            }
        }
        notify
    }
}

impl Run {
    pub(crate) fn queue_undelivered_questions(&mut self, slot: usize) {
        if !self.workers[slot].assignment_complete() {
            return;
        }
        let attempt = self.workers[slot].attempt();
        let Some(book) = &mut self.notebook else {
            return;
        };
        let answered: std::collections::BTreeSet<_> =
            book.notes.iter().filter_map(|n| n.reply_to).collect();
        for n in &mut book.notes {
            if n.kind == Kind::Ask(slot, attempt)
                && !answered.contains(&n.revision)
                && n.work.is_none()
                && matches!(n.receipt, None | Some(Receipt::Unconfirmed))
            {
                n.work = Some(MailState::Queued);
            }
        }
    }

    pub(crate) fn settle_offers(&mut self) {
        for h in &mut self.handoffs {
            if h.delivery == crate::application::swarm::Delivery::Pending
                && self.workers.get(h.to).is_some_and(|w| {
                    w.state.settled()
                        && !w.assignment_complete()
                        && !w.recovering()
                        && !w.missing_receipt()
                })
            {
                h.stop();
            }
        }
        let Some(book) = &self.notebook else { return };
        let unavailable: Vec<_> = book
            .notes
            .iter()
            .filter(|n| n.work == Some(MailState::Queued))
            .filter(|n| {
                !self.explorers().any(|(s, w)| {
                    n.offered_to(s, w.attempt())
                        && !self.worker_retired(s)
                        && (!w.state.settled() || w.assignment_complete() || w.recovering())
                })
            })
            .map(|n| n.revision)
            .collect();
        if !unavailable.is_empty() {
            for n in &mut self.notebook.as_mut().unwrap().notes {
                if unavailable.contains(&n.revision) {
                    n.work = Some(MailState::Unavailable);
                }
            }
        }
    }
}

use super::*;
use crate::application::{
    swarm::{FinalReport, Recovery, WorkerAction},
    SessionKey,
};

impl Workspace {
    pub fn swarm_worker_action(&self, lead: usize, slot: usize) -> Option<WorkerAction> {
        let run = self.sessions.get(lead)?.swarm.run.as_ref()?;
        let w = run.workers.get(slot)?;
        if !matches!(run.phase, Phase::Ready { .. } | Phase::Paused { .. })
            || run.worker_retired(slot)
            || !w.retryable()
        {
            return None;
        }
        if w.missing_receipt() {
            return Some(WorkerAction::Recover);
        }
        if let Some(reason) = self.swarm_followup_wait(lead, slot) {
            return Some(WorkerAction::Wait(reason));
        }
        if run.waiting_on(slot).next().is_some() {
            return Some(WorkerAction::Wait("Waiting for prerequisite"));
        }
        if let Some(i) = self.swarm_child(lead, slot) {
            if !self.sessions[i].can_send() {
                return Some(WorkerAction::Wait("Waiting for worker session"));
            }
        }
        Some(WorkerAction::Retry)
    }

    pub fn swarm_followup_wait(&self, lead: usize, slot: usize) -> Option<&'static str> {
        let run = self.sessions.get(lead)?.swarm.run.as_ref()?;
        if matches!(run.phase, Phase::Paused { .. }) {
            return Some("Scheduling paused");
        }
        if run
            .setup
            .placement(slot)
            .is_some_and(|r| run.paused_runners.contains(&r.project))
        {
            return Some("Runner offline");
        }
        let w = run.workers.get(slot)?;
        w.state.key()?;
        let Some(i) = self.swarm_child(lead, slot) else {
            return Some("Worker session unavailable");
        };
        let s = &self.sessions[i];
        if s.disconnected {
            Some("Runner offline")
        } else if self.needs_input(s) {
            Some("Waiting for input")
        } else if !s.queue.is_empty() || !s.inbox.items.is_empty() {
            Some("Waiting for queued messages")
        } else if s.working() || s.submitting() || s.stopping() {
            Some("Waiting for worker")
        } else if self.pending.values().any(|p|matches!(p,Pending::Swarm(r) if r.index==lead && r.id==run.id && matches!(&r.step,Step::Notebook(page) if page.slot==slot))) {
            Some("Finishing notebook delivery")
        } else {
            None
        }
    }

    pub(super) fn dispatch_evidence(&mut self, i: usize, lead: &SessionKey) {
        let r = self.sessions[i].swarm.run.as_ref().unwrap();
        let jobs: Vec<_> = r
            .workers
            .iter()
            .enumerate()
            .filter(|(slot, w)| {
                w.recovery() == Some(&Recovery::Queued)
                    && matches!(
                        w.state,
                        WorkerState::Child {
                            turn: Turn::Complete,
                            ..
                        }
                    )
                    && !r.worker_retired(*slot)
                    && self.swarm_followup_wait(i, *slot).is_none()
            })
            .take(r.free_slots())
            .filter_map(|(slot, w)| {
                Some((
                    slot,
                    w.attempt(),
                    Operation::Evidence {
                        child: w.state.key()?.clone(),
                        parent: r.owner(slot, lead)?.id,
                        role: w.role,
                        prompt: w.recovery_prompt(slot),
                    },
                ))
            })
            .collect();
        for (slot, attempt, op) in jobs {
            let run = self.sessions[i].run_mut();
            run.workers[slot].recover(Recovery::Checking);
            run.record(Some(slot), "Checking evidence in the worker session");
            self.swarm_request(
                i,
                Step::Evidence(slot, attempt),
                Command::Swarm(Box::new(op)),
            );
        }
    }

    pub(super) fn finish_evidence(
        &mut self,
        i: usize,
        slot: usize,
        attempt: u32,
        result: Result<Reply, String>,
    ) {
        let r = self.sessions[i].run_mut();
        if r.worker_retired(slot) {
            return;
        }
        let w = &mut r.workers[slot];
        if w.attempt() != attempt || w.recovery() != Some(&Recovery::Checking) {
            return;
        }
        let reply = result.and_then(|v| match v {
            Reply::Swarm(o) => match *o {
                Outcome::Evidence(text) => Ok(text),
                _ => Err("Unexpected evidence result".into()),
            },
            _ => Err("Unexpected evidence reply".into()),
        });
        let why = match reply {
            Ok(text) if w.observe_receipt(&FinalReport::read(slot, attempt, &text)) => None,
            Ok(_) => Some("The worker did not supply evidence for this attempt.".into()),
            Err(e) => Some(format!(
                "Evidence request unconfirmed: {}",
                e.chars().take(320).collect::<String>()
            )),
        };
        if let Some(reason) = why {
            w.recover(Recovery::Attention(reason));
        }
        let status = w.evidence_blocker().unwrap_or("Evidence accepted");
        let detail = w.evidence_detail().unwrap_or_default();
        let message = format!("{status}: {detail}");
        r.record(Some(slot), message);
        r.queue_undelivered_questions(slot);
        self.dispatch_swarm(i);
        self.review_settled_swarm(i);
    }

    pub(in crate::application::workspace) fn wake_swarm_followups(&mut self) {
        for i in 0..self.sessions.len() {
            if !self.sessions[i].forgotten()
                && self.sessions[i].swarm.run.as_ref().is_some_and(|r| {
                    matches!(r.phase, Phase::Ready { .. })
                        && (r.queued_mail()
                            || r.workers
                                .iter()
                                .any(|w| w.recovery() == Some(&Recovery::Queued)))
                })
            {
                self.dispatch_swarm(i);
            }
        }
    }
}

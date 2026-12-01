use super::*;
use crate::application::{
    swarm::{BatchState, Items, MailRead, MailState},
    SessionKey,
};

impl Workspace {
    pub(in crate::application::workspace) fn disconnect_worker_mail(&mut self, project: &str) {
        for session in &mut self.sessions {
            let Some(r) = session.swarm.run.as_ref() else {
                continue;
            };
            let slots: Vec<_> = r
                .workers
                .iter()
                .enumerate()
                .filter_map(|(slot, w)| {
                    (r.mailbox.get(slot).is_some()
                        && w.state.key().is_some_and(|k| k.scope.project == project))
                    .then_some(slot)
                })
                .collect();
            for slot in slots {
                session.run_mut().mark_mail(slot, BatchState::Unconfirmed);
            }
        }
    }

    pub(super) fn dispatch_mail(&mut self, i: usize, lead: &SessionKey) {
        let count = self.sessions[i].swarm.run.as_ref().unwrap().workers.len();
        for slot in 0..count {
            let r = self.sessions[i].swarm.run.as_ref().unwrap();
            if r.free_slots() == 0 {
                break;
            }
            if r.mail_state(slot) != Some(MailState::Queued)
                || self.swarm_followup_wait(i, slot).is_some()
            {
                continue;
            }
            let Some(parent) = r.owner(slot, lead) else {
                continue;
            };
            let r = self.sessions[i].run_mut();
            let Some((batch, text)) = r.claim_mail(slot) else {
                continue;
            };
            let w = &r.workers[slot];
            let child = w.state.key().unwrap().clone();
            let op = match &batch.items {
                Items::Questions(ids) => Operation::DeliverQuestions {
                    child,
                    parent: parent.id,
                    attempt: batch.attempt,
                    revision: *ids.last().unwrap(),
                    text,
                },
                Items::Handoff(_) => Operation::Handoff {
                    child,
                    parent: parent.id,
                    role: w.role,
                    message: batch.message.clone(),
                    text,
                    lookup: false,
                },
            };
            r.record(Some(slot), "Picked up follow-up mail");
            self.swarm_request(
                i,
                Step::MailSent(slot, batch.message),
                Command::Swarm(Box::new(op)),
            );
        }
    }

    pub(super) fn finish_mail_send(
        &mut self,
        i: usize,
        slot: usize,
        message: &str,
        result: Result<Reply, String>,
    ) {
        let r = self.sessions[i].run_mut();
        let Some(b) = r
            .mailbox
            .get(slot)
            .filter(|b| b.message == message && b.attempt == r.workers[slot].attempt())
        else {
            return;
        };
        let accepted = matches!(result,Ok(Reply::Swarm(o)) if matches!((&b.items,o.as_ref()),(Items::Questions(_),Outcome::QuestionsSent)|(Items::Handoff(_),Outcome::Handoff(true))));
        r.mark_mail(
            slot,
            if accepted {
                BatchState::Accepted
            } else {
                BatchState::Unconfirmed
            },
        );
        self.inspect_mail(i, slot);
    }

    pub(super) fn reconcile_mail(&mut self, i: usize, project: Option<&str>) {
        let Some(r) = self.sessions.get(i).and_then(|s| s.swarm.run.as_ref()) else {
            return;
        };
        let slots: Vec<_> = (0..r.workers.len())
            .filter(|&s| {
                r.mailbox.get(s).is_some()
                    && project.is_none_or(|p| r.setup.placement(s).is_some_and(|r| r.project == p))
            })
            .collect();
        for slot in slots {
            self.inspect_mail(i, slot);
        }
    }

    pub(super) fn inspect_mail(&mut self, i: usize, slot: usize) {
        let s = &self.sessions[i];
        let r = s.swarm.run.as_ref().unwrap();
        let Some(b) = r.mailbox.get(slot) else { return };
        if !matches!(r.phase, Phase::Ready { .. } | Phase::Paused { .. })
            || b.state == BatchState::Sending
            || r.worker_retired(slot)
            || r.setup
                .placement(slot)
                .is_some_and(|p| r.paused_runners.contains(&p.project))
        {
            return;
        }
        for p in self.pending.values_mut() {
            if let Pending::Swarm(req) = p {
                if req.index == i && req.id == r.id {
                    if let Step::MailRead {
                        slot: s,
                        message,
                        again,
                    } = &mut req.step
                    {
                        if *s == slot && *message == b.message {
                            *again = true;
                            return;
                        }
                    }
                }
            }
        }
        let Some(parent) = s.key().and_then(|k| r.owner(slot, &k)) else {
            return;
        };
        let w = &r.workers[slot];
        let Some(child) = w.state.key().cloned() else {
            return;
        };
        let message = b.message.clone();
        let op = Operation::InspectMail {
            child,
            parent: parent.id,
            role: w.role,
            message: message.clone(),
        };
        self.swarm_request(
            i,
            Step::MailRead {
                slot,
                message,
                again: false,
            },
            Command::Swarm(Box::new(op)),
        );
    }

    pub(super) fn finish_mail_read(
        &mut self,
        i: usize,
        slot: usize,
        message: &str,
        again: bool,
        result: Result<Reply, String>,
    ) {
        let child = self.swarm_child(i, slot);
        let r = self.sessions[i].run_mut();
        if r.mailbox
            .get(slot)
            .is_none_or(|b| b.message != message || b.attempt != r.workers[slot].attempt())
        {
            return;
        }
        let progress = match result {
            Ok(Reply::Swarm(o)) => match *o {
                Outcome::Mail(progress) => progress,
                _ => MailRead::Unknown,
            },
            _ => MailRead::Unknown,
        };
        let mut notify = Vec::new();
        let known = !matches!(progress, MailRead::Unknown);
        match progress {
            MailRead::Finished {
                succeeded,
                reply,
                answers,
            } => {
                r.mark_mail(slot, BatchState::Accepted);
                let b = r.mailbox.remove(slot).unwrap();
                match b.items {
                    Items::Questions(ids) => {
                        if let Some(book) = &mut r.notebook {
                            notify = book.finish_answers(
                                slot,
                                b.attempt,
                                &ids,
                                if succeeded { &answers } else { &[] },
                            );
                        }
                    }
                    Items::Handoff(n) => {
                        r.handoffs[n].followup = Some((
                            if succeeded {
                                MailState::Handled
                            } else {
                                MailState::NoReply
                            },
                            reply.into(),
                        ))
                    }
                }
                r.record(
                    Some(slot),
                    if succeeded {
                        "Finished follow-up mail"
                    } else {
                        "Follow-up interrupted or failed"
                    },
                );
            }
            MailRead::Accepted => r.mark_mail(slot, BatchState::Accepted),
            MailRead::Unknown => r.mark_mail(slot, BatchState::Unconfirmed),
        }
        if known {
            if let Some(c) = child {
                self.sessions[c].disconnected = false;
            }
        }
        for to in notify {
            self.send_notebook_page(i, to);
        }
        if again {
            self.inspect_mail(i, slot);
        }
        self.dispatch_swarm(i);
        self.review_settled_swarm(i);
    }
}

use super::*;
use crate::application::swarm::{Changes, Delivery, Handoff, PendingRunner, Runner};
use crate::remote::{self, native};

impl Workspace {
    pub(in crate::application::workspace) fn requeue_unsent_mail(&mut self, ids: &[u64]) {
        for id in ids {
            if let Some(Pending::Swarm(Request {
                index,
                id: run,
                step: Step::MailSent(slot, message),
                ..
            })) = self.pending.get(id)
            {
                if let Some(r) = self.sessions[*index].swarm.run.as_mut().filter(|r| {
                    &r.id == run
                        && !matches!(r.phase, Phase::Stopped { .. })
                        && r.mailbox.get(*slot).is_some_and(|b| &b.message == message)
                }) {
                    Arc::make_mut(r).unsent_mail(*slot);
                }
            }
        }
    }
    pub fn swarm_runner_source(&self, lead: usize) -> Option<String> {
        let s = self.sessions.get(lead)?;
        Some(self.native_checkout(&s.scope.project).map_or_else(
            || self.group_path(&s.scope.project).to_owned(),
            |c| c.source.project.clone(),
        ))
    }

    pub fn swarm_runners(&self, lead: usize) -> Vec<Runner> {
        let Some(source) = self.swarm_runner_source(lead) else {
            return Vec::new();
        };
        let mut pool: Vec<_> = self
            .remote
            .saved
            .checkouts
            .iter()
            .filter_map(|(id, c)| {
                if !c.opencode_runner
                    || c.source.project != source
                    || !self.can_open_vm_session(id)
                    || matches!(self.remote.connection, crate::remote::Connection::SignedOut)
                    || self
                        .remote
                        .inventory
                        .as_ref()
                        .is_some_and(|v| v.account != c.source.account)
                {
                    return None;
                }
                let m = c.machine()?;
                Some(Runner {
                    project: native::project_key(&format!("{id}/opencode")),
                    machine: m.key.clone(),
                    name: m.name.clone(),
                    repository: c.source.repository.clone(),
                    readers: 1,
                    writers: 1,
                })
            })
            .collect();
        pool.sort_by(|a, b| (&a.name, &a.project).cmp(&(&b.name, &b.project)));
        pool
    }

    pub fn provisioning_swarm_runners(&self, lead: usize) -> Vec<PendingRunner> {
        let Some(source) = self.swarm_runner_source(lead) else {
            return Vec::new();
        };
        if matches!(self.remote.connection, crate::remote::Connection::SignedOut) {
            return Vec::new();
        }
        let mut pending: Vec<_> = self
            .remote
            .saved
            .checkouts
            .iter()
            .filter_map(|(id, c)| {
                if !c.opencode_runner
                    || c.source.project != source
                    || self.can_open_vm_session(id)
                    || self
                        .remote
                        .inventory
                        .as_ref()
                        .is_some_and(|v| v.account != c.source.account)
                {
                    return None;
                }
                let job = self.remote.jobs.get(id);
                let error = match job {
                    Some(remote::Job::Failed(e)) => Some(e.clone()),
                    _ => None,
                };
                let (name, status) = match &c.phase {
                    remote::Phase::Create(_) => (
                        format!("New VM · {}", &id[..id.len().min(6)]),
                        if error.is_some() {
                            "Creation failed"
                        } else {
                            "Creating VM…"
                        }
                        .to_owned(),
                    ),
                    remote::Phase::Prepare { machine, .. } => (
                        machine.name.clone(),
                        if error.is_some() {
                            "Setup failed"
                        } else if matches!(
                            machine.state.as_str(),
                            "init" | "provisioning" | "provisioned"
                        ) {
                            "Starting VM…"
                        } else {
                            "Installing OpenCode…"
                        }
                        .to_owned(),
                    ),
                    remote::Phase::Ready { machine, .. } => {
                        (machine.name.clone(), format!("VM {}", machine.state))
                    }
                };
                Some(PendingRunner {
                    id: id.clone(),
                    name,
                    status,
                    error,
                })
            })
            .collect();
        pending.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        pending
    }

    pub fn start_remote_swarm(
        &mut self,
        i: usize,
        goal: String,
        setup: Setup,
    ) -> Result<(), String> {
        if setup.pool.is_empty() {
            return Err("Select a ready remote runner for the workers.".into());
        }
        self.start_swarm(i, goal, setup)
    }

    pub(super) fn validate_runners(&self, i: usize, setup: &Setup) -> Result<(), String> {
        if setup.pool.is_empty() {
            return Ok(());
        }
        let ready = self.swarm_runners(i);
        if setup.pool.iter().all(|r| {
            ready.iter().any(|a| {
                a.project == r.project && a.machine == r.machine && a.repository == r.repository
            })
        }) {
            Ok(())
        } else {
            Err("A selected runner is no longer ready for this project.".into())
        }
    }

    pub(super) fn verify_pool(&mut self, i: usize, base: String) {
        let r = self.sessions[i].run_mut();
        r.phase = Phase::Verifying {
            base: base.clone(),
            remaining: (0..r.setup.pool.len()).collect(),
        };
        r.record(
            None,
            "Checking published commit and worker models on every runner",
        );
        let setup = r.setup.clone();
        let run = r.id.clone();
        for (index, runner) in setup.pool.iter().enumerate() {
            self.swarm_request(
                i,
                Step::Verify(index),
                Command::Swarm(Box::new(Operation::Verify {
                    project: runner.project.clone(),
                    run: run.clone(),
                    base: base.clone(),
                    setup: setup.clone(),
                    index,
                })),
            );
        }
    }

    pub(super) fn finish_runner(&mut self, i: usize, index: usize, result: Result<Reply, String>) {
        let r = self.sessions[i].run_mut();
        let Phase::Verifying { remaining, base } = &mut r.phase else {
            return;
        };
        if !remaining.remove(&index) {
            return;
        }
        let runner = &r.setup.pool[index];
        let (reader, writer) = match result {
            Ok(Reply::Swarm(out)) => match *out {
                Outcome::Verified { reader, writer } => (reader, writer),
                _ => {
                    r.phase = Phase::Failed("Unexpected runner verification response.".into());
                    return;
                }
            },
            other => {
                r.phase = Phase::Failed(format!(
                    "{}: {}",
                    runner.name,
                    other
                        .err()
                        .unwrap_or_else(|| "Unexpected runner response.".into())
                ));
                return;
            }
        };
        for (n, w) in r.workers.iter_mut().enumerate() {
            if r.setup.placement(n) == Some(runner) {
                w.model = if w.role == Role::Explore {
                    reader.clone()
                } else {
                    writer.clone()
                };
            }
        }
        if remaining.is_empty() {
            r.phase = Phase::Ready {
                base: base.clone(),
                reader: None,
            };
            r.record(None, "All runners verified; dispatching assignments");
            self.dispatch_swarm(i);
        }
    }

    pub(in crate::application::workspace) fn disconnect_pool(&mut self, project: &str) {
        for s in &mut self.sessions {
            let Some(run) = s.swarm.run.as_mut().filter(|r| {
                !matches!(r.phase, Phase::Stopped { .. } | Phase::Failed(_))
                    && !r.retired_runners.contains(project)
                    && r.setup.pool.iter().any(|p| p.project == project)
            }) else {
                continue;
            };
            let r = Arc::make_mut(run);
            r.paused_runners.insert(project.into());
            let detached: Vec<_> = (0..r.workers.len())
                .filter(|&s| {
                    r.mailbox.get(s).is_some()
                        && r.setup.placement(s).is_some_and(|p| p.project == project)
                })
                .collect();
            for s in detached {
                r.mark_mail(s, crate::application::swarm::BatchState::Unconfirmed);
            }
            for (slot, w) in r.workers.iter_mut().enumerate() {
                if r.setup.placement(slot).is_none_or(|p| p.project != project) {
                    continue;
                }
                let awaiting_evidence =
                    w.recovery() == Some(&crate::application::swarm::Recovery::Queued);
                match &mut w.state {
                    WorkerState::Child {
                        turn: t @ Turn::Complete,
                        ..
                    } if awaiting_evidence => *t = Turn::Unconfirmed,
                    WorkerState::Preparing => w.state = WorkerState::Queued,
                    WorkerState::Child {
                        turn: t @ (Turn::Running | Turn::Assigned | Turn::Undelivered),
                        ..
                    } => *t = Turn::Unconfirmed,
                    _ => {}
                }
            }
            for h in &mut r.handoffs {
                if r.setup
                    .placement(h.to)
                    .is_some_and(|p| p.project == project)
                {
                    h.detach();
                    if r.mailbox.get(h.to).is_none()
                        && h.followup.is_none()
                        && matches!(h.delivery, Delivery::Unconfirmed | Delivery::Delivered)
                    {
                        if let Some(crate::application::swarm::Worker {
                            state:
                                WorkerState::Child {
                                    turn: t @ Turn::Complete,
                                    ..
                                },
                            ..
                        }) = r.workers.get_mut(h.to)
                        {
                            *t = Turn::Unconfirmed;
                        }
                    }
                }
            }
        }
    }

    pub(in crate::application::workspace) fn connected_pool(&mut self, i: usize, project: &str) {
        let run = self.sessions[i].swarm.run.as_ref().unwrap();
        if matches!(run.phase, Phase::Stopped { .. } | Phase::Failed(_))
            || run.retired_runners.contains(project)
        {
            return;
        }
        self.sessions[i].run_mut().paused_runners.remove(project);
        self.reconnect_swarm_on(i, Some(project));
        self.reconcile_mail(i, Some(project));
        self.lookup_legacy_handoffs(i, project);
        self.dispatch_swarm(i);
    }

    pub(super) fn review_pool(&mut self, i: usize) {
        let r = self.sessions[i].swarm.run.as_ref().unwrap();
        let Some(base) = r.base().map(str::to_owned) else {
            return;
        };
        let mut groups = std::collections::BTreeMap::new();
        for (n, w) in r
            .workers
            .iter()
            .enumerate()
            .filter(|(_, w)| w.role == Role::Write)
        {
            if let (Some(p), Some(k)) = (r.setup.placement(n), w.state.key()) {
                groups
                    .entry(p.project.clone())
                    .or_insert_with(Vec::new)
                    .push((n, k.scope.project.clone(), branch(&r.id, Some(n))));
            }
        }
        let mut gather = crate::application::swarm::PoolReview::default();
        for (project, writers) in groups {
            let req = self.swarm_request(
                i,
                Step::Review,
                Command::Swarm(Box::new(Operation::Review {
                    project: project.clone(),
                    base: base.clone(),
                    writers,
                })),
            );
            gather.pending.insert(req, project);
        }
        self.sessions[i].swarm.review = if gather.pending.is_empty() {
            Review::Loaded(Changes::default())
        } else {
            Review::Gathering(gather)
        };
    }

    pub(super) fn finish_pool_review(&mut self, i: usize, n: u64, result: Result<Reply, String>) {
        let swarm = &mut self.sessions[i].swarm;
        let Review::Gathering(gather) = &mut swarm.review else {
            return;
        };
        let Some(project) = gather.pending.remove(&n) else {
            return;
        };
        gather.completed.insert(
            project,
            result.and_then(|r| match r {
                Reply::Swarm(out) => match *out {
                    Outcome::Changes(c) => Ok(c),
                    _ => Err("Invalid runner diff".into()),
                },
                _ => Err("Invalid runner response".into()),
            }),
        );
        if !gather.pending.is_empty() {
            return;
        }
        swarm.review = gather.finish(&swarm.run.as_ref().unwrap().setup);
    }

    pub(super) fn collect_handoffs(&mut self, i: usize, slot: usize) {
        let r = self.sessions[i].run_mut();
        if r.setup.pool.is_empty() {
            return;
        }
        let deliveries: Vec<_> = r.workers[slot]
            .report
            .lines()
            .filter_map(|line| {
                let (n, text) = line.trim().strip_prefix("HANDOFF #")?.split_once(':')?;
                let to = n.parse::<usize>().ok()?.checked_sub(1)?;
                let text = text.trim();
                (to != slot && to < r.workers.len() && !text.is_empty())
                    .then_some((to, text.to_owned()))
            })
            .collect();
        for (to, text) in deliveries {
            if r.handoffs.iter().any(|h| h.from == slot && h.to == to) {
                continue;
            }
            let stopped = r.worker_retired(to) || r.workers[to].state == WorkerState::Stopped;
            r.handoffs.push(Handoff::new(
                slot,
                r.workers[slot].attempt(),
                to,
                text.into(),
                if stopped {
                    Delivery::NotDelivered
                } else {
                    Delivery::Pending
                },
            ));
            r.record(
                Some(slot),
                format!(
                    "Finding for worker #{:02} {}",
                    to + 1,
                    if stopped {
                        "not delivered: assignment stopped"
                    } else {
                        "queued"
                    }
                ),
            );
        }
    }

    pub(super) fn lookup_legacy_handoffs(&mut self, i: usize, project: &str) {
        let Some(r) = self.sessions[i].swarm.run.as_ref() else {
            return;
        };
        if r.setup.pool.is_empty() || !matches!(r.phase, Phase::Ready { .. } | Phase::Paused { .. })
        {
            return;
        }
        let mut jobs = Vec::new();
        for (n, h) in r.handoffs.iter().enumerate() {
            let Some(runner) = r.setup.placement(h.to) else {
                continue;
            };
            if r.paused_runners.contains(&runner.project)
                || r.retired_runners.contains(&runner.project)
                || project != runner.project
            {
                continue;
            }
            if h.delivery != Delivery::Unconfirmed
                || r.mailbox.get(h.to).is_some()
                || h.followup.is_some()
            {
                continue;
            }
            let WorkerState::Child { key, .. } = &r.workers[h.to].state else {
                continue;
            };
            if self.pending.values().any(|p|matches!(p,Pending::Swarm(req) if req.index==i && req.id==r.id && matches!(req.step,Step::LegacyHandoff(x) if x==n))){continue;}
            jobs.push((
                n,
                Operation::Handoff {
                    child: key.clone(),
                    parent: runner.parent(&r.id).id,
                    role: r.workers[h.to].role,
                    message: h.message(&r.id),
                    text: format!(
                        "Finding from worker #{:02} for your assignment at {}:\n{}",
                        h.from + 1,
                        r.base().unwrap_or_default(),
                        h.text
                    ),
                    lookup: true,
                },
            ));
        }
        for (n, op) in jobs {
            self.swarm_request(i, Step::LegacyHandoff(n), Command::Swarm(Box::new(op)));
        }
    }

    pub(super) fn finish_handoff(&mut self, i: usize, n: usize, result: Result<Reply, String>) {
        let r = self.sessions[i].run_mut();
        if r.handoffs.get(n).is_some_and(|h| r.worker_retired(h.to)) {
            return;
        }
        let Some(h) = r.handoffs.get_mut(n) else {
            return;
        };
        if h.delivery != Delivery::Unconfirmed {
            return;
        }
        let delivered =
            matches!(result,Ok(Reply::Swarm(out)) if matches!(*out,Outcome::Handoff(true)));
        h.delivery = if delivered {
            Delivery::Delivered
        } else {
            Delivery::Unconfirmed
        };
        let to = h.to;
        let from = h.from;
        let state = if delivered {
            "delivered"
        } else {
            "not confirmed in the destination inbox/history"
        };
        r.record(Some(from), format!("Finding for #{:02}: {state}", to + 1));
    }
}

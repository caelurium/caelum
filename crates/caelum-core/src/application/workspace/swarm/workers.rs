use super::*;
use crate::application::swarm::{FinalReport, WorkerAction};

impl Workspace {
    pub(in crate::application::workspace) fn swarm_admission_error(
        &mut self,
        child: usize,
        error: String,
    ) {
        let Some((lead, slot)) = self.swarm_lead(child) else {
            return;
        };
        let run = self.sessions[lead].run_mut();
        if matches!(
            run.workers[slot].state,
            WorkerState::Child {
                turn: Turn::Assigned,
                ..
            }
        ) {
            run.record(Some(slot), format!("Submission was not confirmed: {error}"));
            self.swarm_turn(child, Turn::Unconfirmed);
        }
    }

    pub fn swarm_input_count(&self, lead: usize) -> usize {
        if self.approvals.is_empty() && self.questions.is_empty() {
            return 0;
        }
        let Some(run) = self
            .sessions
            .get(lead)
            .and_then(|s| s.swarm.run.as_ref())
            .filter(|r| !matches!(r.phase, Phase::Stopped { .. }))
        else {
            return 0;
        };
        self.swarm_children(lead)
            .into_iter()
            .enumerate()
            .filter_map(|(slot, child)| child.filter(|_| !run.worker_retired(slot)))
            .filter(|&child| self.needs_input(&self.sessions[child]))
            .count()
    }

    pub fn swarm_children(&self, lead: usize) -> Vec<Option<usize>> {
        let Some(run) = self.sessions.get(lead).and_then(|s| s.swarm.run.as_ref()) else {
            return Vec::new();
        };
        let mut children = vec![None; run.workers.len()];
        for (i, session) in self.sessions.iter().enumerate() {
            let Some(SessionOrigin::Orchestration {
                orchestration_id,
                task_id,
            }) = &session.origin
            else {
                continue;
            };
            if orchestration_id != &run.id || session.forgotten() {
                continue;
            }
            let Ok(slot) = task_id.parse::<usize>() else {
                continue;
            };
            if run
                .workers
                .get(slot)
                .and_then(|w| w.state.key())
                .is_some_and(|key| {
                    session.remote_id.as_ref() == Some(&key.id) && session.scope == key.scope
                })
            {
                children[slot] = Some(i);
            }
        }
        children
    }
    pub fn swarm_lead(&self, child: usize) -> Option<(usize, usize)> {
        let s = self.sessions.get(child)?;
        let SessionOrigin::Orchestration {
            orchestration_id,
            task_id,
        } = s.origin.as_ref()?
        else {
            return None;
        };
        let slot: usize = task_id.parse().ok()?;
        let key = s.key()?;
        self.sessions
            .iter()
            .position(|s| {
                !s.forgotten()
                    && s.swarm.run.as_ref().is_some_and(|r| {
                        r.id == *orchestration_id
                            && r.workers.get(slot).and_then(|w| w.state.key()) == Some(&key)
                    })
            })
            .map(|i| (i, slot))
    }

    pub fn swarm_child(&self, lead: usize, slot: usize) -> Option<usize> {
        let r = self.sessions.get(lead)?.swarm.run.as_ref()?;
        let key = r.workers.get(slot)?.state.key()?;
        self.sessions.iter().position(|s| {
            !s.forgotten() && s.scope == key.scope && s.remote_id.as_ref() == Some(&key.id)
        })
    }

    pub(in crate::application) fn swarm_turn(&mut self, child: usize, turn: Turn) {
        let s = &self.sessions[child];
        let Some((lead, slot)) = self.swarm_lead(child) else {
            return;
        };
        let attempt = self.sessions[lead].swarm.run.as_ref().unwrap().workers[slot].attempt();
        let report = (turn == Turn::Complete)
            .then(|| {
                s.conversation
                    .final_opencode_text()
                    .map(|parts| FinalReport::read_parts(slot, attempt, parts))
            })
            .flatten();
        self.apply_worker_turn(child, turn, report);
    }

    fn apply_worker_turn(&mut self, child: usize, turn: Turn, report: Option<FinalReport>) {
        let Some((lead, slot)) = self.swarm_lead(child) else {
            return;
        };
        let run = self.sessions[lead].run_mut();
        let stopped = matches!(run.phase, Phase::Stopped { .. } | Phase::Failed(_));
        if run.mailbox.get(slot).is_some() {
            if !stopped && matches!(turn, Turn::Complete | Turn::Interrupted | Turn::Failed(_)) {
                self.inspect_mail(lead, slot);
            }
            return;
        }
        if run.workers[slot].assignment_complete()
            && (run.workers[slot].task.is_some()
                || run
                    .handoffs
                    .iter()
                    .any(|h| h.to == slot && h.followup.is_some()))
        {
            if !stopped
                && run.mail_waiting(slot)
                && matches!(turn, Turn::Complete | Turn::Interrupted | Turn::Failed(_))
            {
                self.dispatch_swarm(lead);
            }
            return;
        }
        if run.worker_retired(slot)
            || stopped
                && (run.workers[slot].state.settled()
                    || !matches!(turn, Turn::Complete | Turn::Interrupted | Turn::Failed(_)))
        {
            return;
        }
        let w = &mut run.workers[slot];
        let mut evidence_changed = false;
        let WorkerState::Child { turn: previous, .. } = &w.state else {
            return;
        };
        // Moving a fresh child into its worktree also emits an execution success.
        if *previous == Turn::Assigned && turn == Turn::Complete && report.is_none() {
            return;
        }
        let previous = previous.clone();
        if let Some(report) = report.filter(|_| turn == Turn::Complete) {
            if !stopped && w.task.is_some() && report.obsolete() {
                return;
            }
            if !stopped {
                evidence_changed = w.observe_receipt(&report);
            }
            w.report = report.excerpt;
        }
        if previous == turn && !evidence_changed && !w.missing_receipt() {
            return;
        }
        if let WorkerState::Child { turn: t, .. } = &mut w.state {
            *t = turn.clone();
        }
        run.record(
            Some(slot),
            match turn {
                Turn::Assigned => "Assignment sent".into(),
                Turn::Undelivered => "The assignment was not delivered; ready to retry".into(),
                Turn::Running => "Started working".into(),
                Turn::Complete => run.workers[slot]
                    .evidence_blocker()
                    .unwrap_or("Completed assignment")
                    .into(),
                Turn::Failed(ref e) => e.clone(),
                Turn::Interrupted => "Stopped".into(),
                Turn::Unconfirmed => "Awaiting reconnection".into(),
            },
        );
        if stopped {
            return;
        }
        if turn == Turn::Running {
            self.send_notebook_page(lead, slot);
        }
        if turn == Turn::Complete {
            self.sessions[lead].run_mut().queue_evidence(slot);
            self.sessions[lead]
                .run_mut()
                .queue_undelivered_questions(slot);
            self.collect_handoffs(lead, slot);
        }
        if matches!(
            turn,
            Turn::Complete | Turn::Failed(_) | Turn::Interrupted | Turn::Undelivered
        ) {
            self.dispatch_swarm(lead);
            self.review_settled_swarm(lead);
        }
    }

    pub fn reconnect_swarm(&mut self, lead: usize) {
        self.reconnect_swarm_on(lead, None);
        if self
            .sessions
            .get(lead)
            .is_some_and(|s| s.swarm.run.is_some())
        {
            self.request_group_report(lead);
            self.review_settled_swarm(lead);
        }
        let projects: Vec<_> = self
            .sessions
            .get(lead)
            .and_then(|s| s.swarm.run.as_ref())
            .into_iter()
            .flat_map(|r| r.setup.pool.iter().map(|p| p.project.clone()))
            .collect();
        for project in projects {
            self.lookup_legacy_handoffs(lead, &project);
        }
        self.reconcile_mail(lead, None);
    }

    pub(super) fn reconnect_swarm_on(&mut self, lead: usize, project: Option<&str>) {
        let Some(owner) = self.sessions.get(lead).and_then(Session::key) else {
            return;
        };
        let Some(run) = self.sessions.get(lead).and_then(|s| s.swarm.run.as_ref()) else {
            return;
        };
        if matches!(run.phase, Phase::Failed(_) | Phase::Stopped { .. }) {
            return;
        }
        let reconnect: Vec<_> = run
            .workers
            .iter()
            .enumerate()
            .filter_map(|(slot, w)| {
                let WorkerState::Child { key, turn } = &w.state else {
                    return None;
                };
                if run.mailbox.get(slot).is_some()
                    || (*turn != Turn::Unconfirmed
                        && !(w.assignment_complete()
                            && self
                                .swarm_child(lead, slot)
                                .is_some_and(|c| self.sessions[c].disconnected)))
                {
                    return None;
                }
                let attempt = w.attempt();
                if project.is_some_and(|p| run.setup.placement(slot).is_none_or(|r| r.project != p))
                    || self.pending.values().any(|p| {
                        matches!(p, Pending::Swarm(r) if r.index == lead && r.id == run.id
                        && matches!(r.step, Step::Reconnect(n, a) if n == slot && a == attempt))
                    })
                {
                    return None;
                }
                Some((
                    slot,
                    attempt,
                    Operation::Reconnect {
                        lead: run.owner(slot, &owner)?,
                        child: key.clone(),
                        role: w.role,
                        slot,
                        attempt,
                    },
                ))
            })
            .collect();
        for (slot, attempt, op) in reconnect {
            self.swarm_request(
                lead,
                Step::Reconnect(slot, attempt),
                Command::Swarm(Box::new(op)),
            );
        }
    }

    pub(super) fn finish_swarm_reconnect(
        &mut self,
        i: usize,
        slot: usize,
        result: Result<Reply, String>,
    ) {
        let Some(c) = self.swarm_child(i, slot) else {
            return;
        };
        let r = self.sessions[i].swarm.run.as_ref().unwrap();
        let available = r.workers[slot].assignment_complete() && self.sessions[c].disconnected;
        if !available
            && !matches!(
                r.workers[slot].state,
                WorkerState::Child {
                    turn: Turn::Unconfirmed,
                    ..
                }
            )
        {
            return;
        }
        match result {
            Ok(Reply::Swarm(out)) => {
                if let Outcome::Reconnected { key, turn, report } = *out {
                    if self.sessions[c].key().as_ref() != Some(&key) {
                        return;
                    }
                    self.sessions[c].disconnected = false;
                    if turn == Turn::Undelivered && !self.sessions[c].loading() {
                        self.sessions[c].history = Default::default();
                    }
                    self.sessions[c]
                        .conversation
                        .set_working(turn == Turn::Running);
                    if available {
                        self.dispatch_swarm(i);
                        return;
                    }
                    self.apply_worker_turn(c, turn, report);
                    if self.sessions[i].swarm.run.as_ref().unwrap().workers[slot].retryable()
                        && !self.sessions[c].loaded()
                        && !self.sessions[c].loading()
                    {
                        self.refresh(c);
                    }
                }
            }
            Err(e) => self.sessions[i]
                .run_mut()
                .record(Some(slot), format!("Could not reconnect: {e}")),
            _ => {}
        }
    }

    pub fn set_swarm_concurrency(&mut self, i: usize, concurrency: usize) {
        let Some(run) = self.sessions.get_mut(i).and_then(|s| s.swarm.run.as_mut()) else {
            return;
        };
        let next = concurrency.clamp(1, crate::application::swarm::MAX_WORKERS);
        if run.setup.concurrency == next {
            return;
        }
        let run = Arc::make_mut(run);
        run.setup.concurrency = next;
        run.record(None, format!("Set concurrency limit to {next}"));
        self.dispatch_swarm(i);
    }

    pub fn pause_swarm(&mut self, i: usize) {
        let Some(run) = self.sessions.get_mut(i).and_then(|s| s.swarm.run.as_mut()) else {
            return;
        };
        let run = Arc::make_mut(run);
        let Phase::Ready { base, reader } = &run.phase else {
            return;
        };
        run.phase = Phase::Paused {
            base: base.clone(),
            reader: reader.clone(),
        };
        run.record(None, "Paused scheduling of queued assignments");
    }

    pub fn resume_swarm(&mut self, i: usize) {
        let Some(run) = self.sessions.get_mut(i).and_then(|s| s.swarm.run.as_mut()) else {
            return;
        };
        let run = Arc::make_mut(run);
        let Phase::Paused { base, reader } = &run.phase else {
            return;
        };
        run.phase = Phase::Ready {
            base: base.clone(),
            reader: reader.clone(),
        };
        run.record(None, "Resumed queued assignments");
        self.dispatch_swarm(i);
    }

    pub fn retry_swarm_worker(&mut self, lead: usize, slot: usize) -> bool {
        match self.swarm_worker_action(lead, slot) {
            Some(WorkerAction::Recover) => {
                self.sessions[lead].run_mut().queue_evidence(slot);
                self.dispatch_swarm(lead);
                return true;
            }
            Some(WorkerAction::Retry) => {}
            _ => return false,
        }
        let Some(run) = self.sessions.get(lead).and_then(|s| s.swarm.run.as_ref()) else {
            return false;
        };
        let Some(w) = run.workers.get(slot) else {
            return false;
        };
        match &w.state {
            WorkerState::Failed(_) => {
                let r = self.sessions[lead].run_mut();
                if let Some(book) = r
                    .notebook
                    .as_mut()
                    .filter(|_| r.workers[slot].role == Role::Explore)
                {
                    book.retry(slot, false);
                }
                r.workers[slot].state = WorkerState::Queued;
                r.record(Some(slot), "Retrying worker setup");
                self.dispatch_swarm(lead);
                true
            }
            WorkerState::Child {
                turn:
                    turn @ (Turn::Failed(_) | Turn::Interrupted | Turn::Undelivered | Turn::Complete),
                ..
            } => {
                let Some(i) = self.swarm_child(lead, slot) else {
                    return false;
                };
                let attempt = if w.task.is_some() && *turn != Turn::Undelivered {
                    let Some(next) = w.attempt().checked_add(1) else {
                        return false;
                    };
                    next
                } else {
                    w.attempt()
                };
                let prompt = run.assignment_for(slot, attempt);
                let sent = if w.task.is_some() || *turn == Turn::Undelivered {
                    self.assign_swarm_worker(i, prompt, w.role, attempt)
                } else {
                    self.send_raw(i, prompt.text)
                };
                if !sent {
                    return false;
                }
                let run = self.sessions[lead].run_mut();
                let w = &mut run.workers[slot];
                if w.role == Role::Explore {
                    if let Some(book) = &mut run.notebook {
                        book.retry(slot, w.attempt() != attempt);
                        book.seed(slot);
                    }
                }
                if let Some(task) = &mut w.task {
                    task.retry(attempt);
                    w.report.clear();
                }
                self.swarm_turn(i, Turn::Assigned);
                true
            }
            _ => false,
        }
    }

    pub(in crate::application::workspace) fn observe_swarm_model(
        &mut self,
        child: usize,
        model: Model,
    ) {
        if let Some((lead, slot)) = self.swarm_lead(child) {
            if self.sessions[lead].swarm.run.as_ref().unwrap().workers[slot].model != model {
                self.sessions[lead].run_mut().workers[slot].model = model;
            }
        }
    }

    pub(super) fn discard_unscheduled_swarm_work(&mut self, lead: usize) {
        let id = &self.sessions[lead].swarm.run.as_ref().unwrap().id;
        let setup: std::collections::HashSet<_> = self
            .pending
            .iter()
            .filter_map(|(&n, req)| {
                matches!(req, Pending::Swarm(r) if r.index == lead && &r.id == id
                && !matches!(r.step, Step::Review))
                .then_some(n)
            })
            .collect();
        let children: std::collections::HashSet<_> = self.sessions[lead]
            .swarm
            .run
            .as_ref()
            .unwrap()
            .workers
            .iter()
            .filter_map(|w| w.state.key().cloned())
            .collect();
        let mut removed = Vec::new();
        let mut keep = |(n, cmd): &(u64, Command)| {
            if setup.contains(n)
                || matches!(cmd, Command::SwarmAssignment(key, ..) if children.contains(key))
            {
                removed.push(*n);
                false
            } else {
                true
            }
        };
        self.outgoing.retain(&mut keep);
        self.ready_outgoing.retain(&mut keep);
        self.durable_outgoing.retain(&mut keep);
        self.persistence.retain_saving_commands(keep);
        for n in removed {
            self.remote.native_requests.remove(&n);
            if let Some(Pending::Send(i)) = self.pending.remove(&n) {
                self.sessions[i].discard_swarm_assignment(n);
                self.swarm_turn(i, Turn::Interrupted);
            }
        }
    }

    pub fn send_swarm_findings(&mut self, lead: usize) -> bool {
        let Some(s) = self.sessions.get(lead) else {
            return false;
        };
        let Some(r) = &s.swarm.run else { return false };
        if s.scope.provider != Provider::OpenCode
            || !s.can_send()
            || r.workers.is_empty()
            || !s.queue.is_empty()
            || !s.inbox.items.is_empty()
        {
            return false;
        }
        let mut text = format!("Summarize the swarm findings for this goal: {}\nIdentify remaining work and conflicts. Worker reports:\n", r.goal);
        for (n, w) in r.workers.iter().enumerate() {
            let status = match &w.state {
                WorkerState::Child {
                    turn: Turn::Complete,
                    ..
                } => w.evidence_blocker().unwrap_or("completed"),
                WorkerState::Child {
                    turn: Turn::Failed(e),
                    ..
                }
                | WorkerState::Failed(e) => e,
                WorkerState::Child {
                    turn: Turn::Undelivered,
                    ..
                } => "not delivered",
                WorkerState::Child {
                    turn: Turn::Interrupted,
                    ..
                }
                | WorkerState::Stopped => "stopped",
                _ => "pending or unconfirmed",
            };
            text.push_str(&format!("\n{}. {} ({status})", n + 1, w.title));
            if w.role == Role::Write {
                text.push_str(&format!(" · branch {}", branch(&r.id, Some(n))));
            }
            if !w.report.is_empty() {
                text.push_str(&format!("\n{}", w.report));
            }
        }
        self.send_raw(lead, text)
    }
}

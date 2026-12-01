use super::*;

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
        self.swarm_children(lead)
            .into_iter()
            .flatten()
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
        let Some((lead, slot)) = self.swarm_lead(child) else {
            return;
        };
        let s = &self.sessions[child];
        let report = (turn == Turn::Complete)
            .then(|| {
                s.conversation
                    .entries
                    .iter()
                    .rev()
                    .find(|e| {
                        e.kind() == crate::application::EntryKind::Assistant
                            && !e.text.trim().is_empty()
                    })
                    .map(|e| e.text.chars().take(1600).collect::<String>())
            })
            .flatten();
        let run = self.sessions[lead].run_mut();
        let w = &mut run.workers[slot];
        let WorkerState::Child { turn: previous, .. } = &mut w.state else {
            return;
        };
        // Moving a fresh child into its worktree also emits an execution success.
        if *previous == Turn::Assigned && turn == Turn::Complete && report.is_none() {
            return;
        }
        if let Some(report) = report {
            w.report = report;
        }
        if *previous == turn {
            return;
        }
        *previous = turn.clone();
        run.record(
            Some(slot),
            match turn {
                Turn::Assigned => "Assignment sent".into(),
                Turn::Undelivered => "The assignment was not delivered; ready to retry".into(),
                Turn::Running => "Started working".into(),
                Turn::Complete => "Completed assignment".into(),
                Turn::Failed(ref e) => e.clone(),
                Turn::Interrupted => "Stopped".into(),
                Turn::Unconfirmed => "Awaiting reconnection".into(),
            },
        );
        if turn == Turn::Complete {
            self.collect_handoffs(lead, slot);
        }
        self.route_handoffs(lead, None);
        if matches!(
            turn,
            Turn::Complete | Turn::Failed(_) | Turn::Interrupted | Turn::Undelivered
        ) {
            self.dispatch_swarm(lead);
            if self.sessions[lead].swarm.run.as_ref().is_some_and(|run| {
                !run.active()
                    && run.writer_confirmation.is_none()
                    && run
                        .workers
                        .iter()
                        .any(|w| w.role == Role::Write && !w.report.trim().is_empty())
            }) {
                self.request_stage_confirmation(lead, Role::Write);
            }
        }
    }

    pub fn reconnect_swarm(&mut self, lead: usize) {
        self.reconnect_swarm_on(lead, None);
        let projects: Vec<_> = self
            .sessions
            .get(lead)
            .and_then(|s| s.swarm.run.as_ref())
            .into_iter()
            .flat_map(|r| r.setup.pool.iter().map(|p| p.project.clone()))
            .collect();
        for project in projects {
            self.route_handoffs(lead, Some(&project));
        }
    }

    pub(super) fn reconnect_swarm_on(&mut self, lead: usize, project: Option<&str>) {
        let Some(owner) = self.sessions.get(lead).and_then(Session::key) else {
            return;
        };
        let Some(run) = self.sessions.get(lead).and_then(|s| s.swarm.run.as_ref()) else {
            return;
        };
        if matches!(run.phase, Phase::Failed(_)) {
            return;
        }
        let reconnect: Vec<_> = run
            .workers
            .iter()
            .enumerate()
            .filter(|(n,_)|project.is_none_or(|p|run.setup.placement(*n).is_some_and(|r|r.project==p)))
            .filter(|(_, w)| {
                matches!(
                    w.state,
                    WorkerState::Child {
                        turn: Turn::Unconfirmed,
                        ..
                    }
                )
            })
            .filter(|(n,_)|!self.pending.values().any(|p|matches!(p, Pending::Swarm(Request{index,step:Step::Reconnect(slot),..}) if *index==lead && slot==n)))
            .filter_map(|(n,w)|Some((n,w.state.key()?.clone(),w.role)))
            .collect();
        for (slot, child, role) in reconnect {
            let Some(parent) = self.sessions[lead]
                .swarm
                .run
                .as_ref()
                .unwrap()
                .owner(slot, &owner)
            else {
                continue;
            };
            self.swarm_request(
                lead,
                Step::Reconnect(slot),
                Command::Swarm(Box::new(Operation::Reconnect {
                    lead: parent,
                    child,
                    role,
                })),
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
        if !matches!(
            r.workers[slot].state,
            WorkerState::Child {
                turn: Turn::Unconfirmed,
                ..
            }
        ) {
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
                    self.swarm_turn(c, turn);
                    if !report.is_empty() {
                        self.sessions[i].run_mut().workers[slot].report = report;
                        self.collect_handoffs(i, slot);
                        self.route_handoffs(i, None);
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
        let Some(run) = self.sessions.get(lead).and_then(|s| s.swarm.run.as_ref()) else {
            return false;
        };
        if !matches!(run.phase, Phase::Ready { .. }) {
            return false;
        }
        let Some(w) = run.workers.get(slot) else {
            return false;
        };
        match &w.state {
            WorkerState::Failed(_) => {
                let r = self.sessions[lead].run_mut();
                r.workers[slot].state = WorkerState::Queued;
                r.record(Some(slot), "Retrying worker setup");
                self.dispatch_swarm(lead);
                true
            }
            WorkerState::Child {
                turn: turn @ (Turn::Failed(_) | Turn::Interrupted | Turn::Undelivered),
                ..
            } => {
                let Some(i) = self.swarm_child(lead, slot) else {
                    return false;
                };
                let s = &self.sessions[i];
                if !s.queue.is_empty() || !s.inbox.items.is_empty() || self.needs_input(s) {
                    return false;
                }
                let prompt = run.assignment(slot);
                let sent = if *turn == Turn::Undelivered {
                    self.assign_swarm_worker(i, prompt, w.role)
                } else {
                    self.send_raw(i, prompt)
                };
                if !sent {
                    return false;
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

    pub fn stop_swarm(&mut self, i: usize) {
        if !self.sessions.get(i).is_some_and(Session::swarm_active) {
            return;
        }
        let run = self.sessions[i].run_mut();
        run.phase = Phase::Stopped {
            base: run.base().map(str::to_owned),
        };
        for w in &mut run.workers {
            if matches!(w.state, WorkerState::Queued | WorkerState::Preparing) {
                w.state = WorkerState::Stopped;
            }
        }
        run.record(
            None,
            "Stopped scheduling and requested interruption of active workers",
        );
        self.discard_unscheduled_swarm_work(i);
        let children = self.swarm_children(i);
        for child in children.into_iter().flatten() {
            if self.sessions[child].working() {
                self.cancel(child);
            } else if let Some(key) = self.sessions[child].key() {
                let slot = self.swarm_lead(child).map(|(_, n)| n);
                if slot.is_some_and(|n| {
                    !self.sessions[i].swarm.run.as_ref().unwrap().workers[n]
                        .state
                        .settled()
                }) {
                    self.stop_provider(child, key);
                }
            }
        }
    }

    fn discard_unscheduled_swarm_work(&mut self, lead: usize) {
        let id = &self.sessions[lead].swarm.run.as_ref().unwrap().id;
        let setup: std::collections::HashSet<_> = self
            .pending
            .iter()
            .filter_map(|(&n, req)| {
                matches!(req, Pending::Swarm(r) if r.index == lead && &r.id == id
                && matches!(r.step, Step::Lead | Step::Plan | Step::Confirm(_) | Step::Verify(_) | Step::Handoff(_,false) | Step::Worker(_)))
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
                } => "completed",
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

use super::{Phase, Run, Turn, WorkerState};

impl Run {
    pub fn worker_retired(&self, slot: usize) -> bool {
        !self.retired_runners.is_empty()
            && self
                .setup
                .placement(slot)
                .is_some_and(|r| self.retired_runners.contains(&r.project))
    }

    pub(crate) fn retire_runner(&mut self, project: &str) {
        self.paused_runners.remove(project);
        self.retired_runners.insert(project.into());
        for slot in 0..self.workers.len() {
            if self.worker_retired(slot) {
                self.abandon_mail(slot);
            }
        }
        let assigned = |slot| {
            self.setup
                .placement(slot)
                .is_some_and(|r| r.project == project)
        };
        for (slot, w) in self.workers.iter_mut().enumerate() {
            if assigned(slot) {
                w.interrupt_recovery("Runner unavailable during evidence recovery.");
            }
            if assigned(slot) && !w.state.settled() {
                match &mut w.state {
                    WorkerState::Child { turn, .. } => *turn = Turn::Interrupted,
                    state => *state = WorkerState::Stopped,
                }
            }
        }
        while let Some((slot, upstream)) = self
            .workers
            .iter()
            .enumerate()
            .filter(|(_, w)| w.state == WorkerState::Queued)
            .find_map(|(slot, _)| {
                self.waiting_on(slot)
                    .find(|&n| {
                        self.worker_retired(n) || self.workers[n].state == WorkerState::Stopped
                    })
                    .map(|n| (slot, n))
            })
        {
            self.workers[slot].state = WorkerState::Stopped;
            self.record(
                Some(slot),
                format!(
                    "Stopped: prerequisite #{} lost its runner before providing evidence",
                    upstream + 1
                ),
            );
        }
        for h in &mut self.handoffs {
            if self
                .setup
                .placement(h.to)
                .is_some_and(|r| r.project == project)
                || self
                    .workers
                    .get(h.to)
                    .is_some_and(|w| w.state == WorkerState::Stopped)
            {
                h.stop();
            }
        }
    }

    pub(crate) fn stop_scheduling(&mut self) {
        self.phase = Phase::Stopped {
            base: self.base().map(str::to_owned),
        };
        self.paused_runners.clear();
        for slot in 0..self.workers.len() {
            self.abandon_mail(slot);
        }
        if let Some(book) = &mut self.notebook {
            book.stop_offers();
        }
        for w in &mut self.workers {
            w.interrupt_recovery("Swarm stopped during evidence recovery.");
            if !w.state.settled() {
                match &mut w.state {
                    WorkerState::Child { turn, .. } => *turn = Turn::Unconfirmed,
                    state => *state = WorkerState::Stopped,
                }
            }
        }
        for h in &mut self.handoffs {
            h.stop();
        }
    }
}

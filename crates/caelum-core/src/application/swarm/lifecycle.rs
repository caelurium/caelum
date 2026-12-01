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
        let assigned = |slot| {
            self.setup
                .placement(slot)
                .is_some_and(|r| r.project == project)
        };
        for (slot, w) in self.workers.iter_mut().enumerate() {
            if assigned(slot) && !w.state.settled() {
                match &mut w.state {
                    WorkerState::Child { turn, .. } => *turn = Turn::Interrupted,
                    state => *state = WorkerState::Stopped,
                }
            }
        }
        for h in self.handoffs.iter_mut().filter(|h| assigned(h.to)) {
            h.stop();
        }
    }

    pub(crate) fn stop_scheduling(&mut self) {
        self.phase = Phase::Stopped {
            base: self.base().map(str::to_owned),
        };
        self.paused_runners.clear();
        for w in &mut self.workers {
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

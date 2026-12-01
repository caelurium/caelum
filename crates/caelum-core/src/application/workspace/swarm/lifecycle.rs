use super::*;
use crate::remote::{native::checkout_id, Inventory, MachineId};

impl Workspace {
    fn swarm_host_unavailable(&self, project: &str, expected: Option<&MachineId>) -> bool {
        checkout_id(project).is_some_and(|id| {
            self.remote
                .saved
                .checkouts
                .get(id)
                .and_then(|c| c.machine())
                .is_none_or(|m| expected.is_some_and(|key| key != &m.key) || m.unavailable())
        })
    }

    pub(in crate::application::workspace) fn reconcile_swarm_hosts(&mut self) {
        for i in 0..self.sessions.len() {
            let session = &self.sessions[i];
            let Some(run) = session
                .swarm
                .run
                .as_ref()
                .filter(|r| !session.forgotten() && r.active())
            else {
                continue;
            };
            let lead_lost = self.swarm_host_unavailable(&session.scope.project, None);
            let lost: Vec<_> = run
                .setup
                .pool
                .iter()
                .filter(|r| {
                    !run.retired_runners.contains(&r.project)
                        && self.swarm_host_unavailable(&r.project, Some(&r.machine))
                })
                .map(|r| (r.project.clone(), r.name.clone()))
                .collect();
            if !lead_lost && lost.is_empty() {
                continue;
            }
            let run = self.sessions[i].run_mut();
            for (project, name) in lost {
                run.retire_runner(&project);
                run.record(
                    None,
                    format!("Runner {name} is no longer available; stopped its assignments"),
                );
            }
            if lead_lost {
                self.end_swarm(i, "Swarm stopped: the lead VM is no longer available");
            } else if run.retired_runners.len() == run.setup.pool.len() {
                self.end_swarm(i, "Swarm stopped: no runner VMs remain available");
            } else if matches!(run.phase, Phase::Planning | Phase::Verifying { .. }) {
                self.end_swarm(i, "Swarm stopped: the runner pool changed before dispatch");
            } else if !run.active() {
                self.end_swarm(
                    i,
                    "Swarm stopped: no remaining assignments on available VMs",
                );
            } else {
                self.dispatch_swarm(i);
            }
        }
    }

    pub(in crate::application::workspace) fn active_swarm_hosts(
        &self,
    ) -> std::collections::BTreeSet<&str> {
        self.sessions
            .iter()
            .filter(|s| !s.forgotten() && s.swarm_active())
            .flat_map(|s| {
                let run = s.swarm.run.as_ref().unwrap();
                std::iter::once(s.scope.project.as_str()).chain(
                    run.setup
                        .pool
                        .iter()
                        .filter(|r| !run.retired_runners.contains(&r.project))
                        .map(|r| r.project.as_str()),
                )
            })
            .filter_map(checkout_id)
            .collect()
    }

    pub(in crate::application::workspace) fn verify_swarm_inventory(
        &mut self,
        inventory: &Inventory,
    ) {
        // A listing can predate provisioning or a resume. Check the exact machine before retiring work.
        let suspect: Vec<String> = self
            .active_swarm_hosts()
            .into_iter()
            .filter(|id| {
                self.remote
                    .saved
                    .checkouts
                    .get(*id)
                    .and_then(|c| c.machine())
                    .is_some_and(|m| {
                        m.key.account == inventory.account
                            && !m.unavailable()
                            && inventory
                                .machines
                                .iter()
                                .find(|other| other.key == m.key)
                                .is_none_or(|other| other.unavailable())
                    })
            })
            .map(str::to_owned)
            .collect();
        for id in suspect {
            self.check_runner_status(&id);
        }
    }

    pub fn reopen_swarm(&mut self, lead: usize) {
        let Some(run) = self.sessions.get(lead).and_then(|s| s.swarm.run.as_ref()) else {
            return;
        };
        if run.active() {
            let disconnected: Vec<_> = run
                .paused_runners
                .iter()
                .filter_map(|p| checkout_id(p).map(str::to_owned))
                .collect();
            for id in disconnected {
                self.check_runner_status(&id);
            }
        }
        self.reconnect_swarm(lead);
    }

    pub fn stop_swarm(&mut self, i: usize) {
        if self.sessions.get(i).is_some_and(Session::swarm_active) {
            self.end_swarm(
                i,
                "Stopped scheduling and requested interruption of reachable workers",
            );
        }
    }

    fn end_swarm(&mut self, i: usize, reason: &str) {
        let run = self.sessions[i].run_mut();
        let mail: Vec<_> = (0..run.workers.len())
            .filter(|&slot| run.mailbox.get(slot).is_some())
            .collect();
        run.stop_scheduling();
        run.record(None, reason);
        if run.group_needs_report() {
            self.publish_group_report(i, None);
        }
        self.discard_unscheduled_swarm_work(i);
        for (slot, child) in self.swarm_children(i).into_iter().enumerate() {
            let Some(child) = child else { continue };
            let s = &self.sessions[child];
            let run = self.sessions[i].swarm.run.as_ref().unwrap();
            if run.worker_retired(slot)
                || s.disconnected
                || self.swarm_host_unavailable(&s.scope.project, None)
            {
                continue;
            }
            if s.working() {
                self.cancel(child);
            } else if mail.contains(&slot) || !run.workers[slot].state.settled() {
                if let Some(key) = s.key() {
                    self.stop_provider(child, key);
                }
            }
        }
    }

    /// An offline VM cannot delete provider history. A settled swarm can still be removed locally.
    pub fn can_remove_offline_swarm(&self, i: usize) -> bool {
        self.sessions.get(i).is_some_and(|s| {
            s.swarm.run.is_some()
                && !s.swarm_active()
                && !s.forgotten()
                && !s.archiving()
                && !s.deleting()
                && !s.control_busy()
                && !s.submitting()
                && checkout_id(&s.scope.project).is_some()
                && (self.swarm_host_unavailable(&s.scope.project, None) || s.disconnected)
        })
    }

    pub fn remove_offline_swarm(&mut self, i: usize) -> bool {
        if !self.can_remove_offline_swarm(i) {
            return false;
        }
        if self.selected == Some(i) {
            self.leave_conversation();
            self.active_project = None;
        }
        self.forget_deleted_session(i);
        true
    }
}

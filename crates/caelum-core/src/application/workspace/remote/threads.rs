use super::Workspace;
use crate::remote::VmProvider;
use crate::remote::{Job, Machine, Phase, Thread, Turn};

impl Workspace {
    pub fn can_switch_vm_thread(&self, id: &str) -> bool {
        !self.personal_checkout(id)
            && self.remote.saved.checkouts.get(id).is_some_and(|c| {
                c.thread.turn() == &Turn::Idle
                    && !matches!(
                        c.phase,
                        Phase::Create(_)
                            | Phase::Prepare {
                                new_branch: Some(_),
                                ..
                            }
                    )
            })
            && !matches!(
                self.remote.jobs.get(id),
                Some(Job::Busy(_) | Job::Wait(_) | Job::Deleting(_))
            )
            && !matches!(self.remote.feeds.get(id), Some(Job::Busy(_) | Job::Wait(_)))
            && !matches!(self.remote.lifetimes.get(id), Some(Job::Busy(_)))
            && !self.remote.interrupts.contains_key(id)
            && !self.publishing(id)
    }

    pub fn can_start_vm_session(&self, id: &str) -> bool {
        !self.personal_checkout(id)
            && self.can_switch_vm_thread(id)
            && matches!(self.remote.saved.checkouts[id].phase, Phase::Ready { .. })
    }

    pub fn reopen_machine_blocker(&self, machine: &Machine) -> Option<&'static str> {
        let Some(crate::remote::Picker::Ready(source)) = &self.remote.picker else {
            return Some("Choose a project first.");
        };
        if machine.key.account != source.account {
            return Some("This VM belongs to another Boat account.");
        }
        let (id, c) = self.registered_checkout(&machine.key)?;
        if !c.source.repository.eq_ignore_ascii_case(&source.repository) {
            Some("This VM has a different repository.")
        } else if matches!(self.remote.jobs.get(id), Some(Job::Deleting(_))) {
            Some("This VM is being deleted.")
        } else {
            None
        }
    }

    pub fn vm_session_machine_blocker(&self, machine: &Machine) -> Option<&'static str> {
        self.reopen_machine_blocker(machine).or_else(|| {
            let (_, checkout) = self.registered_checkout(&machine.key)?;
            (!matches!(checkout.phase, Phase::Ready { .. }))
                .then_some("Prepare or resume this VM before starting a session.")
        })
    }

    /// Opening a blank editor never submits a prompt or changes the VM branch.
    pub fn new_vm_session(&mut self, id: &str, provider: VmProvider) -> bool {
        if self.personal_checkout(id)
            || !VmProvider::CHOICES.contains(&provider)
            || !self.can_start_vm_session(id)
        {
            return false;
        }
        let c = self.remote.saved.checkouts.get_mut(id).unwrap();
        if c.thread.is_blank() {
            c.thread.provider = provider;
            if provider == VmProvider::Pi && c.thread.local_id.is_none() {
                c.thread.local_id = Some(uuid::Uuid::new_v4().to_string());
            }
            if c.thread.last_activity.is_none() {
                c.thread.record_activity();
            }
        } else {
            let mut thread = Thread::default();
            thread.local_id = Some(uuid::Uuid::new_v4().to_string());
            thread.provider = provider;
            c.open_thread(thread);
        }
        self.remote.feeds.remove(id);
        if self.remote.saved.selected.as_deref() != Some(id) {
            self.select_remote(id);
        } else if matches!(self.remote.jobs.get(id), Some(Job::Failed(_))) {
            self.refresh_remote(id);
        }
        true
    }

    /// The next Send uses this harness in the same Boat conversation.
    pub fn set_vm_provider(&mut self, id: &str, owner: &str, provider: VmProvider) -> bool {
        if self.personal_checkout(id)
            || !VmProvider::CHOICES.contains(&provider)
            || self.remote.saved.selected.as_deref() != Some(id)
            || !self.can_switch_vm_thread(id)
        {
            return false;
        }
        let thread = &mut self.remote.saved.checkouts.get_mut(id).unwrap().thread;
        if thread.editor_key(id) != owner || thread.provider == provider {
            return false;
        }
        thread.provider = provider;
        thread.model = None;
        thread.effort = None;
        self.remote.feeds.remove(id);
        true
    }

    pub fn switch_vm_thread(&mut self, id: &str, thread: &str) -> bool {
        if self.personal_checkout(id)
            || self.remote.saved.selected.as_deref() != Some(id)
            || !self.activate_vm_thread(id, thread)
        {
            return false;
        }
        if matches!(self.remote.jobs.get(id), Some(Job::Failed(_))) {
            self.refresh_remote(id);
        }
        true
    }

    pub(super) fn activate_vm_thread(&mut self, id: &str, thread: &str) -> bool {
        if !self.can_switch_vm_thread(id) {
            return false;
        }
        let c = self.remote.saved.checkouts.get_mut(id).unwrap();
        let Some(other) = c
            .other_threads
            .iter_mut()
            .find(|t| t.editor_key(id) == thread)
        else {
            return false;
        };
        std::mem::swap(&mut c.thread, other);
        self.remote.feeds.remove(id);
        true
    }
}

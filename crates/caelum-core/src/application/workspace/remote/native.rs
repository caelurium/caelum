mod defaults;
mod requests;

use super::{Pending, Workspace};
use crate::{
    application::{Command, Event, Provider, Reply, Scope},
    remote::{
        native::{checkout_id, project_key, SessionIntent},
        Job, Operation, Outcome, Phase, VmLink,
    },
};

impl Workspace {
    pub fn open_runner_lead(&mut self, id: &str, intent: SessionIntent) -> Option<usize> {
        self.open_runner_lead_for(id, intent, self.selected)
    }

    /// Opens a runner lead while keeping only the focused composer's draft. The
    /// displayed slot may be the secondary split pane, not `selected`.
    pub fn open_runner_lead_for(
        &mut self,
        id: &str,
        intent: SessionIntent,
        displayed: Option<usize>,
    ) -> Option<usize> {
        let c = self.remote.saved.checkouts.get(id)?;
        if !c.opencode_runner || !self.can_open_vm_session(id) || self.remote.jobs.contains_key(id)
        {
            return None;
        }
        let scope = Scope {
            project: project_key(&format!("{id}/opencode")),
            provider: Provider::OpenCode,
        };
        if intent == SessionIntent::Reopen && c.thread.awaiting_native() {
            let c = self.remote.saved.checkouts.get_mut(id)?;
            let h = c.thread.take_native_continuation()?;
            let previous = c.other_threads.pop().unwrap_or_default();
            let thread = std::mem::replace(&mut c.thread, previous);
            let i = self.new_session_slot(scope);
            let s = &mut self.sessions[i];
            if thread.model.is_some() {
                s.options.model = thread.model;
                s.options.effort = thread.effort;
            }
            s.title.clone_from(&h.title);
            s.draft = thread.draft;
            s.conversation.handoff(&h.chat);
            s.native_handoff = Some(h);
            return Some(i);
        }
        if intent == SessionIntent::New {
            return Some(self.new_thread(scope, displayed));
        }
        if let Some(i) = self
            .sessions
            .iter()
            .rposition(|s| s.scope == scope && s.can_open_tab())
        {
            self.select(i);
            Some(i)
        } else {
            Some(self.new_session(scope))
        }
    }
    pub fn checkout_directory<'a>(&'a self, project: &'a str) -> std::borrow::Cow<'a, str> {
        self.native_checkout(project)
            .and_then(|c| c.root.as_deref())
            .unwrap_or(project)
            .into()
    }
    pub fn native_checkout(&self, project: &str) -> Option<&crate::remote::Checkout> {
        self.remote.saved.checkouts.get(checkout_id(project)?)
    }

    pub fn vm_stopped(&self, id: &str) -> bool {
        self.remote.saved.checkouts.get(id).is_some_and(|c| {
            !c.is_personal(id)
                && c.machine().is_some_and(|m| {
                    matches!(m.state.as_str(), "stopped" | "archived" | "archiving")
                })
        })
    }

    pub(in crate::application::workspace) fn project_vm_stopped(&self, project: &str) -> bool {
        checkout_id(project).is_some_and(|id| self.vm_stopped(id))
    }

    /// Personal SSH checkouts bypass every Boat lifecycle and managed-chat API.
    pub fn personal_checkout(&self, id: &str) -> bool {
        self.remote
            .saved
            .checkouts
            .get(id)
            .is_some_and(|c| c.is_personal(id))
    }

    pub fn can_open_vm_session(&self, id: &str) -> bool {
        self.remote.saved.checkouts.get(id).is_some_and(|c| {
            let personal = c.is_personal(id);
            matches!(&c.phase, Phase::Ready { machine, .. } if personal || machine.is_ready())
                && c.root.is_some()
                && !matches!(self.remote.jobs.get(id), Some(Job::Deleting(_)))
        })
    }

    /// A VM conversation is a normal stable session slot. The URI is local state;
    /// the provider receives the verified physical directory on its VM.
    pub fn open_vm_session(&mut self, id: &str, intent: SessionIntent) -> Option<usize> {
        self.open_vm_session_for(id, Provider::Codex, intent)
    }

    /// New native sessions use the displayed provider when the checkout's lane supports it.
    /// Reopening still follows the saved native thread; unsupported providers fall back to the
    /// project's available native provider.
    pub fn open_vm_session_for(
        &mut self,
        id: &str,
        provider: Provider,
        intent: SessionIntent,
    ) -> Option<usize> {
        self.open_vm_session_for_thread(id, provider, intent, None)
    }

    /// Opens a native VM session while keeping the focused composer's unsent draft. The
    /// displayed slot may be the secondary split pane, not `selected`.
    pub fn open_vm_session_for_thread(
        &mut self,
        id: &str,
        provider: Provider,
        intent: SessionIntent,
        displayed: Option<usize>,
    ) -> Option<usize> {
        let checkout = self.remote.saved.checkouts.get(id)?;
        if matches!(self.remote.jobs.get(id), Some(Job::Deleting(_)))
            || self.remote.branch_checks.contains_key(id)
        {
            return None;
        }
        let ready = self.can_open_vm_session(id);
        let project = project_key(id);
        let available = Provider::for_project(Some(&project));
        let provider = if available.contains(&provider) {
            provider
        } else {
            available[0]
        };
        if intent == SessionIntent::New {
            if !ready {
                return None;
            }
            return Some(self.new_thread(Scope { project, provider }, displayed));
        }
        if intent == SessionIntent::Reopen && checkout.thread.awaiting_native() {
            if !ready || self.remote.jobs.contains_key(id) {
                return None;
            }
            let c = self.remote.saved.checkouts.get_mut(id)?;
            let provider = c.thread.provider.native()?;
            let h = c.thread.take_native_continuation()?;
            let previous = c.other_threads.pop().unwrap_or_default();
            let thread = std::mem::replace(&mut c.thread, previous);
            let i = self.new_session_slot(Scope { project, provider });
            let s = &mut self.sessions[i];
            if thread.model.is_some() {
                s.options.model = thread.model;
                s.options.effort = thread.effort;
            }
            s.title.clone_from(&h.title);
            s.draft = thread.draft;
            s.conversation.handoff(&h.chat);
            s.native_handoff = Some(h);
            return Some(i);
        }
        let eligible = |index: usize| {
            let s = &self.sessions[index];
            s.scope.project == project && s.can_open_tab()
        };
        let existing = self
            .remembered_checkouts
            .get(&project)
            .copied()
            .filter(|&i| eligible(i))
            .or_else(|| (0..self.sessions.len()).rev().find(|&i| eligible(i)));
        if let Some(i) = existing {
            self.select(i);
            return Some(i);
        }
        if !ready {
            return None;
        }
        Some(self.new_session(Scope { project, provider }))
    }

    /// The last remembered native session for this exact checkout lane and
    /// provider. A newer session in the list must not replace the thread the
    /// user was actually using.
    pub fn remembered_native_session(&self, project: &str, provider: Provider) -> Option<usize> {
        let usable = |index: usize| {
            self.sessions.get(index).is_some_and(|session| {
                session.scope.project == project
                    && session.scope.provider == provider
                    && session.can_open_tab()
            })
        };
        self.remembered_checkouts
            .get(project)
            .copied()
            .filter(|&index| usable(index))
            .or_else(|| {
                self.remembered
                    .get(project)
                    .copied()
                    .filter(|&index| usable(index))
            })
    }

    pub(super) fn inline_link(&self, link: &VmLink) -> Option<usize> {
        self.sessions.iter().position(|s| {
            !s.forgotten()
                && !s.archived()
                && checkout_id(&s.scope.project) == Some(&link.checkout)
                && s.native_handoff
                    .as_ref()
                    .is_some_and(|h| h.id == link.thread)
        })
    }

    pub(in crate::application::workspace) fn check_native_start(
        &mut self,
        i: usize,
        attempt: super::super::submission::Attempt,
    ) {
        if self
            .native_checkout(&self.sessions[i].scope.project)
            .is_some_and(|c| c.ssh_machine_id().is_some())
        {
            self.fail_submission(
                i,
                attempt,
                "Handing off to a personal SSH checkout is not supported.".into(),
            );
            return;
        }
        let s = &self.sessions[i];
        let target = self
            .native_checkout(&s.scope.project)
            .and_then(|c| c.target());
        if let (Some(mut target), Some(base)) = (
            target,
            s.native_handoff.as_ref().and_then(|h| h.base.clone()),
        ) {
            target.required_base = Some(base.clone());
            let request = self.request(
                Command::Remote(Operation::Prepare(target, base.branch, None)),
                Pending::CheckHandoff(i),
            );
            self.sessions[i].submission =
                super::super::submission::Submission::CheckingHandoff { request, attempt };
        } else {
            self.fail_submission(
                i,
                attempt,
                "The handoff checkout is no longer available.".into(),
            );
        }
    }

    pub(in crate::application::workspace) fn complete_handoff_check(
        &mut self,
        i: usize,
        id: u64,
        result: Result<Reply, String>,
    ) {
        if !matches!(
            self.sessions[i].submission,
            super::super::submission::Submission::CheckingHandoff { request, .. } if request == id
        ) {
            return;
        }
        let super::super::submission::Submission::CheckingHandoff { attempt, .. } =
            std::mem::take(&mut self.sessions[i].submission)
        else {
            unreachable!();
        };
        let s = &self.sessions[i];
        let ready = match result {
            Ok(Reply::Remote(Outcome::Prepared { machine, root, .. })) => {
                match self.native_checkout(&s.scope.project) {
                    Some(c)
                        if !s.forgotten()
                            && matches!(
                                attempt.intent,
                                super::super::submission::Intent::Continue
                            )
                            && c.machine().is_some_and(|m| m.key == machine.key)
                            && c.root.as_ref() == Some(&root) =>
                    {
                        Ok(())
                    }
                    None => Err("The handoff VM was removed.".into()),
                    Some(_) => Err(
                        "The handoff was stopped or the verified VM checkout is not ready.".into(),
                    ),
                }
            }
            Ok(_) => {
                Err("The handoff was stopped or the verified VM checkout is not ready.".into())
            }
            Err(e) => Err(e),
        };
        match ready {
            Ok(()) => {
                let scope = self.sessions[i].scope.clone();
                let request = self.request(
                    Command::Start(scope, attempt.prompt.options.clone()),
                    Pending::Start(i),
                );
                self.sessions[i].submission =
                    super::super::submission::Submission::Creating { request, attempt };
            }
            Err(error) => self.fail_submission(i, attempt, error),
        }
    }

    pub fn native_connected(&mut self, project: &str) {
        self.templates_changed(crate::templates::Target::Checkout(project.into()));
        let scope = Scope {
            project: project.to_owned(),
            provider: Provider::for_project(Some(project))[0],
        };
        self.discover_sessions(scope.clone());
        self.refresh_choices_for(scope.clone());
        // Background SSH workers may never have been selected. Reconcile the
        // same provider threads on reconnect, leaving paused queues alone.
        if self
            .native_checkout(project)
            .is_some_and(|c| c.ssh_machine_id().is_some())
        {
            for i in 0..self.sessions.len() {
                let session = &self.sessions[i];
                if session.scope == scope
                    && session.disconnected
                    && self.selected != Some(i)
                    && !session.archived()
                    && !session.forgotten()
                {
                    self.refresh(i);
                }
            }
        }
        if let Some(i) = self.selected.filter(|&i| self.sessions[i].scope == scope) {
            self.refresh(i);
            if let Some(key) = self.sessions[i].key() {
                self.request(Command::Details(key), Pending::Details(i));
            }
        }
        if self.active_project.as_deref() == Some(project) {
            self.refresh_project();
            self.refresh_files();
        }
    }

    /// Brokers publish complete snapshots of their own requests, not those of
    /// the laptop and every other connected VM.
    pub fn merge_broker_event(&self, project: Option<&str>, event: &mut Event) {
        let other = |path: &str, provider: &str| {
            project.map_or_else(
                || checkout_id(path).is_some(),
                |p| {
                    crate::remote::native::lane(p) != crate::remote::native::lane(path)
                        || provider != Provider::for_project(Some(p))[0].as_str()
                },
            )
        };
        match event {
            Event::Approvals(items) => {
                items.retain(|p| !other(&p.project_path, &p.provider));
                items.extend(
                    self.approvals
                        .iter()
                        .filter(|p| other(&p.project_path, &p.provider))
                        .cloned(),
                );
            }
            Event::Questions(items) => {
                items.retain(|p| !other(&p.project_path, &p.provider));
                items.extend(
                    self.questions
                        .iter()
                        .filter(|p| other(&p.project_path, &p.provider))
                        .cloned(),
                );
            }
            _ => {}
        }
    }

    pub(super) fn forget_native_sessions(&mut self, id: &str) {
        let mut projects: std::collections::BTreeSet<_> = self
            .sessions
            .iter()
            .filter(|s| checkout_id(&s.scope.project) == Some(id))
            .map(|s| s.scope.project.clone())
            .collect();
        projects.insert(project_key(id));
        projects.insert(project_key(&format!("{id}/opencode")));
        for project in projects {
            self.forget_native_project(project);
        }
    }

    fn forget_native_project(&mut self, project: String) {
        self.home.forget_project(&project);
        self.forget_approval_checkout(&project);
        for s in self
            .sessions
            .iter_mut()
            .filter(|s| s.scope.project == project)
        {
            s.forget();
            s.pause_queue();
        }
        if self.active_project.as_ref() == Some(&project) {
            self.leave_conversation();
            self.active_project = None;
        }
        for event in self.native_connection_lost(&project) {
            self.apply(event);
        }
        self.remembered.remove(&project);
        self.remembered_checkouts.remove(&project);
        self.services.checkouts.remove(&project);
        self.services.reviews.retain(|(p, _), _| p != &project);
        self.services.images.retain(|(p, _), _| p != &project);
        self.choices.retain(|scope, _| scope.project != project);
        self.skills.retain(|scope, _| scope.project != project);
        self.notices.retain(|scope, _| scope.project != project);
        self.provider_commands
            .retain(|scope, _| scope.project != project);
        self.preferences.files.remove(&project);
        self.preferences
            .pinned_projects
            .retain(|path| path != &project);
        self.preferences
            .project_order
            .retain(|path| path != &project);
        self.approvals.retain(|p| p.project_path != project);
        self.questions.retain(|p| p.project_path != project);
    }
}

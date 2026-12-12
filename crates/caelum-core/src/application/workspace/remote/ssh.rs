use super::{super::persistence::State, Workspace};
use crate::{
    application::{Provider, Scope},
    remote::{
        native::{checkout_id, project_key},
        valid_root, Checkout, Host, Machine, MachineId, Phase, Source, SshMachine, SshSource,
        Thread, VmProvider,
    },
};

impl Workspace {
    /// Add or edit a personal destination. This never contacts the machine and
    /// never stores credentials; checkouts keep their ID when the endpoint changes.
    pub fn save_ssh_machine(
        &mut self,
        id: Option<&str>,
        name: &str,
        destination: &str,
        port: Option<u16>,
    ) -> Result<String, String> {
        // Loading replaces the saved registry. Keep the form editable until it
        // can be saved alongside the user's existing machines.
        match &self.persistence {
            State::Loading { .. } => {
                return Err("Your workspace is still loading. Try saving again.".into())
            }
            State::Unavailable(error) | State::LoadFailed(error) => return Err(error.clone()),
            _ => {}
        }
        let machine = SshMachine {
            name: name.trim().to_owned(),
            destination: destination.trim().to_owned(),
            port,
        };
        machine.validate()?;
        let id = match id {
            Some(id) => {
                if !self.remote.saved.ssh_machines.contains_key(id) {
                    return Err("Unknown personal SSH machine.".into());
                }
                id.to_owned()
            }
            None => uuid::Uuid::new_v4().to_string(),
        };
        let name = machine.name.clone();
        self.remote.saved.ssh_machines.insert(id.clone(), machine);
        for checkout in self.remote.saved.checkouts.values_mut() {
            if let Phase::Prepare { machine, .. } | Phase::Ready { machine, .. } =
                &mut checkout.phase
            {
                if machine.key.host == Host::Ssh && machine.key.id == id {
                    machine.name.clone_from(&name);
                }
            }
        }
        Ok(id)
    }

    /// The provider to use when reopening this personal checkout. `opencode_runner`
    /// is only lane eligibility; an explicit Codex choice is allowed after OpenCode.
    pub fn personal_provider(&self, id: &str) -> Option<VmProvider> {
        let checkout = self.remote.saved.checkouts.get(id)?;
        checkout.ssh_machine_id()?;
        let eligible = |provider: VmProvider| match provider {
            VmProvider::Codex => true,
            VmProvider::OpenCode => checkout.opencode_runner,
            VmProvider::Pi | VmProvider::Antigravity => false,
        };
        if let Some(provider) = self.remote.saved.ssh_providers.get(id).copied() {
            if eligible(provider) {
                return Some(provider);
            }
        }
        if let Some(session) = self.selected.and_then(|index| self.sessions.get(index)) {
            if checkout_id(&session.scope.project) == Some(id)
                && !session.archived()
                && !session.forgotten()
            {
                let provider = vm_provider(session.scope.provider);
                if eligible(provider) {
                    return Some(provider);
                }
            }
        }
        let recent = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, session)| !session.archived() && !session.forgotten())
            .filter(|(_, session)| checkout_id(&session.scope.project) == Some(id))
            .filter_map(|(index, session)| {
                let provider = vm_provider(session.scope.provider);
                eligible(provider).then_some((session.last_activity, index, provider))
            })
            .max_by_key(|(activity, index, _)| (*activity, *index))
            .map(|(_, _, provider)| provider);
        if recent.is_some() {
            return recent;
        }
        if eligible(checkout.thread.provider) {
            return Some(checkout.thread.provider);
        }
        Some(if checkout.opencode_runner {
            VmProvider::OpenCode
        } else {
            VmProvider::Codex
        })
    }

    /// The exact remembered session for one personal provider, used for reopening.
    pub fn personal_session(&self, id: &str, provider: VmProvider) -> Option<usize> {
        if !matches!(provider, VmProvider::Codex | VmProvider::OpenCode)
            || self
                .remote
                .saved
                .checkouts
                .get(id)
                .is_none_or(|checkout| checkout.ssh_machine_id().is_none())
        {
            return None;
        }
        let project = project_key(&match provider {
            VmProvider::OpenCode => format!("{id}/opencode"),
            _ => id.to_owned(),
        });
        let usable = |index: usize| {
            self.sessions.get(index).is_some_and(|session| {
                session.scope.project == project && !session.archived() && !session.forgotten()
            })
        };
        if let Some(&index) = self.remembered_checkouts.get(&project) {
            if usable(index) {
                return Some(index);
            }
        }
        (0..self.sessions.len())
            .filter(|&index| usable(index))
            .max_by_key(|&index| (self.sessions[index].last_activity, index))
    }

    pub(in crate::application::workspace) fn remember_personal_provider(&mut self, index: usize) {
        let Some(session) = self.sessions.get(index) else {
            return;
        };
        if session.archived() || session.forgotten() {
            return;
        }
        let Some(id) = checkout_id(&session.scope.project).map(str::to_owned) else {
            return;
        };
        let provider = vm_provider(session.scope.provider);
        if !matches!(provider, VmProvider::Codex | VmProvider::OpenCode)
            || self
                .remote
                .saved
                .checkouts
                .get(&id)
                .is_none_or(|checkout| checkout.ssh_machine_id().is_none())
        {
            return;
        }
        self.remote.saved.ssh_providers.insert(id, provider);
    }

    /// Find the local identity for this host and exact Git root, including
    /// older records that only kept the path in `source.repository`.
    pub fn ssh_checkout_at(&self, machine_id: &str, root: &str) -> Option<&str> {
        let root = root.trim_end_matches('/');
        self.remote
            .saved
            .checkouts
            .iter()
            .find_map(|(id, checkout)| {
                (checkout.ssh_machine_id() == Some(machine_id)
                    && checkout
                        .root
                        .as_deref()
                        .unwrap_or(&checkout.source.repository)
                        == root)
                    .then_some(id.as_str())
            })
    }

    /// Both provider lanes return to the same worktree, not the repository's
    /// most recently used branch or another folder with the same name.
    pub fn ssh_source(&self, project: &str) -> Option<&str> {
        let id = checkout_id(project)?;
        self.remote.saved.checkouts.get(id)?.ssh_machine_id()?;
        let path = &self.remote.saved.ssh_sources.get(id)?.project;
        valid_root(path).then_some(path.as_str())
    }

    pub fn ssh_target(&self, machine: &str, project: &str) -> Option<&str> {
        let saved = &self.remote.saved;
        saved.ssh_sources.iter().find_map(|(id, source)| {
            if !source.primary || source.project != project {
                return None;
            }
            let checkout = saved.checkouts.get(id)?;
            (checkout.ssh_machine_id() == Some(machine)).then_some(id.as_str())
        })
    }

    /// A project-bound choice pairs one worktree with one folder per machine.
    /// Choosing another folder never removes the previous checkout or its sessions.
    pub fn register_ssh_target(
        &mut self,
        machine: &str,
        root: &str,
        provider: Provider,
        project: &str,
    ) -> Result<String, String> {
        if !valid_root(project) {
            return Err("Choose a local worktree for this SSH machine.".into());
        }
        let id = self.register_ssh_checkout(machine, root, provider)?;
        let saved = &mut self.remote.saved;
        saved.ssh_sources.retain(|other, source| {
            !source.primary
                || source.project != project
                || saved
                    .checkouts
                    .get(other)
                    .and_then(Checkout::ssh_machine_id)
                    != Some(machine)
        });
        saved.ssh_sources.insert(
            id.clone(),
            SshSource {
                project: project.to_owned(),
                primary: true,
            },
        );
        Ok(id)
    }

    /// Resolve a Git worktree reported by a verified personal connection using
    /// the same machine and provider lane. Never treat its root as a local path.
    pub fn register_ssh_worktree(&mut self, owner: &str, root: &str) -> Result<Scope, String> {
        let machine = self
            .native_checkout(owner)
            .and_then(Checkout::ssh_machine_id)
            .ok_or("The SSH checkout is no longer available.")?
            .to_owned();
        let provider = Provider::for_project(Some(owner))[0];
        let id = self.register_ssh_checkout(&machine, root, provider)?;
        if let Some(project) = self.ssh_source(owner).map(str::to_owned) {
            self.remote
                .saved
                .ssh_sources
                .entry(id.clone())
                .or_insert(SshSource {
                    project,
                    primary: false,
                });
        }
        Ok(Self::personal_scope(&id, provider))
    }

    pub(in crate::application::workspace) fn personal_scope(id: &str, provider: Provider) -> Scope {
        let project = match provider {
            Provider::OpenCode => project_key(&format!("{id}/opencode")),
            _ => project_key(id),
        };
        Scope { project, provider }
    }

    /// Allow the catalogue to load on an explicitly requested SSH lane without
    /// changing which provider will reopen the checkout.
    pub fn enable_personal_lane(&mut self, scope: &Scope) {
        if scope.provider != Provider::OpenCode || !scope.provider_available() {
            return;
        }
        if let Some(checkout) = checkout_id(&scope.project)
            .and_then(|id| self.remote.saved.checkouts.get_mut(id))
            .filter(|c| c.ssh_machine_id().is_some())
        {
            checkout.opencode_runner = true;
        }
    }

    pub(in crate::application::workspace) fn home_ssh_scope(
        &mut self,
        provider: Provider,
    ) -> Option<Scope> {
        let id = checkout_id(self.home.draft.project.as_deref()?)?;
        if !self.personal_checkout(id) {
            return None;
        }
        let choice = personal_provider_choice(provider)?;
        self.remote.saved.ssh_providers.insert(id.into(), choice);
        let scope = Self::personal_scope(id, provider);
        self.enable_personal_lane(&scope);
        Some(scope)
    }

    /// Register or reuse a personal checkout by its exact, case-sensitive Git
    /// root. The root is verified over the SSH master before any provider I/O.
    pub fn register_ssh_checkout(
        &mut self,
        machine_id: &str,
        root: &str,
        provider: Provider,
    ) -> Result<String, String> {
        let ssh = self
            .remote
            .saved
            .ssh_machines
            .get(machine_id)
            .ok_or("Unknown personal SSH machine.")?;
        let root = root.trim_end_matches('/');
        if !valid_root(root) {
            return Err("Enter an absolute Git checkout directory on the SSH machine.".into());
        }
        if let Some(id) = self.ssh_checkout_at(machine_id, root).map(str::to_owned) {
            let checkout = self
                .remote
                .saved
                .checkouts
                .get_mut(&id)
                .expect("saved SSH checkout");
            checkout.root.get_or_insert_with(|| root.to_owned());
            if provider == Provider::OpenCode {
                checkout.opencode_runner = true;
            }
            if checkout.thread.is_blank() {
                checkout.thread.provider = vm_provider(provider);
            }
            if let Some(provider) = personal_provider_choice(provider) {
                self.remote.saved.ssh_providers.insert(id.clone(), provider);
            }
            return Ok(id);
        }

        let id = format!("ssh-{}", uuid::Uuid::new_v4());
        let machine = Machine {
            key: MachineId {
                host: Host::Ssh,
                account: machine_id.to_owned(),
                id: machine_id.to_owned(),
            },
            name: ssh.name.clone(),
            state: "ready".into(),
            auto_stop_unix: None,
        };
        let source = Source {
            project: project_key(&id),
            account: machine_id.to_owned(),
            repository: root.to_owned(),
            // The branch and base are established by the verified SSH session,
            // not fabricated at registration time.
            base: String::new(),
            publish: None,
            published_tip: None,
            environment: None,
        };
        let mut thread = Thread::for_checkout();
        thread.provider = vm_provider(provider);
        self.remote.saved.checkouts.insert(
            id.clone(),
            Checkout {
                source,
                phase: Phase::Ready {
                    machine,
                    branch: String::new(),
                },
                opencode_runner: provider == Provider::OpenCode,
                lifetime: Default::default(),
                defaults: None,
                root: Some(root.to_owned()),
                thread,
                other_threads: Vec::new(),
                pinned_stats: false,
            },
        );
        if let Some(provider) = personal_provider_choice(provider) {
            self.remote.saved.ssh_providers.insert(id.clone(), provider);
        }
        Ok(id)
    }

    /// Remove a personal machine and only its local checkouts, links, and
    /// drafts. Other machines and checkouts are untouched and no Boat or SSH
    /// operation is issued.
    pub fn forget_ssh_machine(&mut self, id: &str) -> Result<(), String> {
        if !self.remote.saved.ssh_machines.contains_key(id) {
            return Err("Unknown personal SSH machine.".into());
        }
        let checkouts: Vec<String> = self
            .remote
            .saved
            .checkouts
            .iter()
            .filter(|(_, checkout)| checkout.ssh_machine_id() == Some(id))
            .map(|(id, _)| id.clone())
            .collect();
        for checkout in checkouts {
            self.forget_remote(&checkout);
        }
        self.remote.saved.ssh_machines.remove(id);
        Ok(())
    }
}

fn vm_provider(provider: Provider) -> VmProvider {
    match provider {
        Provider::Codex => VmProvider::Codex,
        Provider::OpenCode => VmProvider::OpenCode,
        Provider::Antigravity => VmProvider::Antigravity,
    }
}

fn personal_provider_choice(provider: Provider) -> Option<VmProvider> {
    match provider {
        Provider::Codex => Some(VmProvider::Codex),
        Provider::OpenCode => Some(VmProvider::OpenCode),
        Provider::Antigravity => None,
    }
}

#[cfg(test)]
mod tests;

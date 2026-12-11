use super::{Lane, Pending, Workspace};
use crate::{
    application::{Command, Reply, SessionKey},
    remote::{
        BranchPublication, Chat, Connection, Continuation, Lifetime, Machine, Picker,
        PublishedBase, Size, Thread, VmLink, VmProvider,
    },
};

enum Origin {
    Home,
    Session {
        index: usize,
        key: Option<SessionKey>,
        revision: u64,
    },
}

/// Home may still have a restored session selected behind it. Its source
/// always comes from the user's choice on Home, never from that selection.
#[derive(Clone, Copy)]
pub enum HandoffSource {
    Composer(usize),
    HomeDraft,
    Recent(usize),
}

impl HandoffSource {
    pub fn session(self) -> Option<usize> {
        match self {
            Self::Composer(i) | Self::Recent(i) => Some(i),
            Self::HomeDraft => None,
        }
    }
}

pub enum HandoffPhase {
    Reading(u64),
    Ready(Chat),
    Checking(u64, Chat),
    Verified(VmDestination, Chat),
    Failed(String),
}

pub struct VmHandoff {
    origin: Origin,
    navigation: u64,
    home_generation: Option<u64>,
    pub project: String,
    pub title: String,
    provider: VmProvider,
    draft: String,
    target: Option<Machine>,
    pub phase: HandoffPhase,
}

pub enum VmDestination {
    Create { size: Size, lifetime: Lifetime },
    Existing(Machine),
}

impl VmHandoff {
    pub fn source(&self) -> HandoffSource {
        match self.origin {
            Origin::Home => HandoffSource::HomeDraft,
            Origin::Session { index, .. } if self.home_generation.is_some() => {
                HandoffSource::Recent(index)
            }
            Origin::Session { index, .. } => HandoffSource::Composer(index),
        }
    }

    /// A destination chosen before the confirmation page opened. The generic
    /// Continue on VM flow leaves this empty so it can list every machine.
    pub fn target(&self) -> Option<&Machine> {
        self.target.as_ref()
    }
}

impl Workspace {
    pub fn handoff_blocker(&self, source: HandoffSource) -> Option<&'static str> {
        let Some(index) = source.session() else {
            let personal = self
                .home
                .draft
                .project
                .as_deref()
                .and_then(|project| self.native_checkout(project))
                .is_some_and(|checkout| checkout.ssh_machine_id().is_some());
            if personal {
                return Some("Choose an open local session.");
            }
            return (self.home.draft.project.is_none()
                || self.home.opening()
                || !self.home_project_available())
            .then_some("Choose a project on Home to continue with its draft.");
        };
        let Some(s) = self.sessions.get(index) else {
            return Some("The session is no longer available.");
        };
        if (matches!(source, HandoffSource::Recent(_))
            && self
                .home
                .draft
                .project
                .as_ref()
                .is_some_and(|p| self.group_path(p) != self.group_path(&s.scope.project)))
            || crate::remote::native::checkout_id(&s.scope.project).is_some()
            || !self.project_is_open(&s.scope.project)
            || s.archived()
            || s.forgotten()
            || s.archiving()
            || s.deleting()
            || s.relocation.pending()
        {
            Some("Choose an open local session.")
        } else if s.working()
            || s.stopping()
            || s.commanding()
            || !s.queue.is_empty()
            || !s.inbox.items.is_empty()
        {
            Some("Finish the current turn and queued prompts first.")
        } else if s.disconnected {
            Some("Reconnect the local session to read its chat.")
        } else {
            None
        }
    }

    pub fn begin_vm_handoff(&mut self, source: HandoffSource) -> bool {
        self.begin_vm_handoff_target(source, None)
    }

    /// Starts a handoff whose confirmation can only use this registered VM.
    pub fn begin_vm_handoff_to(&mut self, source: HandoffSource, target: Machine) -> bool {
        self.begin_vm_handoff_target(source, Some(target))
    }

    fn begin_vm_handoff_target(&mut self, source: HandoffSource, target: Option<Machine>) -> bool {
        if self.handoff_blocker(source).is_some() {
            return false;
        }
        let (origin, project, title, draft, key) = if let Some(index) = source.session() {
            let s = &self.sessions[index];
            let key = s.key();
            (
                Origin::Session {
                    index,
                    key: key.clone(),
                    revision: s.revision,
                },
                s.scope.project.clone(),
                s.title.clone(),
                s.draft.clone(),
                key,
            )
        } else {
            let d = &self.home.draft;
            (
                Origin::Home,
                d.project.clone().unwrap(),
                "Home draft".into(),
                d.text.clone(),
                None,
            )
        };
        let phase = key.map_or_else(
            || HandoffPhase::Ready(Chat::default()),
            |key| {
                HandoffPhase::Reading(
                    self.request(Command::HandoffChat(key), Pending::Remote(Lane::Handoff)),
                )
            },
        );
        self.handoff = Some(VmHandoff {
            origin,
            navigation: self.navigation,
            home_generation: (!matches!(source, HandoffSource::Composer(_)))
                .then(|| self.home.generation()),
            project: project.clone(),
            title,
            provider: VmProvider::Codex,
            draft,
            target,
            phase,
        });
        self.remote.picker = None;
        if self.remote.inventory.is_some() {
            self.remote_picker(project);
        } else if !matches!(self.remote.connection, Connection::Loading(_)) {
            self.list_machines();
        }
        true
    }

    pub fn vm_handoff(&self) -> Option<&VmHandoff> {
        self.handoff.as_ref().filter(|h| {
            h.navigation == self.navigation
                && h.home_generation
                    .is_none_or(|g| g == self.home.generation())
                && self.handoff_blocker(h.source()).is_none()
                && match &h.origin {
                    Origin::Home => self.home.draft.project.as_ref() == Some(&h.project),
                    Origin::Session {
                        index,
                        key,
                        revision,
                    } => {
                        self.sessions[*index].revision == *revision
                            && self.sessions[*index].scope.project == h.project
                            && self.sessions[*index].key() == *key
                    }
                }
        })
    }

    pub fn dismiss_vm_handoff(&mut self) {
        if self.handoff.take().is_some() {
            self.remote.picker = None;
        }
    }

    pub(super) fn complete_handoff_chat(&mut self, request: u64, result: Result<Reply, String>) {
        if self
            .vm_handoff()
            .is_some_and(|h| matches!(h.phase, HandoffPhase::Reading(r) if r == request))
        {
            self.handoff.as_mut().unwrap().phase = match result {
                Ok(Reply::HandoffChat(chat)) => HandoffPhase::Ready(chat),
                other => HandoffPhase::Failed(
                    other
                        .err()
                        .unwrap_or_else(|| "Unexpected session history response".into()),
                ),
            };
        }
    }

    pub fn handoff_machine_blocker(&self, machine: &Machine) -> Option<&'static str> {
        let Some(Picker::Ready(source)) = &self.remote.picker else {
            return Some("Choose a project first.");
        };
        if machine.key.account != source.account {
            return Some("This VM belongs to another Boat account.");
        }
        if matches!(
            source.publish,
            Some(BranchPublication::Named(_) | BranchPublication::Detached)
        ) {
            return Some("Create a new VM to publish this session branch from origin/main.");
        }
        let (id, c) = self.registered_checkout(&machine.key)?;
        if !c.source.repository.eq_ignore_ascii_case(&source.repository) {
            Some("This VM has a different repository.")
        } else {
            (!self.can_switch_vm_thread(id)).then_some("Finish the current VM operation first.")
        }
    }

    /// The chosen machine must still be the same registered, ready destination.
    /// A targeted handoff never falls back to another machine or a new VM.
    pub fn handoff_target_blocker(&self, machine: &Machine) -> Option<&'static str> {
        if let Some(blocker) = self.handoff_machine_blocker(machine) {
            return Some(blocker);
        }
        let Some(inventory) = &self.remote.inventory else {
            return Some("Connect the Boat account that owns this VM.");
        };
        if inventory.account != machine.key.account {
            return Some("This VM belongs to another Boat account.");
        }
        let Some(current) = inventory
            .machines
            .iter()
            .find(|item| item.key == machine.key)
        else {
            return Some("This VM is no longer available.");
        };
        let Some((_, checkout)) = self.registered_checkout(&machine.key) else {
            return Some("This VM is no longer available.");
        };
        if !current.is_ready()
            || !matches!(&checkout.phase, crate::remote::Phase::Ready { machine, .. } if machine.is_ready())
        {
            return Some("Resume this VM before continuing the draft.");
        }
        None
    }

    fn accepts_handoff_target(&self, handoff: &VmHandoff, destination: &VmDestination) -> bool {
        handoff.target().is_none_or(|target| {
            matches!(destination, VmDestination::Existing(machine) if machine.key == target.key)
                && self.handoff_target_blocker(target).is_none()
        })
    }

    /// Re-read the worktree branch and its published tip immediately before
    /// admission. After admission, a provisioning retry only needs the saved plan.
    pub fn confirm_vm_handoff(&mut self, destination: VmDestination, provider: VmProvider) {
        let Some(h) = self.vm_handoff() else { return };
        let Some(Picker::Ready(source)) = &self.remote.picker else {
            return;
        };
        if (!VmProvider::CHOICES.contains(&provider) && provider != VmProvider::OpenCode)
            || !matches!(h.phase, HandoffPhase::Ready(_))
            || source.project != h.project
            || source.published_tip.is_none()
            || !self.accepts_handoff_target(h, &destination)
        {
            return;
        }
        let request = self.request(
            Command::Remote(crate::remote::Operation::DiscoverHandoff(
                source.project.clone(),
            )),
            Pending::Remote(Lane::ConfirmHandoff(Box::new((
                source.clone(),
                destination,
            )))),
        );
        let h = self.handoff.as_mut().unwrap();
        h.provider = provider;
        let HandoffPhase::Ready(chat) = &mut h.phase else {
            unreachable!()
        };
        h.phase = HandoffPhase::Checking(request, std::mem::take(chat));
    }

    pub(super) fn complete_handoff_confirmation(
        &mut self,
        request: u64,
        expected: crate::remote::Source,
        destination: VmDestination,
        result: Result<crate::remote::Outcome, String>,
    ) {
        if !self
            .vm_handoff()
            .is_some_and(|h| matches!(h.phase, HandoffPhase::Checking(id, _) if id == request))
        {
            return;
        }
        let h = self.handoff.as_mut().unwrap();
        let HandoffPhase::Checking(_, chat) = &mut h.phase else {
            unreachable!()
        };
        h.phase = match result {
            Ok(crate::remote::Outcome::Source(actual))
                if actual == expected
                    && matches!(&self.remote.picker, Some(Picker::Ready(s)) if *s == actual) =>
            {
                HandoffPhase::Verified(destination, std::mem::take(chat))
            }
            other => HandoffPhase::Failed(other.err().unwrap_or_else(|| {
                "The session branch or VM setup changed. Reload to use the current branch.".into()
            })),
        };
    }

    pub fn enter_confirmed_vm(&mut self) -> bool {
        if !self
            .vm_handoff()
            .is_some_and(|h| matches!(h.phase, HandoffPhase::Verified(..)))
        {
            return false;
        }
        let h = self.handoff.as_mut().unwrap();
        let HandoffPhase::Verified(destination, chat) =
            std::mem::replace(&mut h.phase, HandoffPhase::Ready(Chat::default()))
        else {
            unreachable!()
        };
        h.phase = HandoffPhase::Ready(chat);
        if let Some(id) = self.finish_vm_handoff(destination) {
            let thread = &mut self.remote.saved.checkouts.get_mut(&id).unwrap().thread;
            if matches!(thread.provider, VmProvider::Codex | VmProvider::OpenCode) {
                thread.await_native();
            }
            return true;
        }
        self.handoff.as_mut().unwrap().phase =
            HandoffPhase::Failed("The destination is no longer available. Reload VM setup.".into());
        false
    }

    /// Commit the captured source to exactly one checkout before dispatching
    /// any machine work. Provisioning retries reuse that checkout and thread.
    pub(super) fn finish_vm_handoff(&mut self, destination: VmDestination) -> Option<String> {
        let h = self.vm_handoff()?;
        let Some(Picker::Ready(source)) = &self.remote.picker else {
            return None;
        };
        let inventory = self.remote.inventory.as_ref()?;
        if !matches!(h.phase, HandoffPhase::Ready(_))
            || source.project != h.project
            || source.account != inventory.account
            || !self.accepts_handoff_target(h, &destination)
        {
            return None;
        }
        let mut base = PublishedBase {
            branch: source.base.clone(),
            tip: source.published_tip.clone()?,
        };
        let local = h.source().session();
        let id = match destination {
            VmDestination::Create { size, lifetime } => {
                let id = self.register_vm(source.clone(), &base.branch, size, lifetime)?;
                base.branch
                    .clone_from(&self.remote.saved.checkouts[&id].source.base);
                id
            }
            VmDestination::Existing(m) => {
                if h.target().is_none()
                    && (self.handoff_machine_blocker(&m).is_some()
                        || !inventory.machines.iter().any(|v| v.key == m.key))
                {
                    return None;
                }
                self.register_machine(m)?
            }
        };
        let h = self.handoff.take().unwrap();
        let HandoffPhase::Ready(chat) = h.phase else {
            unreachable!()
        };
        let thread = uuid::Uuid::new_v4().to_string();
        if let Some(index) = local {
            self.sessions[index].vm_link = Some(VmLink {
                checkout: id.clone(),
                thread: thread.clone(),
            });
        }
        let c = self.remote.saved.checkouts.get_mut(&id).unwrap();
        let needs_runner_setup = h.provider == VmProvider::OpenCode && !c.opencode_runner;
        if h.provider == VmProvider::OpenCode {
            c.opencode_runner = true;
        }
        c.open_thread(Thread::with_continuation(
            h.provider,
            Continuation {
                id: thread,
                title: h.title,
                chat,
                base: Some(base),
            },
            h.draft,
        ));
        self.remote.feeds.remove(&id);
        self.select_remote(&id);
        if needs_runner_setup
            && matches!(
                self.remote.saved.checkouts[&id].phase,
                crate::remote::Phase::Ready { .. }
            )
        {
            self.refresh_remote(&id);
        }
        Some(id)
    }
}

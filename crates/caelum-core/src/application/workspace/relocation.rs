//! Reconnect provider-moved sessions without changing their stable local slots.
use super::{scratch, Pending, Session, Workspace};
use crate::application::{Command, OpenCodeMove, Provider, Reply, Scope, SessionKey, Task};
use crate::remote::native::{checkout_id, runner_project};

mod remote;

// The destination connection can check its own metadata even if the source
// directory is gone. Keep the previous owner only in the pending state.
fn verification_key(from: &SessionKey, destination: &str) -> SessionKey {
    let mut query = from.clone();
    if runner_project(destination) {
        query.scope.project = destination.into();
    }
    query
}

pub(super) enum Relocation {
    Settled(u64),
    RefreshAfterMutation(u64),
    Checking {
        from: SessionKey,
        destination: String,
        observed: u64,
        request: u64,
    },
    Verified {
        change: OpenCodeMove,
        request: u64,
    },
}

impl Default for Relocation {
    fn default() -> Self {
        Self::Settled(0)
    }
}

impl Relocation {
    pub(super) fn pending(&self) -> bool {
        !matches!(self, Self::Settled(_))
    }

    fn destination(&self) -> Option<&str> {
        match self {
            Self::Settled(_) | Self::RefreshAfterMutation(_) => None,
            Self::Checking { destination, .. } => Some(destination),
            Self::Verified { change, .. } => Some(&change.project.path),
        }
    }

    fn request(&self) -> u64 {
        match self {
            Self::Settled(request)
            | Self::RefreshAfterMutation(request)
            | Self::Checking { request, .. }
            | Self::Verified { request, .. } => *request,
        }
    }
}

impl Session {
    // OpenCode moved the existing backend. Manual attachment would detach it.
    fn promote_relocated_chat(&mut self) -> bool {
        if !self.unbound
            || self.scope.provider != Provider::OpenCode
            || self.remote_id.is_none()
            || self.external.is_some()
            || self.forgotten()
            || self.relocation.pending()
            || checkout_id(&self.scope.project).is_some()
            || scratch::is_scratch(&self.scope.project)
        {
            return false;
        }
        self.unbound = false;
        true
    }
}

impl Workspace {
    fn has_open_checkout(&self, path: &str) -> bool {
        if let Some(id) = checkout_id(path) {
            return runner_project(path)
                && self.can_open_vm_session(id)
                && self
                    .native_checkout(path)
                    .is_some_and(|c| c.opencode_runner);
        }
        self.projects.iter().any(|p| p.path == path)
    }

    pub(super) fn opencode_moved(&mut self, listener: &str, data: &serde_json::Value) {
        let (Some(id), Some(destination)) = (
            data["sessionID"].as_str(),
            data["location"]["directory"].as_str(),
        ) else {
            return;
        };
        let remote = checkout_id(listener).is_some();
        if remote && (!crate::remote::valid_root(destination) || !self.has_open_checkout(listener))
        {
            return;
        }
        // Only the destination listener can attest to its own remote identity.
        // Otherwise re-read the source; never look up a VM path on the laptop.
        let (destination, open) = if remote {
            if self.checkout_directory(listener) == destination {
                (listener, true)
            } else {
                (destination, false)
            }
        } else {
            if checkout_id(destination).is_some() {
                return;
            }
            (destination, self.has_open_checkout(destination))
        };
        match self.opencode_session(listener, id) {
            Some(i) => {
                let session = &self.sessions[i];
                if session.external.is_some() {
                    if session.scope.project != destination && !session.detached() {
                        self.detach_external(i);
                        self.sessions[i].error = Some(
                            "OpenCode moved this session. Attach from its new checkout.".into(),
                        );
                    }
                    return;
                }
                if listener != destination
                    && listener != session.scope.project
                    && session.relocation.destination() != Some(listener)
                {
                    return;
                }
                if session.scope.project == destination && !session.relocation.pending() {
                    return;
                }
                if open {
                    self.check_discovered_move(i, destination, self.next_request + 1);
                } else {
                    let source_open = remote || self.project_is_open(&session.scope.project);
                    // A history request started before the event can still
                    // report the old location. Always make a fresh request.
                    self.pending.retain(
                        |_, p| !matches!(p, Pending::Resume(j) | Pending::History(j) if *j == i),
                    );
                    self.sessions[i].cancel_history_read();
                    if source_open {
                        self.sessions[i].relocation =
                            Relocation::RefreshAfterMutation(self.next_request);
                        self.finish_relocation(i);
                    } else {
                        self.sessions[i].relocation = Relocation::Settled(self.next_request);
                    }
                }
            }
            None if open => self.discover_sessions(Scope {
                project: destination.into(),
                provider: Provider::OpenCode,
            }),
            _ => {}
        }
    }

    pub(super) fn check_discovered_move(&mut self, index: usize, destination: &str, observed: u64) {
        let session = &self.sessions[index];
        if session.external.is_some() {
            return;
        }

        let barrier = match &session.relocation {
            Relocation::Checking { observed, .. } => *observed,
            other => other.request(),
        };
        if observed <= barrier
            || self.closed_since(destination, observed)
            || !self.has_open_checkout(destination)
            || session.relocation.destination() == Some(destination)
            || session.forgotten()
        {
            return;
        }
        let Some(from) = session
            .key()
            .filter(|k| k.scope.provider == Provider::OpenCode)
        else {
            return;
        };
        let request = self.request(
            Command::VerifyOpenCodeMove {
                from: verification_key(&from, destination),
                destination: destination.into(),
            },
            Pending::VerifyOpenCodeMove(index),
        );
        self.sessions[index].relocation = Relocation::Checking {
            from,
            destination: destination.into(),
            observed,
            request,
        };
    }

    pub(super) fn finish_move_check(
        &mut self,
        request: u64,
        index: usize,
        result: Result<Reply, String>,
    ) {
        let session = &self.sessions[index];
        let Relocation::Checking {
            request: current,
            from,
            destination,
            observed,
        } = &session.relocation
        else {
            return;
        };
        if request != *current {
            return;
        }
        if !session.forgotten()
            && session.key().as_ref() == Some(from)
            && !self.closed_since(destination, request)
            && self.has_open_checkout(destination)
        {
            match result {
                Ok(Reply::SessionMoved(mut change))
                    if change.from == verification_key(from, destination)
                        && change.project.path == *destination
                        && !change.linked_worktree =>
                {
                    if destination == &from.scope.project {
                        self.sessions[index].relocation = Relocation::Settled(request);
                        self.refresh(index);
                    } else {
                        change.from = from.clone();
                        self.verified_move(request, index, change);
                    }
                    return;
                }
                Err(error) => {
                    self.notices.insert(
                        Scope {
                            project: destination.clone(),
                            provider: Provider::OpenCode,
                        },
                        error,
                    );
                }
                _ => {}
            }
        }
        self.sessions[index].relocation = Relocation::Settled(*observed);
    }

    pub(super) fn resume_moved(&mut self, request: u64, index: usize, change: OpenCodeMove) {
        let session = &mut self.sessions[index];
        if session.finish_resume(request) && request > session.relocation.request() {
            self.verified_move(request, index, change);
        }
    }

    fn verified_move(&mut self, request: u64, index: usize, change: OpenCodeMove) {
        let unopened_local = checkout_id(&change.from.scope.project).is_none()
            && !change.linked_worktree
            && !self.has_open_checkout(&change.project.path);
        let session = &mut self.sessions[index];
        if change.from.scope.provider != Provider::OpenCode
            || session.key().as_ref() != Some(&change.from)
            || change.project.path == change.from.scope.project
        {
            session.error = Some("Provider returned a different session location".into());
            return;
        }
        session.pause_queue();
        if unopened_local {
            session.detach_shells(&mut self.services);
            session.error = Some(format!(
                "This OpenCode session is now in '{}'. Open that directory and refresh sessions to reconnect.",
                change.project.path
            ));
            session.relocation = Relocation::Settled(request);
            return;
        }
        session.relocation = Relocation::Verified { change, request };
    }

    pub(super) fn finish_relocation(&mut self, index: usize) {
        let session = &self.sessions[index];
        if let Relocation::RefreshAfterMutation(request) = session.relocation {
            if !session.submitting() && !session.rewinding() {
                self.sessions[index].relocation = Relocation::Settled(request);
                self.refresh(index);
            }
            return;
        }
        let Relocation::Verified { change, request } = &self.sessions[index].relocation else {
            return;
        };

        if self
            .pending
            .values()
            .any(|pending| pending.blocks_relocation(index, &change.from))
        {
            return;
        }
        let request = *request;
        let Relocation::Verified { mut change, .. } = std::mem::replace(
            &mut self.sessions[index].relocation,
            Relocation::Settled(request),
        ) else {
            unreachable!()
        };
        if self.sessions[index].forgotten()
            || self.sessions[index].key().as_ref() != Some(&change.from)
        {
            return;
        }
        let remote = checkout_id(&change.from.scope.project).is_some();
        if remote {
            match self.remote_move_project(&change) {
                Ok(project) => change.project.path = project,
                Err(error) => {
                    let session = &mut self.sessions[index];
                    session.detach_shells(&mut self.services);
                    session.error = Some(error);
                    return;
                }
            }
        } else if checkout_id(&change.project.path).is_some() {
            return;
        }
        let open = self.has_open_checkout(&change.project.path);
        if remote && !open {
            return;
        }
        if self.closed_since(&change.project.path, request)
            || (!open
                && (!change.linked_worktree
                    || self.closed_since(&change.from.scope.project, request)))
        {
            return;
        }
        let source_open = self.project_is_open(&change.from.scope.project);
        // A Git-verified checkout can inherit a project, never a scratch directory.
        if !open && !self.sessions[index].unbound {
            let root = self.group_path(&change.from.scope.project).to_owned();
            self.project_roots.insert(change.project.path.clone(), root);
        }

        self.pending
            .retain(|_, pending| !pending.location_read(index));
        let session = &mut self.sessions[index];
        session.detach_shells(&mut self.services);
        // The provider has already moved the session, so cancel cleanup at its destination.
        self.worktree_lifecycle
            .guard
            .mark_busy(&change.project.path);
        session.scope.project.clone_from(&change.project.path);
        let promoted = session.promote_relocated_chat();
        session.observe_archive(change.archived, request);
        session.cancel_history_read();
        session.error = None;
        session.details = None;
        session.inbox.revision += 1;
        session.completion_generation += 1;
        session.pause_queue();
        let scope = session.scope.clone();
        self.remembered.retain(|_, remembered| *remembered != index);
        self.remembered_checkouts
            .retain(|_, remembered| *remembered != index);
        let visible = open || source_open || promoted;
        if !open && visible {
            self.projects.push(change.project);
        }
        self.remember_session_project(index);
        self.refresh(index);
        self.refresh_choices_for(scope.clone());
        self.detail_queue.push(index);
        if visible {
            self.task(Task::Git {
                project: scope.project,
            });
        }
    }

    /// Older versions saved the verified directory but kept the General flag.
    /// Repair only the existing local owner; never infer a move from a listing.
    pub(super) fn reconcile_relocated_chat(&mut self, index: usize, request: u64) {
        let session = &self.sessions[index];
        if !session.unbound
            || request <= session.relocation.request()
            || self.closed_since(&session.scope.project, request)
            || !self.project_is_open(&session.scope.project)
        {
            return;
        }
        if self.sessions[index].promote_relocated_chat() {
            self.remember_session_project(index);
        }
    }
}

impl Pending {
    pub(super) fn location_read(&self, index: usize) -> bool {
        matches!(self,
            Self::Resume(i) | Self::History(i) | Self::Details(i)
            | Self::BackgroundTasks(i, _) | Self::Shells(i, _) | Self::ShellHistory(i, _) | Self::Inbox(i, _) if *i == index)
            || matches!(self, Self::VerifyOpenCodeMove(i) if *i == index)
    }

    fn blocks_relocation(&self, index: usize, key: &SessionKey) -> bool {
        match self {
            Self::Fork(
                super::fork::Request::Create { index: i, .. }
                | super::fork::Request::Rewind { index: i, .. }
                | super::fork::Request::Restore { index: i, .. },
            )
            | Self::ConversationControl(i, _, _) => *i == index,
            Self::Enqueue(i, _)
            | Self::Steer(i)
            | Self::RemoveQueued(i, _)
            | Self::Control(i)
            | Self::Generate(i)
            | Self::RegenerateTitle(i)
            | Self::Archive(i)
            | Self::DeleteSession(i)
            | Self::Attachment(i, _)
            | Self::Mention { index: i, .. }
            | Self::CheckHandoff(i)
            | Self::Start(i)
            | Self::Send(i)
            | Self::Cancel(i) => *i == index,
            Self::Request {
                provider,
                project,
                session,
                ..
            } => {
                provider == key.scope.provider.as_str()
                    && project == &key.scope.project
                    && session.as_ref().is_none_or(|id| id == &key.id)
            }
            Self::Task(Task::Shell {
                project,
                session,
                stop: true,
                ..
            }) => project == &key.scope.project && session == &key.id,
            _ => false,
        }
    }
}

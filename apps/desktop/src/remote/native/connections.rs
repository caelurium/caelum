use caelum_core::{
    application::{Command, Event, Runtime, Store, Task, Workspace},
    remote::{
        Host, SshMachine,
        native::{Binding, Client, NativeTarget, Notice, Status, lane, terminal::Launch},
    },
};
use rune::Waker;
use std::collections::BTreeMap;

struct Connection {
    binding: Binding,
    /// The exact saved endpoint this tunnel was opened for. Editing the machine
    /// must never redirect a pending request to the new address.
    ssh: Option<(String, SshMachine)>,
    phase: Phase,
}

enum Phase {
    Live(LiveConnection),
    StartFailed {
        status: Status,
        announced: bool,
    },
    Fixture(Status),
    #[cfg(test)]
    TestConnecting {
        reads: Vec<(u64, Command)>,
    },
}

struct LiveConnection {
    client: Client,
    state: LiveState,
}

enum LiveState {
    Connecting { reads: Vec<(u64, Command)> },
    Connected,
    Disconnected(Status),
}

impl Connection {
    fn status(&self) -> &Status {
        match &self.phase {
            Phase::Live(live) => match &live.state {
                LiveState::Connecting { .. } => &Status::Connecting,
                LiveState::Connected => &Status::Connected,
                LiveState::Disconnected(status) => status,
            },
            Phase::StartFailed { status, .. } | Phase::Fixture(status) => status,
            #[cfg(test)]
            Phase::TestConnecting { .. } => &Status::Connecting,
        }
    }

    fn queued(&mut self) -> Vec<(u64, Command)> {
        match &mut self.phase {
            Phase::Live(LiveConnection {
                state: LiveState::Connecting { reads },
                ..
            }) => std::mem::take(reads),
            #[cfg(test)]
            Phase::TestConnecting { reads } => std::mem::take(reads),
            _ => Vec::new(),
        }
    }

    /// A connection belongs to one immutable saved endpoint. Changes to the
    /// address, or forgetting the machine, retire it before it can carry work.
    fn stale(&self, app: &Workspace) -> Option<String> {
        let (machine_id, endpoint) = self.ssh.as_ref()?;
        let checkout_id = lane(&self.binding.project)?.split('/').next()?;
        let checkout = app.remote.saved.checkouts.get(checkout_id)?;
        match checkout.ssh_machine_id() {
            Some(current) if current == machine_id => {}
            Some(_) => return Some("This checkout now uses a different SSH machine.".into()),
            None => return Some("This checkout is no longer a personal SSH machine.".into()),
        }
        let Some(current) = app.remote.saved.ssh_machines.get(machine_id) else {
            return Some("This SSH machine was removed.".into());
        };
        if current.destination != endpoint.destination || current.port != endpoint.port {
            return Some("This SSH machine’s address changed. Reconnect to use it.".into());
        }
        None
    }
}

#[derive(Default)]
pub(crate) struct Connections {
    lanes: BTreeMap<String, Connection>,
    retired: Vec<(String, Notice)>,
}

impl Connections {
    pub(super) fn ensure(&mut self, app: &Workspace, id: &str, wake: Waker) {
        if self.lanes.contains_key(id) {
            return;
        }
        let checkout_id = id.split('/').next().unwrap_or_default();
        let Some(checkout) = app.remote.saved.checkouts.get(checkout_id) else {
            return;
        };
        let Some(target) = checkout.native_target() else {
            return;
        };
        let Ok(binding) = Binding::new(id, &target) else {
            return;
        };
        let runner = id.ends_with("/opencode");
        let ssh_id = checkout.ssh_machine_id();
        let ssh = ssh_id.and_then(|machine_id| {
            app.remote
                .saved
                .ssh_machines
                .get(machine_id)
                .cloned()
                .map(|machine| (machine_id.to_owned(), machine))
        });
        let phase = match &ssh {
            Some((_, machine)) => match Client::start_ssh(
                target,
                runner,
                Store::default_path(),
                machine.clone(),
                move || wake(),
            ) {
                Ok(client) => Phase::Live(LiveConnection {
                    client,
                    state: LiveState::Connecting { reads: Vec::new() },
                }),
                Err(error) => Phase::StartFailed {
                    status: Status::Disconnected(error),
                    announced: false,
                },
            },
            None if ssh_id.is_some() => Phase::StartFailed {
                status: Status::Disconnected("This SSH machine was removed.".into()),
                announced: false,
            },
            None => match Client::start(target, runner, Store::default_path(), move || wake()) {
                Ok(client) => Phase::Live(LiveConnection {
                    client,
                    state: LiveState::Connecting { reads: Vec::new() },
                }),
                Err(error) => Phase::StartFailed {
                    status: Status::Disconnected(error),
                    announced: false,
                },
            },
        };
        self.lanes.insert(
            id.into(),
            Connection {
                binding,
                ssh,
                phase,
            },
        );
    }

    pub(crate) fn status(&self, id: &str) -> Option<&Status> {
        Some(self.lanes.get(id)?.status())
    }

    /// A PTY launch for the exact checkout is only available through its live,
    /// verified SSH master. A local path or disconnected VM must never fall back
    /// to a laptop shell. The inspector terminal calls this when it mounts.
    #[allow(dead_code)]
    pub(crate) fn terminal(&self, project: &str) -> Result<Launch, String> {
        let id = lane(project).ok_or("This checkout does not run on a VM.")?;
        let Some(Connection {
            phase:
                Phase::Live(LiveConnection {
                    client,
                    state: LiveState::Connected,
                }),
            ..
        }) = self.lanes.get(id)
        else {
            return Err("Reconnect to the VM before opening a terminal.".into());
        };
        client.terminal()
    }

    pub(crate) fn retry(&mut self, id: &str) {
        if let Some(Connection {
            phase: Phase::Live(live),
            ..
        }) = self.lanes.get(id)
        {
            live.client.reconnect();
        } else {
            self.lanes.remove(id);
        }
    }

    fn retire(&mut self, id: &str, reason: &str) {
        if let Some(mut connection) = self.lanes.remove(id) {
            for (request, _) in connection.queued() {
                self.retired.push((
                    id.into(),
                    Notice::Event(Box::new(Event::Completed(request, Err(reason.into())))),
                ));
            }
        }
        self.retired.push((
            id.into(),
            Notice::Status(Status::Disconnected(reason.into())),
        ));
    }

    pub(crate) fn submit(
        &mut self,
        local: &mut Runtime,
        app: &Workspace,
        wake: Option<Waker>,
        request: u64,
        mut command: Command,
    ) -> Result<(), String> {
        let Some(owner) = Binding::owner(&mut command) else {
            return local.submit(request, command);
        };
        let Some(id) = lane(owner) else {
            if owner.starts_with("ssh://") {
                return Err("This action has an invalid SSH scope.".into());
            }
            return local.submit(request, command);
        };
        let checkout = id.split('/').next().unwrap_or_default();
        if id.ends_with("/opencode")
            && !app
                .remote
                .saved
                .checkouts
                .get(checkout)
                .is_some_and(|c| c.opencode_runner)
        {
            return Err("This machine is not an OpenCode runner.".into());
        }
        if let Some(connection) = self.lanes.get(id)
            && let Some(reason) = connection.stale(app)
        {
            self.retire(id, &reason);
            return Err(reason);
        }
        if !self.lanes.contains_key(id)
            && app.can_open_vm_session(checkout)
            && super::unavailable(app, checkout).is_none()
            && let Some(wake) = wake
        {
            self.ensure(app, id, wake);
        }
        let lane = self
            .lanes
            .get_mut(id)
            .ok_or("Could not connect to the ready machine checkout.")?;
        let command = lane.binding.outgoing(command)?;
        let queueable = matches!(
            &command,
            Command::Choices(_)
                | Command::SetSubagentModel { .. }
                | Command::SetOrchestratorPreset { .. }
                | Command::Start(_, _)
                | Command::Details(_)
                | Command::Resume(_)
                | Command::List(_)
                | Command::ListArchived(_)
                | Command::History(..)
                | Command::CodexControlHistory(..)
                | Command::Export(..)
                | Command::Send(..)
                | Command::Task(
                    Task::AttachPullRequest { .. }
                        | Task::Details { .. }
                        | Task::EncodeImage { .. }
                        | Task::Feedback { .. }
                        | Task::Image { .. }
                        | Task::Merge { .. }
                        | Task::ReviewCache { .. }
                        | Task::ReviewFiles { .. }
                        | Task::SetAutoMerge { .. }
                        | Task::UpdateBranch { .. }
                        | Task::Worktrees { .. }
                        | Task::Directory { .. }
                        | Task::Git { .. }
                        | Task::Diff { .. }
                        | Task::File { .. }
                        | Task::Search { .. }
                        | Task::Discover { .. }
                        | Task::Completions { .. }
                )
        );
        match &mut lane.phase {
            Phase::Live(LiveConnection {
                state: LiveState::Connecting { reads },
                ..
            }) if queueable && reads.len() < 128 => {
                reads.push((request, command));
                Ok(())
            }
            #[cfg(test)]
            Phase::TestConnecting { reads } if queueable && reads.len() < 128 => {
                reads.push((request, command));
                Ok(())
            }
            Phase::Live(LiveConnection {
                client,
                state: LiveState::Connected,
            }) => client.submit(request, command),
            Phase::Live(_) | Phase::StartFailed { .. } | Phase::Fixture(_) => {
                Err("Reconnect to the machine before trying again.".into())
            }
            #[cfg(test)]
            Phase::TestConnecting { .. } => {
                Err("Reconnect to the machine before trying again.".into())
            }
        }
    }

    pub(super) fn drain(&mut self, app: &Workspace) -> Vec<(String, Notice)> {
        let mut batch = std::mem::take(&mut self.retired);
        self.lanes.retain(|id, lane| {
            if let Phase::StartFailed { status, announced } = &mut lane.phase
                && !*announced
            {
                *announced = true;
                batch.push((id.clone(), Notice::Status(status.clone())));
            }
            if let Some(reason) = lane.stale(app) {
                for (request, _) in lane.queued() {
                    batch.push((
                        id.clone(),
                        Notice::Event(Box::new(Event::Completed(request, Err(reason.clone())))),
                    ));
                }
                batch.push((
                    id.clone(),
                    Notice::Status(Status::Disconnected(reason)),
                ));
                return false;
            }
            if let Some(reason) = super::unavailable(app, id.split('/').next().unwrap_or_default()) {
                for (request, _) in lane.queued() {
                    batch.push((
                        id.clone(),
                        Notice::Event(Box::new(Event::Completed(
                            request,
                            Err(reason.reason().into()),
                        ))),
                    ));
                }
                batch.push((
                    id.clone(),
                    Notice::Status(Status::Disconnected(reason.reason().into())),
                ));
                return false;
            }
            if let Phase::Live(live) = &mut lane.phase {
                for notice in live.client.drain() {
                    let notice = match notice {
                        Notice::Event(e) => {
                            let Some(e) = lane.binding.incoming(*e) else {
                                continue;
                            };
                            Notice::Event(Box::new(e))
                        }
                        Notice::Status(status) => {
                            let queued = match std::mem::replace(
                                &mut live.state,
                                match &status {
                                    Status::Connecting => LiveState::Connecting {
                                        reads: Vec::new(),
                                    },
                                    Status::Connected => LiveState::Connected,
                                    Status::Disconnected(_) => {
                                        LiveState::Disconnected(status.clone())
                                    }
                                },
                            ) {
                                LiveState::Connecting { reads } => reads,
                                LiveState::Connected | LiveState::Disconnected(_) => Vec::new(),
                            };
                            match &status {
                                Status::Connected => {
                                    for (request, command) in queued {
                                        if let Err(e) = live.client.submit(request, command) {
                                            batch.push((
                                                id.clone(),
                                                Notice::Event(Box::new(Event::Completed(
                                                    request,
                                                    Err(e),
                                                ))),
                                            ));
                                        }
                                    }
                                }
                                Status::Disconnected(_) => {
                                    for (request, _) in queued {
                                        batch.push((
                                            id.clone(),
                                            Notice::Event(Box::new(Event::Completed(
                                                request,
                                                Err("The machine disconnected before this action was sent."
                                                    .into()),
                                            ))),
                                        ));
                                    }
                                }
                                Status::Connecting => {
                                    if let LiveState::Connecting { reads } = &mut live.state {
                                        *reads = queued;
                                    }
                                }
                            }
                            Notice::Status(status)
                        }
                    };
                    batch.push((id.clone(), notice));
                }
            }
            true
        });
        batch
    }

    pub(crate) fn fixture(&mut self, id: &str, target: NativeTarget, offline: bool) {
        let status = if offline {
            Status::Disconnected(
                if target.machine.host == Host::Ssh {
                    "SSH disconnected. Your draft is saved."
                } else {
                    "VM disconnected. Your draft is saved."
                }
                .into(),
            )
        } else {
            Status::Connected
        };
        self.lanes.insert(
            id.into(),
            Connection {
                binding: Binding::new(id, &target).unwrap(),
                ssh: None,
                phase: Phase::Fixture(status),
            },
        );
    }
}

#[cfg(test)]
#[path = "connections_tests.rs"]
mod tests;

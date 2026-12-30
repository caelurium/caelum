//! Reconcile short-lived OpenCode handles with durable session results.
use super::{Pending, Session, Workspace};
use crate::application::{presentation, Command, Provider, Services, SessionKey, Task, TaskReply};
use crate::opencode::ShellEnd;
use caelum_protocol::OpenCodeBackgroundShell as Shell;
use serde_json::Value;

pub(super) struct Read {
    owner: SessionKey,
    revision: u64,
}

pub(super) struct HistoryRead {
    owner: SessionKey,
    follow_up: bool,
}

impl Session {
    pub fn shell_controls_available(&self) -> bool {
        self.scope.provider == Provider::OpenCode
            && self.interaction_available()
            && self.remote_id.is_some()
            && !self.disconnected
    }

    pub(super) fn shell_started(&mut self, info: &Value) {
        let (Some(id), Some(command), Some(started_at)) = (
            info["shellID"].as_str().or(info["id"].as_str()),
            info["command"].as_str(),
            info["time"]["started"]
                .as_u64()
                .or(info["time"]["created"].as_u64()),
        ) else {
            return;
        };
        if !self.shells.iter().any(|s| s.id == id) && self.conversation.shell_result(id).is_none() {
            self.shell_revision += 1;
            self.shells.push(Shell {
                id: id.into(),
                command: command.into(),
                started_at,
            });
        }
    }

    pub(super) fn detach_shells(&mut self, services: &mut Services) {
        self.background_tasks.clear();
        self.background_dirty = false;
        if let Some(owner) = self.key() {
            for shell in self.shells.drain(..) {
                services.release_shell(&owner, &shell.id);
            }
        }
        self.shell_revision += 1;
    }

    pub(super) fn retire_shell(
        &mut self,
        services: &mut Services,
        id: &str,
        end: &ShellEnd,
        output: &str,
    ) {
        let Some(position) = self.shells.iter().position(|shell| shell.id == id) else {
            return;
        };
        let shell = self.shells.remove(position);
        let tail = self.key().and_then(|key| services.release_shell(&key, id));
        let output = if output.is_empty() {
            tail.as_deref().unwrap_or_default()
        } else {
            output
        };
        self.conversation.finish_shell(&shell, end, output);
        self.shell_revision += 1;
    }

    pub(super) fn reconcile_shell_history(&mut self, services: &mut Services) {
        let finished: Vec<_> = self
            .shells
            .iter()
            .filter(|shell| self.conversation.shell_result(&shell.id).is_some())
            .map(|shell| shell.id.clone())
            .collect();
        for id in finished {
            self.retire_shell(services, &id, &ShellEnd::Released, "");
        }
    }
}

impl Workspace {
    pub fn refresh_background_tasks(&mut self, index: usize) {
        let session = &self.sessions[index];
        if session.shell_controls_available()
            && !self
                .pending
                .values()
                .any(|p| matches!(p, Pending::BackgroundTasks(i, _) if *i == index))
        {
            let Some(owner) = session.key() else { return };
            self.sessions[index].background_dirty = false;
            self.request(
                Command::BackgroundTasks(owner.clone()),
                Pending::BackgroundTasks(index, owner),
            );
        }
    }

    pub(super) fn shell_owner(&self, project: &str, session: &str, id: &str) -> Option<usize> {
        self.sessions.iter().position(|s| {
            s.scope.project == project
                && s.remote_id.as_deref() == Some(session)
                && s.shell_controls_available()
                && s.shells.iter().any(|shell| shell.id == id)
                && s.conversation.shell_result(id).is_none()
        })
    }

    // Events can arrive after a click but before this frame drains commands.
    pub(super) fn drop_retired_shell_actions(&mut self) {
        self.outgoing.retain(|(request, command)| {
            if let Command::Task(task @ Task::Shell { .. }) = command {
                if !self.services.current(*request, task) {
                    self.pending.remove(request);
                    self.remote.native_requests.remove(request);
                    return false;
                }
            }
            true
        });
    }

    pub(super) fn complete_shell(
        &mut self,
        request: u64,
        task: &Task,
        result: Result<TaskReply, String>,
    ) {
        let Task::Shell {
            project,
            session,
            id,
            stop,
        } = task
        else {
            unreachable!()
        };
        let Some(index) = self.shell_owner(project, session, id) else {
            self.services.finish_slot(task, request);
            return;
        };
        let (end, output) = match result {
            Ok(TaskReply::ShellEnded(end, output)) => (end, output),
            Ok(TaskReply::Shell(output)) if *stop => (
                ShellEnd::Finished {
                    status: "killed".into(),
                    exit: None,
                    signal: None,
                    completed: Some(presentation::now()),
                },
                output,
            ),
            other => {
                self.services.complete(request, task, other);
                return;
            }
        };
        self.sessions[index].retire_shell(&mut self.services, id, &end, &output);
        if matches!(end, ShellEnd::Released) {
            self.recover_shell_results(index);
        }
    }

    /// A missed event must also converge when the reader is collapsed. Stop
    /// automatic reads after an error until the next explicit session refresh.
    pub fn poll_shells(&mut self, index: usize) {
        let session = &mut self.sessions[index];
        session.reconcile_shell_history(&mut self.services);
        if !session.shells.is_empty() && !session.shell_poll_failed && !session.loading() {
            self.request_shells(index);
        }
    }

    pub(super) fn request_shells(&mut self, index: usize) {
        let session = &self.sessions[index];
        if !session.shell_controls_available()
            || self.pending.values().any(|p| {
                matches!(p, Pending::Shells(i, read)
                if *i == index && read.revision == session.shell_revision)
            })
        {
            return;
        }
        if let Some(owner) = session.key() {
            let read = Read {
                owner: owner.clone(),
                revision: session.shell_revision,
            };
            self.request(Command::Shells(owner), Pending::Shells(index, read));
        }
    }

    pub(super) fn complete_shells(
        &mut self,
        index: usize,
        read: Read,
        result: Result<Vec<Shell>, String>,
    ) {
        let session = &mut self.sessions[index];
        if !session.shell_controls_available()
            || session.key().as_ref() != Some(&read.owner)
            || read.revision != session.shell_revision
        {
            return;
        }
        let shells = match result {
            Ok(shells) => shells,
            Err(error) => {
                session.shell_poll_failed = true;
                session.error.get_or_insert(error);
                return;
            }
        };
        session.reconcile_shell_history(&mut self.services);
        let gone: Vec<_> = session
            .shells
            .iter()
            .filter(|old| !shells.iter().any(|shell| shell.id == old.id))
            .map(|old| old.id.clone())
            .collect();
        for id in &gone {
            session.retire_shell(&mut self.services, id, &ShellEnd::Released, "");
        }
        session.shells = shells
            .into_iter()
            .filter(|shell| session.conversation.shell_result(&shell.id).is_none())
            .collect();
        if !gone.is_empty() {
            self.recover_shell_results(index);
        }
    }

    // One bounded latest page for a lost result. Do not resume the session,
    // restart its list poll, or apply unrelated history/activity to a live turn.
    fn recover_shell_results(&mut self, index: usize) {
        let session = &self.sessions[index];
        let Some(owner) = session.key() else { return };
        for pending in self.pending.values_mut() {
            if let Pending::ShellHistory(i, read) = pending {
                if *i == index && read.owner == owner {
                    // This release may postdate the in-flight page's snapshot.
                    read.follow_up = true;
                    return;
                }
            }
        }
        // A concurrent transcript read may be paging backwards or predate the release.
        let read = HistoryRead {
            owner: owner.clone(),
            follow_up: false,
        };
        self.request(
            Command::History(owner, None),
            Pending::ShellHistory(index, read),
        );
    }

    pub(super) fn complete_shell_history(
        &mut self,
        index: usize,
        read: HistoryRead,
        data: &[Value],
    ) {
        let session = &mut self.sessions[index];
        if !session.shell_controls_available() || session.key().as_ref() != Some(&read.owner) {
            return;
        }
        session.conversation.recover_shell_results(data);
        if read.follow_up {
            self.recover_shell_results(index);
        }
    }

    /// `shell.exited` and `shell.deleted` are checkout events without a
    /// session ID. Only an unambiguous, already-owned handle can consume one.
    pub(super) fn shell_event(&mut self, path: &str, method: &str, data: &Value) {
        let Some(id) = data["id"].as_str() else {
            return;
        };
        let mut owners = self.sessions.iter().enumerate().filter(|(_, s)| {
            s.scope.project == path
                && s.shell_controls_available()
                && data["sessionID"]
                    .as_str()
                    .is_none_or(|owner| s.remote_id.as_deref() == Some(owner))
                && (s.shells.iter().any(|shell| shell.id == id)
                    || (method == "shell.exited"
                        && s.conversation
                            .shell_result(id)
                            .is_some_and(|e| e.status() == "unknown")))
        });
        let Some((index, _)) = owners.next() else {
            return;
        };
        if owners.next().is_some() {
            return;
        }
        if method == "shell.exited" {
            // Reuse the session path for notification and transcript timing.
            let ended = serde_json::json!({
                "sessionID": self.sessions[index].remote_id,
                "_event_id": data["_event_id"], "_created": data["_created"],
                "shell": {
                    "id": id, "status": data["status"], "exit": data["exit"],
                    "signal": data["signal"], "time": {"completed":data["_created"]}
                }
            });
            self.provider_event(path, Provider::OpenCode, "session.shell.ended", &ended);
        } else {
            self.sessions[index].retire_shell(&mut self.services, id, &ShellEnd::Released, "");
            self.recover_shell_results(index);
        }
    }
}

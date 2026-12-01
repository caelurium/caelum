use super::{commands, NativeTarget};
use crate::application::{Command, Event, Reply, Task, TaskReply};

/// The saved checkout ID names a Boat account/machine/repository. A VM path alone
/// cannot distinguish two machines (or a local checkout with the same path).
pub fn project_key(checkout: &str) -> String {
    format!("boat://checkout/{checkout}")
}
pub fn checkout_id(project: &str) -> Option<&str> {
    project.strip_prefix("boat://checkout/")?.split('/').next()
}

pub fn lane(project: &str) -> Option<&str> {
    let path = project.strip_prefix("boat://checkout/")?;
    Some(
        path.split_once("/opencode/")
            .map_or(path, |(_, worker)| &path[..path.len() - worker.len() - 1]),
    )
}

pub fn runner_project(project: &str) -> bool {
    lane(project).is_some_and(|p| p.ends_with("/opencode"))
}

pub(crate) fn worker_directory(root: &str, project: &str) -> Option<String> {
    let (_, suffix) = project
        .strip_prefix("boat://checkout/")?
        .split_once("/opencode/")?;
    super::runner::paths::worker_path(root, suffix).ok()
}

pub struct Binding {
    machine: crate::remote::MachineId,
    pub project: String,
    root: String,
}

impl Binding {
    pub fn new(checkout: &str, target: &NativeTarget) -> Result<Self, String> {
        let id = checkout.strip_suffix("/opencode").unwrap_or(checkout);
        if id.is_empty() || id.contains('/') {
            return Err("Invalid VM attachment identity.".into());
        }
        Ok(Self {
            machine: target.machine.clone(),
            project: project_key(checkout),
            root: target.root()?,
        })
    }

    /// Route before consulting the VM allowlist, so unsupported VM commands
    /// can never fall back to the laptop. Global desktop commands have no owner.
    pub fn owner(command: &mut Command) -> Option<&mut String> {
        match command {
            Command::Open(p) => Some(p),
            Command::List(s)
            | Command::ListArchived(s)
            | Command::Choices(s)
            | Command::Start(s, _)
            | Command::Commands(s) => Some(&mut s.project),
            Command::Inbox(k)
            | Command::SwarmAssignment(k, ..)
            | Command::Enqueue(k, ..)
            | Command::RemoveQueued(k, _)
            | Command::Generate(k, _)
            | Command::SideTurn(k, _)
            | Command::RegenerateTitle(k)
            | Command::Rename(k, _)
            | Command::CheckpointFiles(k, ..)
            | Command::Export(k, ..)
            | Command::Rewind { key: k, .. }
            | Command::Shells(k)
            | Command::Archive(k, _)
            | Command::DeleteSession(k)
            | Command::Details(k)
            | Command::Fork(k, _)
            | Command::EditBranch(k, ..)
            | Command::Resume(k)
            | Command::History(k, _)
            | Command::HandoffChat(k)
            | Command::CodexControlHistory(k, _)
            | Command::Send(k, ..)
            | Command::RunOpenCodeCommand(k, ..)
            | Command::Cancel(k)
            | Command::VerifyOpenCodeMove { from: k, .. } => Some(&mut k.scope.project),
            Command::Approve(p, _) => Some(&mut p.project_path),
            Command::Answer(p, _) => Some(&mut p.project_path),
            Command::RecordUsage(_) | Command::Task(Task::Stats { .. }) => None,
            Command::Task(t) => t.project_mut(),
            Command::Remote(
                crate::remote::Operation::Discover(p)
                | crate::remote::Operation::DiscoverHandoff(p)
                | crate::remote::Operation::MatchCheckout(p, ..),
            ) => Some(p),
            Command::Swarm(op) => Some(op.owner_mut()),
            Command::RunCommand { project, .. } | Command::StopCommand { project, .. } => {
                Some(project)
            }
            Command::Remote(_)
            | Command::Notify(_)
            | Command::Sound(_)
            | Command::Load(_)
            | Command::Save(..) => None,
        }
    }

    pub fn outgoing(&self, mut command: Command) -> Result<Command, String> {
        if let Command::Swarm(op) = &command {
            if let crate::application::swarm::Operation::Verify { setup, index, .. } = op.as_ref() {
                if !setup
                    .pool
                    .get(*index)
                    .is_some_and(|r| r.project == self.project && r.machine == self.machine)
                {
                    return Err("Pool verification belongs to another VM.".into());
                }
            }
        }
        self.unbind(Self::owner(&mut command).ok_or("Missing VM command owner.")?)?;
        if let Command::Swarm(op) = &mut command {
            op.map_related(|p| self.unbind(p))?;
        }
        if !commands::admitted(&command, &self.root, runner_project(&self.project)) {
            return Err("This action is not available on the VM checkout.".into());
        }
        if let Command::Task(Task::Worktrees { directory, .. }) = &mut command {
            directory.clear();
        }
        Ok(command)
    }

    fn unbind(&self, path: &mut String) -> Result<(), String> {
        if path == &self.project {
            path.clone_from(&self.root);
            return Ok(());
        }
        if runner_project(&self.project) {
            if let Some(suffix) = path
                .strip_prefix(&self.project)
                .and_then(|p| p.strip_prefix('/'))
            {
                *path = super::runner::paths::worker_path(&self.root, suffix)?;
                return Ok(());
            }
        }
        Err("This command belongs to another checkout.".into())
    }

    fn bind(&self, path: &mut String) -> Result<(), String> {
        if path == &self.root {
            path.clone_from(&self.project);
            return Ok(());
        }
        if runner_project(&self.project) {
            if let Some(s) = super::runner::paths::worker_suffix(&self.root, path) {
                *path = format!("{}/{s}", self.project);
                return Ok(());
            }
        }
        Err("The VM returned a different checkout.".into())
    }

    /// Translate only typed owner fields. Prompt text, paths in tool output and
    /// provider IDs are data and must survive the trip literally.
    pub fn incoming(&self, mut event: Event) -> Option<Event> {
        match &mut event {
            Event::Completed(_, Ok(reply)) => {
                if let Err(e) = self.reply(reply) {
                    if let Event::Completed(_, result) = &mut event {
                        *result = Err(e);
                    }
                }
            }
            Event::Completed(_, Err(_)) => {}
            Event::Checkout(path) => self.bind(path).ok()?,
            Event::SideAnswer(key, ..) => self.bind(&mut key.scope.project).ok()?,
            Event::Branch(b) => self.bind(&mut b.project_path).ok()?,
            Event::Codex(_) if runner_project(&self.project) => return None,
            Event::Codex(e) => self.bind(&mut e.project_path).ok()?,
            Event::Approvals(items) => items.retain_mut(|p| self.bind(&mut p.project_path).is_ok()),
            Event::Questions(items) => items.retain_mut(|p| self.bind(&mut p.project_path).is_ok()),
            Event::OpenCode(e) if runner_project(&self.project) => {
                self.bind(&mut e.project_path).ok()?;
                if let Some(dir) = e.location.as_mut().and_then(|v| v.get_mut("directory")) {
                    let mut path = dir.as_str()?.to_owned();
                    self.bind(&mut path).ok()?;
                    *dir = path.into();
                }
            }
            Event::OpenCode(_)
            | Event::Antigravity(_)
            | Event::UpdateProgress(..)
            | Event::Runner(_) => return None,
        }
        Some(event)
    }

    fn reply(&self, reply: &mut Reply) -> Result<(), String> {
        match reply {
            Reply::Swarm(out) => match &mut **out {
                crate::application::swarm::Outcome::Created { project, key, .. } => {
                    self.bind(&mut project.path)?;
                    self.bind(&mut key.scope.project)?;
                }
                crate::application::swarm::Outcome::Reconnected { key, .. } => {
                    self.bind(&mut key.scope.project)?
                }
                crate::application::swarm::Outcome::Plan { reader, .. } => {
                    if let Some(p) = reader {
                        self.bind(&mut p.path)?;
                    }
                }
                crate::application::swarm::Outcome::Changes(_) => {}
                crate::application::swarm::Outcome::Verified { .. }
                | crate::application::swarm::Outcome::Evidence(_)
                | crate::application::swarm::Outcome::QuestionsSent
                | crate::application::swarm::Outcome::Mail(_)
                | crate::application::swarm::Outcome::NotebookSent
                | crate::application::swarm::Outcome::Handoff(_)
                | crate::application::swarm::Outcome::Confirmation(..) => {}
            },
            Reply::Project(p) => self.bind(&mut p.path)?,
            Reply::Sessions(list) => {
                for s in list {
                    self.bind(&mut s.key.scope.project)?;
                }
            }
            Reply::Session(s) | Reply::Resumed(s, _) => self.bind(&mut s.key.scope.project)?,
            Reply::Forked { source, child } | Reply::EditableBranch { source, child, .. } => {
                self.bind(&mut source.scope.project)?;
                self.bind(&mut child.key.scope.project)?;
            }
            Reply::SessionMoved(_) => {
                return Err("This session moved outside its VM checkout.".into())
            }
            Reply::Task(TaskReply::Git(status, updates)) => {
                self.bind(&mut status.project_path)?;
                if let Some(root) = &mut status.repository_root {
                    self.bind(root)?;
                }
                updates.retain_mut(|u| self.bind(&mut u.project_path).is_ok());
            }
            // Sibling paths reported by Git on a VM are not laptop projects.
            Reply::Task(TaskReply::Worktrees(list)) => *list = None,
            Reply::Task(TaskReply::Worktree(_)) | Reply::Remote(_) | Reply::Snapshot(_) => {
                return Err("Unexpected VM response.".into())
            }
            _ => {}
        }
        Ok(())
    }
}

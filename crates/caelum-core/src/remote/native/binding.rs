use super::{commands, Host, NativeTarget};
use crate::application::{Command, Event, Provider, Reply, Task, TaskReply};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

/// The saved checkout ID names a machine and repository, or a personal SSH
/// machine and physical root. A VM path alone cannot distinguish two machines
/// (or a local checkout with the same path).
pub fn project_key(checkout: &str) -> String {
    let scheme = if checkout.starts_with("ssh-") {
        "ssh"
    } else {
        "boat"
    };
    format!("{scheme}://checkout/{checkout}")
}
pub fn checkout_id(project: &str) -> Option<&str> {
    checkout_path(project)?.split('/').next()
}

fn checkout_path(project: &str) -> Option<&str> {
    project
        .strip_prefix("boat://checkout/")
        .or_else(|| project.strip_prefix("ssh://checkout/"))
}

pub fn lane(project: &str) -> Option<&str> {
    let path = checkout_path(project)?;
    Some(
        path.split_once("/opencode/")
            .map_or(path, |(_, worker)| &path[..path.len() - worker.len() - 1]),
    )
}

pub fn runner_project(project: &str) -> bool {
    lane(project).is_some_and(|p| p.ends_with("/opencode"))
}

/// A Boat worktree shares its VM's lifecycle, but has its own connection.
/// Encode the physical path as one opaque lane component, never a local path.
pub(crate) fn worktree_project(id: &str, root: &str) -> String {
    project_key(&format!(
        "{id}/worktree/{}/opencode",
        URL_SAFE_NO_PAD.encode(root)
    ))
}

pub(crate) fn worktree_root(project: &str) -> Option<String> {
    let path = project.strip_prefix("boat://checkout/")?;
    let (id, encoded) = path.strip_suffix("/opencode")?.split_once("/worktree/")?;
    if id.is_empty() || id.contains('/') || encoded.len() > 5462 {
        return None;
    }
    let root = String::from_utf8(URL_SAFE_NO_PAD.decode(encoded).ok()?).ok()?;
    super::valid_root(&root).then_some(root)
}

pub struct Binding {
    pub project: String,
    root: String,
    host: Host,
}

impl Binding {
    pub fn new(checkout: &str, target: &NativeTarget) -> Result<Self, String> {
        let project = project_key(checkout);
        let id = checkout.strip_suffix("/opencode").unwrap_or(checkout);
        let mut root = target.root()?;
        if id.is_empty() || id.contains('/') {
            root = worktree_root(&project)
                .filter(|_| target.machine.host == Host::Boat)
                .ok_or("Invalid VM attachment identity.")?;
        }
        Ok(Self {
            project,
            root,
            host: target.machine.host,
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
            | Command::SetSubagentModel { scope: s, .. }
            | Command::SetOrchestratorPreset { scope: s, .. }
            | Command::Start(s, _)
            | Command::Commands(s)
            | Command::Skills(s) => Some(&mut s.project),
            Command::Inbox(k)
            | Command::Enqueue(k, ..)
            | Command::RemoveQueued(k, _)
            | Command::Generate(k, _)
            | Command::SessionFocus(k, ..)
            | Command::SideTurn(k, _)
            | Command::RegenerateTitle(k)
            | Command::Rename(k, _)
            | Command::CheckpointFiles(k, ..)
            | Command::Export(k, ..)
            | Command::Rewind { key: k, .. }
            | Command::Shells(k)
            | Command::BackgroundTasks(k)
            | Command::Archive(k, _)
            | Command::DeleteSession(k)
            | Command::Details(k)
            | Command::BranchDetails(k)
            | Command::Fork(k, _)
            | Command::EditBranch(k, ..)
            | Command::Resume(k)
            | Command::Attach(k)
            | Command::History(k, _)
            | Command::HandoffChat(k)
            | Command::CodexControlHistory(k, _)
            | Command::RunCodexCommand(k, _)
            | Command::Send(k, ..)
            | Command::Steer(k, ..)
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
        self.unbind(Self::owner(&mut command).ok_or("Missing remote command owner.")?)?;
        if let Command::VerifyOpenCodeMove { destination, .. } = &mut command {
            self.unbind(destination)?;
        }
        if !commands::admitted(
            &command,
            &self.root,
            runner_project(&self.project),
            self.host,
        ) {
            return Err("This action is not available on this remote checkout.".into());
        }
        if let Command::Task(
            Task::Worktrees { directory, .. } | Task::CreateWorktree { directory, .. },
        ) = &mut command
        {
            directory.clear();
        }
        Ok(command)
    }

    fn unbind(&self, path: &mut String) -> Result<(), String> {
        if path == &self.project {
            path.clone_from(&self.root);
            return Ok(());
        }
        Err("This command belongs to another checkout.".into())
    }

    fn bind(&self, path: &mut String) -> Result<(), String> {
        if path == &self.root {
            path.clone_from(&self.project);
            return Ok(());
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
            Reply::Project(p) => self.bind(&mut p.path)?,
            Reply::Sessions(list) => {
                for s in list {
                    self.bind(&mut s.key.scope.project)?;
                }
            }
            Reply::Session(s) | Reply::Resumed(s, _) | Reply::Attached { summary: s, .. } => {
                self.bind(&mut s.key.scope.project)?
            }
            Reply::Forked { source, child } | Reply::EditableBranch { source, child, .. } => {
                self.bind(&mut source.scope.project)?;
                self.bind(&mut child.key.scope.project)?;
            }
            Reply::SessionMoved(change) => {
                if !runner_project(&self.project)
                    || change.from.scope.provider != Provider::OpenCode
                    || !super::valid_root(&change.project.path)
                {
                    return Err("Invalid remote OpenCode session location.".into());
                }
                self.bind(&mut change.from.scope.project)?;
                // A destination verification owns this root already. A move
                // from Resume still needs a same-machine checkout identity.
                if change.project.path == self.root {
                    self.bind(&mut change.project.path)?;
                }
            }
            Reply::Task(TaskReply::Git(status, updates)) => {
                self.bind(&mut status.project_path)?;
                if let Some(root) = &mut status.repository_root {
                    self.bind(root)?;
                }
                updates.retain_mut(|u| self.bind(&mut u.project_path).is_ok());
            }
            // Only the verified checkout's branch catalogue crosses SSH. A
            // sibling directory must never enter local worktree discovery.
            Reply::Task(TaskReply::SshBranches {
                listing,
                checked_out,
            }) => {
                if self.host != Host::Ssh
                    || !listing.worktrees.is_empty()
                    || !checked_out.values().all(|root| super::valid_root(root))
                {
                    return Err("Unexpected SSH branch response.".into());
                }
                self.bind(&mut listing.project.path)?;
            }
            Reply::Task(TaskReply::Worktrees(list)) => *list = None,
            Reply::Task(TaskReply::SshWorktree(root))
                if self.host != Host::Ssh || !super::valid_root(root) =>
            {
                return Err("Unexpected SSH worktree response.".into())
            }
            Reply::Task(TaskReply::Worktree(_)) | Reply::Remote(_) | Reply::Snapshot(_) => {
                return Err("Unexpected VM response.".into())
            }
            _ => {}
        }
        Ok(())
    }
}

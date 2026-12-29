//! Dispatch checkout operations on the connection that verified the root. Only
//! provider API operations may continue to the shared provider adapters.
mod files;
mod git;
mod worktrees;
use super::{commands, Access};
use crate::application::{Command, Reply, Task, TaskReply};
use caelum_protocol::ProjectSearchMode;

impl Access {
    pub(crate) fn checkout_command(
        &self,
        cmd: &Command,
        branches: &crate::session_branches::SessionBranches,
    ) -> Option<Result<Reply, String>> {
        if !self.live.load(std::sync::atomic::Ordering::Acquire)
            || !commands::admitted(cmd, &self.root, self.runner, self.host_kind())
        {
            return Some(Err("Action outside the current SSH connection.".into()));
        }
        let task = match cmd {
            Command::Open(p) => {
                if self.runner {
                    if p != &self.root {
                        return Some(Err("Action outside the current SSH connection.".into()));
                    }
                    return Some(Ok(Reply::Project(
                        crate::projects::Project::vm_path(p.as_ref()).info(),
                    )));
                }
                return Some(
                    crate::projects::Project::for_provider(p, Some(self))
                        .map(|p| Reply::Project(p.info()))
                        .map_err(|e| e.to_string()),
                );
            }
            // These belong to the runner's authenticated OpenCode API.
            Command::Task(Task::Shell { .. }) => return None,
            Command::Task(Task::Image { source, .. }) if source.starts_with("opencode-media:") => {
                return None;
            }
            Command::Task(t) => t,
            _ => return None,
        };
        let reply = match task {
            Task::Templates { .. } => {
                let root = crate::remote::boat::checkout_quote(&self.root);
                let script = format!(
                    "cd -P {root} && test \"$PWD\" = {root} && {}",
                    crate::templates::remote_read()
                );
                self.io
                    .block_on(self.run(&script, crate::templates::REMOTE_LIMIT, &[0]))
                    .and_then(|data| crate::templates::from_remote(&data))
                    .map(TaskReply::Templates)
            }
            Task::File { path, .. } => self
                .io
                .block_on(self.bytes(path, crate::files::preview::limit(path) as u64))
                .and_then(|(bytes, size)| crate::files::preview::decode(path, bytes, size)),
            Task::HydratePaste { text, .. } => {
                let root = std::path::Path::new(&self.root);
                crate::application::paste::hydrate(
                    root,
                    text,
                    |path| self.io.block_on(self.file(path)).ok(),
                    |link| link.fetch(root, Some(self)),
                )
                .map(TaskReply::Hydrated)
            }
            Task::Directory { path, offset, .. } => self
                .io
                .block_on(self.directory(path, *offset))
                .map(TaskReply::Directory),
            Task::EncodeImage { bytes, .. } => {
                crate::images::data_url(bytes.as_slice()).map(TaskReply::Image)
            }
            Task::Image { source, .. } if source.starts_with("data:image/") => {
                Ok(TaskReply::Image(source.clone()))
            }
            Task::Image { source, .. } => {
                self.io.block_on(self.image(source)).map(TaskReply::Image)
            }
            Task::Search { query, mode, .. } => self
                .io
                .block_on(self.search(query, *mode))
                .map(TaskReply::Search),
            Task::Completions { query, .. } => self
                .io
                .block_on(self.search(query, ProjectSearchMode::Files))
                .map(TaskReply::Search),
            Task::Git { .. } | Task::SwitchBranch { .. } => self
                .io
                .block_on(async {
                    if let Task::SwitchBranch { branch, .. } = task {
                        self.switch_branch(branch).await?;
                    }
                    self.status().await
                })
                .map(|s| {
                    let updates = branches.refresh_checkout(&s);
                    TaskReply::Git(s, updates)
                }),
            Task::Diff { path, .. } => self.io.block_on(self.diff(path)).map(TaskReply::Diff),
            Task::Worktrees { .. } if self.personal_destination().is_some() => {
                self.io.block_on(self.ssh_branches())
            }
            Task::Worktrees { .. } => Ok(TaskReply::Worktrees(None)),
            Task::CreateWorktree { base, branch, .. } => self
                .io
                .block_on(self.add_worktree(base, branch))
                .map(TaskReply::SshWorktree),
            _ => self.github_task(task),
        };
        Some(reply.map(Reply::Task))
    }
}

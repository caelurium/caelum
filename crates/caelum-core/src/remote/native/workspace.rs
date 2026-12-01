//! Dispatch checkout reads on the connection that verified the root. Only
//! provider API operations may continue to the shared provider adapters.
mod files;
mod git;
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
            || !commands::admitted(cmd, &self.root, self.runner)
        {
            return Some(Err("Action outside the current VM connection.".into()));
        }
        let task = match cmd {
            Command::Open(p) => {
                if self.runner {
                    return Some(self.verify_runner_path(p).map(|()| {
                        Reply::Project(crate::projects::Project::vm_path(p.as_ref()).info())
                    }));
                }
                return Some(
                    crate::projects::Project::for_provider(p, Some(self))
                        .map(|p| Reply::Project(p.info()))
                        .map_err(|e| e.to_string()),
                );
            }
            Command::Task(t) => t,
            _ => return None,
        };
        if self.runner && task.project() != self.root {
            return Some(self.worker_files(task.project()).and_then(|worker| {
                worker
                    .checkout_command(cmd, branches)
                    .unwrap_or_else(|| Err("Unsupported worker checkout request.".into()))
            }));
        }
        let reply = match task {
            Task::Templates { .. } => {
                let root = crate::remote::boat::checkout_quote(&self.root);
                let script = format!(
                    "cd -P {root} && test \"$PWD\" = {root} && {}",
                    crate::templates::REMOTE_READ
                );
                self.io
                    .block_on(self.run(&script, crate::templates::REMOTE_LIMIT, &[0]))
                    .and_then(|data| crate::templates::from_remote(&data))
                    .map(TaskReply::Templates)
            }
            Task::File { path, .. } => self.io.block_on(self.file(path)).map(TaskReply::File),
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
            Task::Git { .. } => self.io.block_on(self.status()).map(|s| {
                let updates = branches.refresh_checkout(&s);
                TaskReply::Git(s, updates)
            }),
            Task::Diff { path, .. } => self.io.block_on(self.diff(path)).map(TaskReply::Diff),
            Task::Worktrees { .. } => Ok(TaskReply::Worktrees(None)),
            _ => self.github_task(task),
        };
        Some(reply.map(Reply::Task))
    }
}

use super::{
    auto_merge, cache, checks,
    command::checked_output,
    pull_request::{merge_request, query_details, query_pull_request, update_branch_request},
    review, GitHubError,
};
use crate::{
    application::{Task, TaskReply},
    projects::{Project, ProjectError},
    remote::native::Access,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// The same head-pinned API requests run `gh` in the checkout that owns them.
pub(super) trait Gh {
    fn program(&self) -> &Path;
    fn project(&self, path: &Path) -> Result<Project, ProjectError> {
        Project::open(path)
    }
    fn output(&self, cmd: Command, timeout: Duration) -> Result<Vec<u8>, GitHubError> {
        checked_output(cmd, timeout, None)
    }
    fn output_tail(
        &self,
        cmd: Command,
        timeout: Duration,
        limit: usize,
    ) -> Result<(Vec<u8>, bool), GitHubError> {
        checked_output(cmd, timeout, Some(limit + 1)).map(|bytes| log_tail(bytes, limit))
    }
    fn json_input(
        &self,
        mut cmd: Command,
        input: &serde_json::Value,
        timeout: Duration,
    ) -> Result<Vec<u8>, GitHubError> {
        use std::io::Seek;
        let mut file = tempfile::tempfile()?;
        serde_json::to_writer(&mut file, input)?;
        file.rewind()?;
        cmd.stdin(file);
        self.output(cmd, timeout)
    }
}
impl Gh for Path {
    fn program(&self) -> &Path {
        self
    }
}
impl Gh for PathBuf {
    fn program(&self) -> &Path {
        self
    }
}
impl Gh for Access {
    fn program(&self) -> &Path {
        Path::new("gh")
    }
    fn project(&self, path: &Path) -> Result<Project, ProjectError> {
        Project::for_provider(path, Some(self))
    }
    fn output(&self, cmd: Command, timeout: Duration) -> Result<Vec<u8>, GitHubError> {
        self.gh(cmd.get_args(), timeout, None)
            .map_err(GitHubError::Command)
    }
    fn output_tail(
        &self,
        cmd: Command,
        timeout: Duration,
        limit: usize,
    ) -> Result<(Vec<u8>, bool), GitHubError> {
        self.output(cmd, timeout)
            .map(|bytes| log_tail(bytes, limit))
    }
    fn json_input(
        &self,
        cmd: Command,
        input: &serde_json::Value,
        timeout: Duration,
    ) -> Result<Vec<u8>, GitHubError> {
        self.gh(cmd.get_args(), timeout, Some(&serde_json::to_vec(input)?))
            .map_err(GitHubError::Command)
    }
}

fn log_tail(mut bytes: Vec<u8>, limit: usize) -> (Vec<u8>, bool) {
    let mut start = bytes.len().saturating_sub(limit);
    if start == 0 {
        return (bytes, false);
    }
    while bytes.get(start).is_some_and(|b| b & 0xc0 == 0x80) {
        start += 1;
    }
    bytes.drain(..start);
    (bytes, true)
}

impl Access {
    pub(crate) fn github_task(&self, t: &Task) -> Result<TaskReply, String> {
        let root = Path::new(&self.root);
        let read = Duration::from_secs(10);
        let write = Duration::from_secs(30);
        match t {
            Task::Discover { branch, .. } => {
                query_pull_request(self, root, branch, read).map(TaskReply::Discovered)
            }
            Task::Details { url, .. } | Task::AttachPullRequest { url, .. } => {
                let observed = cache::timestamp();
                query_details(self, root, url, read)
                    .inspect(|details| {
                        if let Some(m) = &self.metadata {
                            m.review(|c| c.save_details(details, observed));
                        }
                    })
                    .map(Box::new)
                    .map(TaskReply::Details)
            }
            Task::ReviewCache { url, .. } => Ok(TaskReply::ReviewCache(
                self.metadata
                    .as_ref()
                    .and_then(|m| m.review(|c| c.load(url)))
                    .flatten()
                    .map(Box::new),
            )),
            Task::ReviewFiles {
                url,
                head,
                base,
                page,
                ..
            } => {
                if let Some(files) = self
                    .metadata
                    .as_ref()
                    .and_then(|m| m.review(|c| c.page(url, head, base, *page)))
                    .flatten()
                {
                    return Ok(TaskReply::ReviewFiles(files));
                }
                review::files(self, root, url, head, base, *page)
                    .inspect(|files| {
                        if let Some(m) = &self.metadata {
                            m.review(|c| c.save_page(url, head, *page, files));
                        }
                    })
                    .map(TaskReply::ReviewFiles)
            }
            Task::Feedback {
                url,
                head,
                kind,
                cursor,
                thread,
                ..
            } => review::feedback::query(
                self,
                root,
                url,
                head,
                *kind,
                cursor.as_deref(),
                thread.as_deref(),
            )
            .map(TaskReply::Feedback),
            Task::Merge {
                url, head, method, ..
            } => merge_request(self, root, url, *method, head, write).map(|()| TaskReply::Done),
            Task::UpdateBranch { url, head, .. } => {
                update_branch_request(self, root, url, head, write).map(|()| TaskReply::Done)
            }
            Task::SetAutoMerge {
                url, head, method, ..
            } => {
                auto_merge::set_auto_merge(self, root, url, head, *method).map(TaskReply::AutoMerge)
            }
            Task::WriteReview {
                url,
                head,
                base,
                action,
                ..
            } => review::write::run(self, root, url, head, base, action)
                .map(TaskReply::ReviewWritten),
            Task::CheckLogs {
                url,
                head,
                check_name,
                details_url,
                ..
            } => checks::check_logs(self, root, url, head, check_name, details_url)
                .map(TaskReply::CheckLogs),
            _ => return Err("Unsupported VM checkout operation.".into()),
        }
        .map_err(|e| e.to_string())
    }
}

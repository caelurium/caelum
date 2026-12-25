//! Scoped files, checkout and head-pinned review coordination. Renderers never
//! own subprocesses, pagination or response admission.
mod completion;
mod requests;
mod review;
mod review_cache;
mod tasks;

pub use review::Review;
pub use tasks::{Task, TaskReply};

use super::{Preferences, ProviderRuntime};
use crate::{files, git::GitClient, github};
use caelum_protocol::*;
use std::collections::{BTreeMap, HashMap, HashSet};

macro_rules! project_field {
    ($task:expr) => {
        match $task {
            Task::Shell { project, .. }
            | Task::Completions { project, .. }
            | Task::Templates { project }
            | Task::ProjectConfig { project }
            | Task::Image { project, .. }
            | Task::EncodeImage { project, .. }
            | Task::Reveal { project, .. }
            | Task::Usage { project, .. }
            | Task::VmChatGptLoginStart { project }
            | Task::VmChatGptLoginPoll { project, .. }
            | Task::Stats { project, .. }
            | Task::AttachPullRequest { project, .. }
            | Task::HydratePaste { project, .. }
            | Task::Directory { project, .. }
            | Task::File { project, .. }
            | Task::Search { project, .. }
            | Task::Git { project }
            | Task::SwitchBranch { project, .. }
            | Task::Diff { project, .. }
            | Task::CheckpointDiff { project, .. }
            | Task::RestoreCheckpoint { project, .. }
            | Task::Worktrees { project, .. }
            | Task::CreateWorktree { project, .. }
            | Task::RemoveWorktree { project, .. }
            | Task::RenameWorktree { project, .. }
            | Task::WorktreeLifecycle { project, .. }
            | Task::PruneMerged { project, .. }
            | Task::Discover { project, .. }
            | Task::Details { project, .. }
            | Task::ReviewCache { project, .. }
            | Task::ReviewFiles { project, .. }
            | Task::Feedback { project, .. }
            | Task::Merge { project, .. }
            | Task::SetAutoMerge { project, .. }
            | Task::UpdateBranch { project, .. }
            | Task::WriteReview { project, .. }
            | Task::CheckLogs { project, .. } => Some(project),
            Task::ImportSettings { .. }
            | Task::Updates
            | Task::Update(_)
            | Task::HostStats
            | Task::InstalledProviders => None,
        }
    };
}

impl Task {
    /// The Files inspector and file attachments share the checkout's bounded readers.
    /// SVG stays on the text path so its source remains available.
    pub fn file_preview(project: &str, path: &str) -> Self {
        // Absolute paths are allowed only through explicitly opened Files tasks.
        // Image tasks also originate in untrusted Markdown.
        if crate::images::is_raster_path(path) && !std::path::Path::new(path).is_absolute() {
            Self::Image {
                project: project.into(),
                source: path.into(),
            }
        } else {
            Self::File {
                project: project.into(),
                path: path.into(),
            }
        }
    }

    pub fn visual_preview(&self) -> bool {
        match self {
            Self::Image { .. } => true,
            Self::File { path, .. } => {
                crate::images::is_raster_path(path) || files::preview::pdf(path)
            }
            _ => false,
        }
    }

    pub fn pdf_preview(&self) -> bool {
        matches!(self, Self::File { path, .. } if files::preview::pdf(path))
    }

    fn mutates_review(&self) -> bool {
        matches!(
            self,
            Self::Merge { .. }
                | Self::SetAutoMerge { .. }
                | Self::UpdateBranch { .. }
                | Self::WriteReview { .. }
        )
    }
    pub fn project(&self) -> &str {
        project_field!(self).map_or("", String::as_str)
    }
    pub(crate) fn project_mut(&mut self) -> Option<&mut String> {
        project_field!(self)
    }
    pub fn review(&self) -> Option<(&str, Option<&str>)> {
        match self {
            Self::Details { url, .. } | Self::ReviewCache { url, .. } => Some((url, None)),
            Self::ReviewFiles { url, head, .. }
            | Self::Feedback { url, head, .. }
            | Self::Merge { url, head, .. }
            | Self::SetAutoMerge { url, head, .. }
            | Self::UpdateBranch { url, head, .. }
            | Self::WriteReview { url, head, .. }
            | Self::CheckLogs { url, head, .. } => Some((url, Some(head))),
            _ => None,
        }
    }
    pub(super) fn slot(&self) -> String {
        let part = match self {
            Self::Shell {
                session, id, stop, ..
            } => format!("shell:{session}:{id}:{stop}"),
            Self::Updates => "updates".into(),
            Self::Update(job) => format!("update-installation:{}", job.id),
            Self::HostStats => "host-stats".into(),
            Self::InstalledProviders => "installed-providers".into(),
            Self::Reveal { path, .. } => format!("reveal:{path}"),
            Self::EncodeImage { .. } => "encode-image".into(),
            Self::Image { source, .. } => format!("image:{source}"),
            Self::Usage { provider, .. } => format!("usage:{}", provider.as_str()),
            Self::VmChatGptLoginStart { project } => {
                format!("vm-chatgpt-login:{project}")
            }
            Self::VmChatGptLoginPoll {
                project,
                attempt_id,
            } => format!("vm-chatgpt-login:{project}:{attempt_id}"),
            Self::Stats { .. } => "stats".into(),
            Self::AttachPullRequest { url, .. } => format!("attach-pr:{url}"),
            Self::HydratePaste { .. } => "hydrate-paste".into(),
            Self::Completions { .. } => "completions".into(),
            Self::Templates { .. } => "templates".into(),
            Self::ProjectConfig { .. } => "project-config".into(),
            Self::Directory { path, .. } => format!("directory:{path}"),
            Self::File { path, .. } => format!("file:{path}"),
            Self::Search { .. } => "search".into(),
            Self::Git { .. } => "git".into(),
            Self::SwitchBranch { .. } => "switch-branch".into(),
            Self::Diff { path, .. } => format!("diff:{path}"),
            Self::CheckpointDiff { .. } => "checkpoint-diff".into(),
            Self::RestoreCheckpoint { .. } => "checkpoint-restore".into(),
            Self::Worktrees { .. } => "worktrees".into(),
            Self::CreateWorktree { .. } => "worktree-create".into(),
            Self::RemoveWorktree { path, .. } => format!("worktree-remove:{path}"),
            Self::RenameWorktree { path, .. } => format!("worktree-rename:{path}"),
            Self::WorktreeLifecycle { .. } => "worktree-lifecycle".into(),
            Self::PruneMerged { .. } => "worktree-prune".into(),
            Self::Discover { branch, .. } => format!("discover:{branch}"),
            Self::Details { url, .. } => format!("details:{url}"),
            Self::ReviewCache { url, .. } => format!("review-cache:{url}"),
            Self::ReviewFiles { url, .. } => format!("files:{url}"),
            Self::Feedback {
                url, kind, thread, ..
            } => format!("feedback:{url}:{kind:?}:{thread:?}"),
            Self::Merge { url, .. }
            | Self::SetAutoMerge { url, .. }
            | Self::UpdateBranch { url, .. }
            | Self::WriteReview { url, .. } => return Self::mutation_slot(self.project(), url),
            Self::CheckLogs {
                url, check_name, ..
            } => format!("check-logs:{url}:{check_name}"),
            Self::ImportSettings { .. } => "settings".into(),
        };
        serde_json::json!([self.project(), part]).to_string()
    }
    fn mutation_slot(project: &str, url: &str) -> String {
        serde_json::json!([project, format!("mutation:{url}")]).to_string()
    }

    pub(super) fn execute(&self, runtime: &ProviderRuntime) -> Result<TaskReply, String> {
        let worktrees = &runtime.worktrees;
        let git = GitClient::new();
        macro_rules! reply {
            ($call:expr, $variant:ident) => {
                $call.map(TaskReply::$variant).map_err(|e| e.to_string())
            };
        }
        match self {
            Self::Templates { project } => {
                crate::templates::load(project).map(TaskReply::Templates)
            }
            Self::ProjectConfig { project } => {
                crate::project_config::load(project).map(TaskReply::ProjectConfig)
            }
            Self::Shell {
                project,
                session,
                id,
                stop,
            } => runtime
                .opencode
                .shell_update(project, session, id, *stop)
                .map(|(output, ended)| match ended {
                    Some(end) => TaskReply::ShellEnded(end, output),
                    None => TaskReply::Shell(output),
                })
                .map_err(|e| e.to_string()),
            Self::Reveal { project, path } => {
                let path = if std::path::Path::new(path).is_absolute() {
                    if crate::remote::native::checkout_id(project).is_some() {
                        return Err("External paths are unavailable for remote checkouts".into());
                    }
                    let target = std::path::PathBuf::from(path);
                    if target
                        .components()
                        .any(|component| matches!(component, std::path::Component::ParentDir))
                    {
                        return Err("Invalid path".into());
                    }
                    target
                } else {
                    let project =
                        crate::projects::Project::open(project).map_err(|e| e.to_string())?;
                    project
                        .resolve_scoped_path(path)
                        .map_err(|e| e.to_string())?
                };
                let status = std::process::Command::new(if cfg!(target_os = "macos") {
                    "open"
                } else {
                    "xdg-open"
                })
                .args(if cfg!(target_os = "macos") {
                    vec!["-R".as_ref(), path.as_os_str()]
                } else {
                    vec![path.as_os_str()]
                })
                .status()
                .map_err(|e| e.to_string())?;
                if !status.success() {
                    return Err("Unable to reveal this path".into());
                }
                Ok(TaskReply::Done)
            }
            Self::EncodeImage { bytes, .. } => {
                crate::images::data_url(bytes.as_slice()).map(TaskReply::Image)
            }
            Self::Image { project, source } => {
                let data = if source.starts_with("data:image/") {
                    source.clone()
                } else if let Some(hash) = source.strip_prefix("opencode-media:") {
                    runtime
                        .opencode
                        .read_image(project, hash)
                        .map_err(|e| e.to_string())?
                } else if source.starts_with("https://") || source.starts_with("http://") {
                    let response = reqwest::blocking::Client::builder()
                        .timeout(std::time::Duration::from_secs(20))
                        .build()
                        .map_err(|e| e.to_string())?
                        .get(source)
                        .send()
                        .and_then(|r| r.error_for_status())
                        .map_err(|e| e.to_string())?;
                    crate::images::data_url(response)?
                } else {
                    files::read_image(project, source)?
                };
                Ok(TaskReply::Image(data))
            }
            Self::Updates => reply!(
                crate::updates::check_for_updates(env!("CARGO_PKG_VERSION")),
                Updates
            ),
            Self::Update(job) => runtime.updates.execute(job).map(TaskReply::Update),
            Self::HostStats => crate::host_stats::sample().map(TaskReply::HostStats),
            Self::InstalledProviders => {
                Ok(TaskReply::InstalledProviders(runtime.installed_providers()))
            }
            Self::Usage { project, provider } => match provider {
                super::Provider::Antigravity => {
                    reply!(runtime.antigravity.usage_limits(project), Usage)
                }
                super::Provider::OpenCode => reply!(runtime.opencode.usage_limits(project), Usage),
                super::Provider::Codex => reply!(runtime.codex.usage_limits(project), Usage),
            },
            Self::VmChatGptLoginStart { project } => {
                if runtime.vm.is_none() {
                    return Err("ChatGPT login is only available on a VM runner.".into());
                }
                runtime
                    .opencode
                    .start_chatgpt_login(project)
                    .map(TaskReply::VmChatGptLogin)
                    .map_err(|error| error.to_string())
            }
            Self::VmChatGptLoginPoll {
                project,
                attempt_id,
            } => {
                if runtime.vm.is_none() {
                    return Err("ChatGPT login is only available on a VM runner.".into());
                }
                runtime
                    .opencode
                    .poll_chatgpt_login(project, attempt_id)
                    .map(TaskReply::VmChatGptLoginStatus)
                    .map_err(|error| error.to_string())
            }
            Self::Stats { project, filter } => {
                let server = crate::remote::native::checkout_id(project)
                    .is_none()
                    .then_some((&runtime.opencode, project.as_str()));
                let (stats, projects) = runtime.usage.stats(server, filter)?;
                Ok(TaskReply::Stats(stats, projects))
            }
            Self::AttachPullRequest { project, url } => {
                reply!(
                    github::pull_request_details(project, url).map(Box::new),
                    Details
                )
            }
            Self::HydratePaste { project, text } => {
                super::paste::local(project, text).map(TaskReply::Hydrated)
            }
            Self::Completions { project, query } => reply!(
                files::search_project(project, query, ProjectSearchMode::Files, false),
                Search
            ),
            Self::Directory {
                project,
                path,
                offset,
            } => reply!(
                files::list_directory(project, path, *offset, 200),
                Directory
            ),
            Self::File { project, path } => files::preview::local(project, path),
            Self::Search {
                project,
                query,
                mode,
            } => reply!(files::search_project(project, query, *mode, false), Search),
            Self::Git { project } => {
                let status = git.repository_status(project).map_err(|e| e.to_string())?;
                let branches = runtime.branches.refresh_checkout(&status);
                Ok(TaskReply::Git(status, branches))
            }
            Self::SwitchBranch { project, branch } => {
                let status = git
                    .switch_branch(project, branch)
                    .map_err(|e| e.to_string())?;
                let branches = runtime.branches.refresh_checkout(&status);
                Ok(TaskReply::Git(status, branches))
            }
            Self::Diff { project, path } => reply!(git.file_diff(project, path), Diff),
            Self::CheckpointDiff { project, tree_oid } => {
                crate::checkpoints::diff_since(project, tree_oid).map(TaskReply::CheckpointDiff)
            }
            Self::RestoreCheckpoint {
                project,
                tree_oid,
                expected_worktree,
                paths,
                edits,
            } => match edits {
                Some(edits) => crate::checkpoints::restore_turn(
                    project,
                    tree_oid,
                    expected_worktree.as_deref(),
                    edits,
                ),
                None => crate::checkpoints::restore_reviewed(
                    project,
                    tree_oid,
                    expected_worktree.as_deref(),
                    paths.as_deref(),
                ),
            }
            .map(TaskReply::CheckpointRestored),
            Self::Worktrees { project, directory } => {
                reply!(worktrees.list(project, directory), Worktrees)
            }
            Self::CreateWorktree {
                project,
                branch,
                base,
                directory,
            } => reply!(worktrees.create(project, branch, base, directory), Worktree),
            Self::RemoveWorktree {
                project,
                path,
                discard,
            } => {
                runtime
                    .codex
                    .ensure_checkout_idle(std::path::Path::new(path))
                    .map_err(|e| e.to_string())?;
                runtime
                    .opencode
                    .ensure_checkout_idle(std::path::Path::new(path))
                    .map_err(|e| e.to_string())?;
                let removed = match worktrees
                    .remove_reviewed(project.as_ref(), path, discard.clone())
                    .map_err(|e| e.to_string())?
                {
                    crate::worktrees::Removal::Confirm(changes) => {
                        return Ok(TaskReply::WorktreeChanges(changes))
                    }
                    crate::worktrees::Removal::Removed(tree) => tree,
                };
                runtime.codex.release_checkout(std::path::Path::new(path));
                runtime
                    .opencode
                    .release_checkout(std::path::Path::new(path));
                Ok(TaskReply::Worktree(removed))
            }
            Self::RenameWorktree {
                project,
                path,
                name,
                ..
            } => reply!(worktrees.rename(project, path, name), Worktree),
            Self::WorktreeLifecycle {
                project,
                managed,
                idle_days,
                activity,
                ..
            } => reply!(
                worktrees.inspect_lifecycle(project, managed, *idle_days, activity),
                WorktreeLifecycle
            ),
            Self::PruneMerged {
                project,
                managed,
                targets,
                automatic,
                guard,
                ..
            } => {
                let guard = guard
                    .clone()
                    .ok_or_else(|| "Worktree cleanup requires an active workspace".to_string())?;
                let codex = runtime.codex.clone();
                let opencode = runtime.opencode.clone();
                let busy = std::sync::Arc::new(move |path: &str| {
                    !guard.is_reserved(path)
                        || guard.busy(path)
                        || codex.ensure_checkout_idle(path.as_ref()).is_err()
                        || opencode.ensure_checkout_idle(path.as_ref()).is_err()
                });
                reply!(
                    worktrees.prune_merged(project, managed, targets, *automatic, busy),
                    WorktreePruned
                )
            }
            Self::Discover { project, branch } => {
                reply!(github::open_pull_request(project, branch), Discovered)
            }
            Self::Details { project, url } => review_cache::details(runtime, project, url)
                .map(Box::new)
                .map(TaskReply::Details),
            Self::ReviewCache { url, .. } => Ok(TaskReply::ReviewCache(
                review_cache::cache(runtime)
                    .and_then(|cache| cache.load(url))
                    .map(Box::new),
            )),
            Self::ReviewFiles {
                project,
                url,
                head,
                base,
                page,
            } => review_cache::files(runtime, project, url, head, base, *page)
                .map(TaskReply::ReviewFiles),
            Self::Feedback {
                project,
                url,
                head,
                kind,
                cursor,
                thread,
            } => reply!(
                github::pull_request_feedback(
                    project,
                    url,
                    head,
                    *kind,
                    cursor.as_deref(),
                    thread.as_deref()
                ),
                Feedback
            ),
            Self::Merge {
                project,
                url,
                head,
                method,
            } => github::merge_pull_request(project, url, *method, head)
                .map(|()| TaskReply::Done)
                .map_err(|e| e.to_string()),
            Self::SetAutoMerge {
                project,
                url,
                head,
                method,
            } => reply!(
                github::set_pull_request_auto_merge(project, url, head, *method),
                AutoMerge
            ),
            Self::UpdateBranch { project, url, head } => {
                github::update_pull_request_branch(project, url, head)
                    .map(|()| TaskReply::Done)
                    .map_err(|e| e.to_string())
            }
            Self::WriteReview {
                project,
                url,
                head,
                base,
                action,
            } => reply!(
                github::write_review(project, url, head, base, action),
                ReviewWritten
            ),
            Self::CheckLogs {
                project,
                url,
                head,
                check_name,
                details_url,
            } => reply!(
                github::pull_request_check_logs(project, url, head, check_name, details_url),
                CheckLogs
            ),
            Self::ImportSettings { path } => Preferences::import_tauri(
                &std::fs::read_to_string(path).map_err(|e| e.to_string())?,
            )
            .map(|preferences| TaskReply::Preferences(Box::new(preferences))),
        }
    }
}

#[derive(Default)]
pub struct Checkout {
    pub shell_output: BTreeMap<(String, String), String>,
    pub usage: HashMap<super::Provider, serde_json::Value>,
    pub stats: Option<OpenCodeStats>,
    pub stats_projects: Vec<OpenCodeStatsProject>,
    pub stats_filter: String,
    pub completions: Option<ProjectSearchResults>,
    pub completion_query: String,
    pub directories: BTreeMap<String, ProjectDirectoryListing>,
    /// Last listing change, independent of background services and other checkouts.
    pub directory_revision: u64,
    pub files: BTreeMap<String, ProjectFileContent>,
    pub binaries: BTreeMap<String, (u64, Vec<u8>)>,
    pub tabs: Vec<String>,
    pub selected_file: Option<String>,
    pub search: Option<ProjectSearchResults>,
    pub search_query: String,
    pub search_mode: Option<ProjectSearchMode>,
    pub git: Option<GitRepositoryStatus>,
    pub diffs: BTreeMap<String, GitFileDiff>,
    pub checkpoint_diff: Option<(String, crate::checkpoints::CheckpointDiff)>,
    pub checkpoint_restored: Option<(String, Vec<String>)>,
    pub worktrees: Option<GitWorktrees>,
    pub ssh_worktrees: BTreeMap<String, String>,
    worktrees_revision: u64,
    pub pull_requests: Vec<GitHubPullRequest>,
    pub project_config: Option<crate::project_config::ProjectConfig>,
    pub project_config_error: Option<String>,
    pub error: Option<String>,
}

struct Discovered {
    url: String,
    request: u64,
}

#[derive(Default)]
pub struct Services {
    pub images: BTreeMap<(String, String), String>,
    pub revision: u64,
    requests: HashMap<String, requests::Slot>,
    branch_error_deadlines: HashMap<String, Option<f64>>,
    pub update: Option<UpdateCheck>,
    pub updater: crate::updates::State,
    pub host: Option<crate::host_stats::HostHistory>,
    pub installed_providers: Option<Vec<super::Provider>>,
    pub checkouts: BTreeMap<String, Checkout>,
    pub reviews: BTreeMap<(String, String), Review>,
    discovered: HashMap<(String, String), Option<Discovered>>,
    merged_pull_requests: HashSet<String>,
}

impl Services {
    pub fn record_discovered_pull_request(
        &mut self,
        project: impl Into<String>,
        branch: impl Into<String>,
        url: impl Into<String>,
    ) {
        self.discovered.insert(
            (project.into(), branch.into()),
            Some(Discovered {
                url: url.into(),
                request: 0,
            }),
        );
    }

    pub fn branch_pull_request(&self, project: &str, branch: &str) -> Option<&GitHubPullRequest> {
        let found = self
            .discovered
            .get(&(project.into(), branch.into()))?
            .as_ref()?;

        let discovered = self
            .checkouts
            .get(project)?
            .pull_requests
            .iter()
            .find(|pr| pr.url == found.url)?;
        let current = self
            .reviews
            .get(&(project.into(), found.url.clone()))
            .filter(|r| r.newer_than(found.request));
        if let Some(review) = current {
            let details = review.details()?;
            if details.state != "OPEN" || details.head_ref_name != branch {
                return None;
            }
            Some(&details.pull_request)
        } else {
            Some(discovered)
        }
    }

    pub(super) fn requested_changes(
        &self,
        project: &str,
        branch: &str,
    ) -> Option<&GitHubPullRequest> {
        let pr = self.branch_pull_request(project, branch)?;
        (pr.review_decision.as_deref() == Some("CHANGES_REQUESTED")).then_some(pr)
    }

    pub(super) fn pull_request_branches<'a>(
        &'a self,
        project: &'a str,
    ) -> impl Iterator<Item = String> + 'a {
        self.discovered
            .keys()
            .filter(move |(path, _)| path == project)
            .map(|(_, branch)| branch.clone())
    }

    /// A listing read from any checkout describes the same repository. Prefer
    /// the newest successful request, even if replies finish out of order.
    pub fn worktrees(&self, project: &str) -> Option<&GitWorktrees> {
        self.checkouts
            .values()
            .filter_map(|checkout| {
                let listing = checkout.worktrees.as_ref()?;
                (listing.project.path == project
                    || listing
                        .worktrees
                        .iter()
                        .any(|tree| tree.project.path == project))
                .then_some((checkout.worktrees_revision, listing))
            })
            .max_by_key(|(revision, _)| *revision)
            .map(|(_, listing)| listing)
    }

    pub fn refresh_review(&mut self, project: &str, url: &str) {
        self.revision += 1;
        let key = (project.into(), url.into());
        let review = self.reviews.entry(key.clone()).or_default();
        review.generation += 1;
        review.clear_files();
        review.clear_feedback();
        self.invalidate_review_reads(&key);
    }
    pub(super) fn start(&mut self, task: &Task, id: u64) {
        if matches!(task, Task::CheckpointDiff { .. }) {
            let checkout = self.checkouts.entry(task.project().into()).or_default();
            checkout.checkpoint_diff = None;
            checkout.checkpoint_restored = None;
        }
        if let Task::SetAutoMerge { project, url, .. } = task {
            self.invalidate_details(project, url);
            self.reviews
                .entry((project.clone(), url.clone()))
                .or_default()
                .notice = None;
        }
        if let Task::Stats { filter, .. } = task {
            let checkout = self.checkouts.entry(task.project().into()).or_default();
            let key = serde_json::to_string(filter).unwrap_or_default();
            if checkout.stats_filter != key {
                checkout.stats = None;
                checkout.stats_filter = key;
            }
        }
        self.start_slot(task, id);
        let checkout = self.checkouts.entry(task.project().into()).or_default();
        if !matches!(
            task,
            Task::Image { .. } | Task::File { .. } | Task::Shell { .. }
        ) {
            checkout.error = None;
        }
    }

    fn invalidate_details(&mut self, project: &str, url: &str) {
        let slot = Task::Details {
            project: project.into(),
            url: url.into(),
        }
        .slot();
        self.requests.remove(&slot);
    }
}

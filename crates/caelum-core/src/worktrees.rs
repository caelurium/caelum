mod branches;
mod command;
mod creation;
mod discovery;
mod labels;
mod lifecycle;
mod removal;
mod status;

#[cfg(test)]
mod base_tests;
#[cfg(test)]
mod ignored_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod removal_tests;
#[cfg(test)]
mod tests;

pub use branches::suggested_branch;
pub(crate) use command::repo_dirs;
pub use creation::destination_preview;
pub(crate) use creation::{slug, BASE_SCRIPT};
pub(crate) use removal::Removal;
pub use removal::WorktreeChanges;
#[cfg(test)]
pub(crate) use tests::{pull_request, Repository as TestRepository};

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use caelum_protocol::{
    GitWorktree, GitWorktrees, WorktreeActivity, WorktreeLifecycle, WorktreeLifecycleSnapshot,
    WorktreePruneReport,
};
use thiserror::Error;

use crate::{
    blocking_actor::BlockingActor,
    projects::{Project, ProjectError},
};

/// Git owns checkout discovery and removal. The application only chooses a
/// destination and remembers how checkouts are grouped in its workspace.
/// Operations block and must run on synchronous background workers.
#[derive(Clone)]
pub struct WorktreeClient {
    paths: WorktreePaths,
    operations: BlockingActor<WorktreePaths>,
}

#[derive(Clone)]
struct WorktreePaths {
    home: PathBuf,
    #[cfg(test)]
    github: Option<PathBuf>,
}

impl WorktreeClient {
    pub fn new(home: PathBuf) -> Self {
        Self::from_paths(WorktreePaths {
            home,
            #[cfg(test)]
            github: None,
        })
    }

    fn from_paths(paths: WorktreePaths) -> Self {
        Self {
            operations: BlockingActor::spawn("caelum-worktrees", paths.clone()),
            paths,
        }
    }

    fn call<T: Send + 'static>(
        &self,
        job: impl FnOnce(&WorktreePaths) -> Result<T, WorktreeError> + Send + 'static,
    ) -> Result<T, WorktreeError> {
        self.operations
            .call(move |paths| job(paths))
            .ok_or(WorktreeError::WorkerStopped)?
    }

    pub fn list(
        &self,
        path: impl AsRef<Path>,
        base_directory: &str,
    ) -> Result<Option<GitWorktrees>, WorktreeError> {
        self.paths.list(path, base_directory)
    }

    pub fn destination(
        &self,
        path: impl AsRef<Path>,
        branch: &str,
        base_directory: &str,
    ) -> Result<PathBuf, WorktreeError> {
        let project = Project::open(path)?;
        let (destination, _) = self.paths.destination(&project, branch, base_directory)?;
        Ok(destination)
    }

    pub fn create(
        &self,
        path: impl AsRef<Path>,
        branch: &str,
        base: &str,
        base_directory: &str,
    ) -> Result<GitWorktree, WorktreeError> {
        let path = path.as_ref().to_owned();
        let (branch, base, directory) = (
            branch.to_owned(),
            base.to_owned(),
            base_directory.to_owned(),
        );
        self.call(move |paths| paths.create(path, &branch, &base, &directory))
    }

    pub fn rename(
        &self,
        project_path: impl AsRef<Path>,
        worktree_path: &str,
        name: &str,
    ) -> Result<GitWorktree, WorktreeError> {
        let project = project_path.as_ref().to_owned();
        let (worktree, name) = (worktree_path.to_owned(), name.to_owned());
        self.call(move |_| labels::rename(&project, &worktree, &name))
    }

    /// Classify Caelum-managed worktrees for merged/closed PR badges, idle
    /// cleanup and the safety guards shown before a batch prune.
    pub fn inspect_lifecycle(
        &self,
        project: &str,
        managed: &BTreeSet<String>,
        idle_days: u32,
        activity: &BTreeMap<String, WorktreeActivity>,
    ) -> Result<WorktreeLifecycleSnapshot, WorktreeError> {
        let project = project.to_owned();
        let managed = managed.clone();
        let activity = activity.clone();
        self.call(move |paths| lifecycle::inspect(paths, &project, &managed, idle_days, &activity))
    }

    /// Remove only targets that still match their merged PR, exact branch and
    /// HEAD, a clean checkout and an idle live agent state. Branches are kept.
    pub fn prune_merged(
        &self,
        project: &str,
        managed: &BTreeSet<String>,
        targets: &[WorktreeLifecycle],
        automatic: bool,
        busy: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    ) -> Result<WorktreePruneReport, WorktreeError> {
        self.prune_merged_guarded(
            project,
            managed,
            targets,
            automatic,
            move |path| busy(path),
            |_| false,
        )
    }

    pub(crate) fn prune_merged_guarded(
        &self,
        project: &str,
        managed: &BTreeSet<String>,
        targets: &[WorktreeLifecycle],
        automatic: bool,
        busy: impl Fn(&str) -> bool + Send + 'static,
        blocked: impl Fn(&str) -> bool + Send + 'static,
    ) -> Result<WorktreePruneReport, WorktreeError> {
        let project = project.to_owned();
        let managed = managed.clone();
        let targets = targets.to_vec();
        self.call(move |paths| {
            lifecycle::prune(
                paths, &project, &managed, &targets, automatic, &busy, &blocked,
            )
        })
    }
}

#[derive(Debug, Error)]
pub enum WorktreeError {
    #[error("Worktree worker stopped.")]
    WorkerStopped,
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("worktree filesystem operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Git: {0}")]
    Git(String),
    #[error("Open a Git checkout to manage worktrees.")]
    NotRepository,
    #[error("Choose an absolute worktree folder without '..' components.")]
    InvalidPath,
    #[error("Enter a valid new Git branch name.")]
    InvalidBranch,
    #[error("The worktree destination already exists: {0}")]
    Occupied(PathBuf),
    #[error("This worktree no longer belongs to the project. Refresh the worktree list.")]
    UnknownWorktree,
    #[error("The original checkout cannot be removed.")]
    MainWorktree,
    #[error("This worktree is locked. Unlock it in Git before removing it.")]
    Locked,
    #[error("The worktree has changed or ignored files. Move or commit them before removing it.")]
    LocalFiles,
    #[error("This worktree changed since you chose to delete it. Review it and try again.")]
    WorktreeChanged,
    #[error("The selected base does not contain this project's directory.")]
    MissingProjectDirectory,
    #[error("Enter a worktree name of 1–100 characters without control characters.")]
    InvalidName,
    #[error("worktree name metadata is invalid: {0}")]
    InvalidLabels(String),
}

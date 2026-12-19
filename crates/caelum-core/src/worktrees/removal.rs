use super::{
    checked, lifecycle, read_labels, repo_dirs, status::Status, try_fast_remove, write_labels,
    GitWorktree, Project, WorktreeClient, WorktreeError, WorktreePaths,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    sync::Arc,
};

/// A manual discard applies only to the checkout that Git inspected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeChanges {
    pub path: String,
    pub branch: Option<String>,
    pub head_oid: String,
    pub ignored_only: bool,
    pub affected_paths: Arc<[String]>,
    pub fingerprint: u64,
}

pub(crate) enum Removal {
    Removed(GitWorktree),
    Confirm(WorktreeChanges),
}

impl WorktreeChanges {
    fn inspect(entry: &GitWorktree, common: &Path) -> Result<Option<Self>, WorktreeError> {
        let path = Path::new(&entry.path);
        if !path.try_exists()? {
            return Ok(None);
        }
        // Git can retain an entry after the original folder has been replaced.
        if entry.prunable.is_some()
            || !path.is_dir()
            || repo_dirs(path)?.is_none_or(|(root, repo)| root != path || repo != common)
        {
            return Err(WorktreeError::UnknownWorktree);
        }
        let status = Status::inspect(path)?;
        if status.is_empty() {
            return Ok(None);
        }
        let (head_oid, branch) = lifecycle::checkout_revision(path)?;
        // Bind the prompt to the Git status and the physical checkout, even when
        // the same branch is checked out again at the same path and revision.
        let mut hash = DefaultHasher::new();
        common.hash(&mut hash);
        status.hash(&mut hash);
        let dir = path.metadata()?;
        dir.created().ok().hash(&mut hash);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            (dir.dev(), dir.ino()).hash(&mut hash);
        }
        Ok(Some(Self {
            path: entry.path.clone(),
            branch,
            head_oid,
            ignored_only: !status.dirty(),
            affected_paths: status.affected_paths()?.into(),
            fingerprint: hash.finish(),
        }))
    }
}

impl WorktreeClient {
    pub fn remove(
        &self,
        project_path: impl AsRef<Path>,
        worktree_path: &str,
    ) -> Result<GitWorktree, WorktreeError> {
        match self.remove_reviewed(project_path.as_ref(), worktree_path, None)? {
            Removal::Removed(tree) => Ok(tree),
            Removal::Confirm(_) => Err(WorktreeError::LocalFiles),
        }
    }

    pub(crate) fn remove_reviewed(
        &self,
        project: &Path,
        worktree: &str,
        discard: Option<WorktreeChanges>,
    ) -> Result<Removal, WorktreeError> {
        let project = project.to_owned();
        let worktree = worktree.to_owned();
        self.operations
            .call(move |paths| paths.remove(&project, &worktree, discard))
            .ok_or(WorktreeError::WorkerStopped)?
    }
}

impl WorktreePaths {
    fn remove(
        &self,
        project_path: &Path,
        worktree_path: &str,
        discard: Option<WorktreeChanges>,
    ) -> Result<Removal, WorktreeError> {
        let project = Project::open(project_path)?;
        let (_, common, worktrees) = self
            .list_entries(&project)?
            .ok_or(WorktreeError::NotRepository)?;
        let entry = worktrees
            .into_iter()
            .find(|entry| entry.path == worktree_path)
            .ok_or(WorktreeError::UnknownWorktree)?;
        if entry.main {
            return Err(WorktreeError::MainWorktree);
        }
        if entry.locked.is_some() {
            return Err(WorktreeError::Locked);
        }

        let path = Path::new(&entry.path);
        match (WorktreeChanges::inspect(&entry, &common)?, discard) {
            (Some(changes), None) => return Ok(Removal::Confirm(changes)),
            (Some(current), Some(reviewed)) if current == reviewed => {
                checked(
                    project.path(),
                    &["worktree", "remove", "--force", "--", &entry.path],
                )?;
            }
            (_, Some(_)) => return Err(WorktreeError::WorktreeChanged),
            (None, None) => {
                if !try_fast_remove(project.path(), path)? {
                    checked(project.path(), &["worktree", "remove", "--", &entry.path])?;
                }
            }
        }
        if let Ok(mut labels) = read_labels(&common) {
            if labels.remove(&entry.path).is_some() {
                let _ = write_labels(&common, &labels);
            }
        }
        Ok(Removal::Removed(entry))
    }
}

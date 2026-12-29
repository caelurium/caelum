use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, OnceLock,
    },
};

use super::{
    command::{checked, checkout_branch, text},
    discovery::Inventory,
    labels, repo_dirs,
    status::Status,
    GitWorktree, Project, WorktreeClient, WorktreeError,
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
        let head = checked(
            path,
            &["rev-parse", "--verify", "--end-of-options", "HEAD^{commit}"],
        )?;
        let branch = checkout_branch(path)?;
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
            head_oid: text(&head).into_owned(),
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
        self.call(move |_| remove(&project, &worktree, discard))
    }
}

fn remove(
    project_path: &Path,
    worktree_path: &str,
    discard: Option<WorktreeChanges>,
) -> Result<Removal, WorktreeError> {
    let project = Project::open(project_path)?;
    let inventory = Inventory::open(&project)?;
    let entry = inventory.linked(worktree_path)?;
    if entry.locked.is_some() {
        return Err(WorktreeError::Locked);
    }

    match (
        WorktreeChanges::inspect(&entry, &inventory.common)?,
        discard,
    ) {
        (Some(changes), None) => return Ok(Removal::Confirm(changes)),
        (Some(current), Some(reviewed)) if current == reviewed => {
            checked(
                project.path(),
                &["worktree", "remove", "--force", "--", &entry.path],
            )?;
        }
        (_, Some(_)) => return Err(WorktreeError::WorktreeChanged),
        (None, None) => {
            if !try_fast_remove(project.path(), &entry.path)? {
                checked(project.path(), &["worktree", "remove", "--", &entry.path])?;
            }
        }
    }
    if let Ok(mut labels) = labels::read(&inventory.common) {
        if labels.remove(&entry.path).is_some() {
            let _ = labels::write(&inventory.common, &labels);
        }
    }
    Ok(Removal::Removed(entry))
}

fn trash_cleanup_sender() -> &'static mpsc::Sender<(PathBuf, PathBuf)> {
    static CLEANUP: OnceLock<mpsc::Sender<(PathBuf, PathBuf)>> = OnceLock::new();
    CLEANUP.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<(PathBuf, PathBuf)>();
        let _ = std::thread::Builder::new()
            .name("caelum-worktree-cleanup".into())
            .spawn(move || {
                while let Ok((staged, trash_root)) = receiver.recv() {
                    let _ = fs::remove_dir_all(&staged);
                    let _ = fs::remove_dir(&trash_root);
                }
            });
        sender
    })
}

/// Stage a clean worktree into a same-filesystem sibling trash folder so
/// `git worktree remove` only unregisters this checkout and recursive deletion runs off
/// the worktree actor. The caller has checked local files; submodules fall back to Git.
fn try_fast_remove(project: &Path, path: &str) -> Result<bool, WorktreeError> {
    static TRASH_COUNTER: AtomicU64 = AtomicU64::new(0);
    let worktree = Path::new(path);
    if !worktree.is_dir() || worktree.join(".gitmodules").exists() {
        return Ok(false);
    }
    let Some(parent) = worktree.parent() else {
        return Ok(false);
    };
    let trash_root = parent.join(".caelum-trash");
    if fs::create_dir_all(&trash_root).is_err() {
        return Ok(false);
    }
    let name = worktree
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("worktree");
    let staged = trash_root.join(format!(
        "{}-{}-{}",
        std::process::id(),
        TRASH_COUNTER.fetch_add(1, Ordering::Relaxed),
        name
    ));
    if fs::rename(worktree, &staged).is_err() {
        let _ = fs::remove_dir(&trash_root);
        return Ok(false);
    }
    if let Err(error) = checked(project, &["worktree", "remove", "--", path]) {
        let _ = fs::rename(&staged, worktree);
        let _ = fs::remove_dir(&trash_root);
        return Err(error);
    }
    let _ = trash_cleanup_sender().send((staged, trash_root));
    Ok(true)
}

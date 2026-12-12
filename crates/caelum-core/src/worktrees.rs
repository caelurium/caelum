mod branches;
mod lifecycle;
#[cfg(test)]
mod removal_tests;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    process::{Command, Output},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, OnceLock,
    },
};

use caelum_protocol::{
    GitWorktree, GitWorktrees, ProjectInfo, WorktreeActivity, WorktreeLifecycle,
    WorktreeLifecycleSnapshot, WorktreePruneReport,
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
        let paths = WorktreePaths {
            home,
            #[cfg(test)]
            github: None,
        };
        Self {
            operations: BlockingActor::spawn("caelum-worktrees", paths.clone()),
            paths,
        }
    }

    #[cfg(test)]
    fn with_github(home: PathBuf, github: PathBuf) -> Self {
        let paths = WorktreePaths {
            home,
            github: Some(github),
        };
        Self {
            operations: BlockingActor::spawn("caelum-worktrees", paths.clone()),
            paths,
        }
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
        self.paths.destination(path, branch, base_directory)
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
        self.operations
            .call(move |paths| paths.create(path, &branch, &base, &directory))
            .ok_or(WorktreeError::WorkerStopped)?
    }

    pub fn remove(
        &self,
        project_path: impl AsRef<Path>,
        worktree_path: &str,
    ) -> Result<GitWorktree, WorktreeError> {
        let project = project_path.as_ref().to_owned();
        let worktree = worktree_path.to_owned();
        self.operations
            .call(move |paths| paths.remove(project, &worktree))
            .ok_or(WorktreeError::WorkerStopped)?
    }

    pub fn rename(
        &self,
        project_path: impl AsRef<Path>,
        worktree_path: &str,
        name: &str,
    ) -> Result<GitWorktree, WorktreeError> {
        let project = project_path.as_ref().to_owned();
        let (worktree, name) = (worktree_path.to_owned(), name.to_owned());
        self.operations
            .call(move |paths| paths.rename(project, &worktree, &name))
            .ok_or(WorktreeError::WorkerStopped)?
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
        self.operations
            .call(move |paths| lifecycle::inspect(paths, &project, &managed, idle_days, &activity))
            .ok_or(WorktreeError::WorkerStopped)?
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
        let project = project.to_owned();
        let managed = managed.clone();
        let targets = targets.to_vec();
        self.operations
            .call(move |paths| {
                lifecycle::prune(paths, &project, &managed, &targets, automatic, &busy)
            })
            .ok_or(WorktreeError::WorkerStopped)?
    }
}

impl WorktreePaths {
    fn list_entries(
        &self,
        project: &Project,
    ) -> Result<Option<(PathBuf, PathBuf, Vec<GitWorktree>)>, WorktreeError> {
        let Some((root, common)) = repo_dirs(project.path())? else {
            return Ok(None);
        };
        let prefix = project
            .path()
            .strip_prefix(&root)
            .map_err(|_| WorktreeError::InvalidPath)?;
        let records = checked(project.path(), &["worktree", "list", "--porcelain", "-z"])?;
        let mut worktrees = parse_worktrees(&records, prefix)?;
        let labels = read_labels(&common)?;
        for entry in &mut worktrees {
            entry.label = labels.get(&entry.path).cloned();
        }
        Ok(Some((root, common, worktrees)))
    }

    fn list(
        &self,
        path: impl AsRef<Path>,
        base_directory: &str,
    ) -> Result<Option<GitWorktrees>, WorktreeError> {
        let project = Project::open(path)?;
        let Some((root, common, mut worktrees)) = self.list_entries(&project)? else {
            return Ok(None);
        };
        let primary = worktrees.first().ok_or(WorktreeError::NotRepository)?;
        let group = primary.project.clone();
        let name = Path::new(&primary.path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let storage_directory = self.base_directory(base_directory)?.join(format!(
            "{}-{:016x}",
            slug(&name),
            path_id(&common)
        ));
        let storage_directory = resolved_directory(&storage_directory)
            .to_string_lossy()
            .into_owned();
        let catalog = branches::discover(project.path(), &root, &storage_directory, &worktrees)?;

        for entry in &mut worktrees {
            entry.project.name.clone_from(&group.name);
        }
        Ok(Some(GitWorktrees {
            project: group,
            storage_directory,
            branches: catalog.branches,
            default_base: catalog.default_base,
            suggested_branch: Some(catalog.suggested_branch),
            worktrees,
        }))
    }

    fn destination(
        &self,
        path: impl AsRef<Path>,
        branch: &str,
        base_directory: &str,
    ) -> Result<PathBuf, WorktreeError> {
        let project = Project::open(path)?;
        validate_branch(project.path(), branch)?;
        let listing = self
            .list(project.path(), base_directory)?
            .ok_or(WorktreeError::NotRepository)?;
        Ok(destination_preview(&listing, branch))
    }

    fn create(
        &self,
        path: impl AsRef<Path>,
        branch: &str,
        base: &str,
        base_directory: &str,
    ) -> Result<GitWorktree, WorktreeError> {
        let project = Project::open(path)?;
        let destination = self.destination(project.path(), branch, base_directory)?;

        if destination.symlink_metadata().is_ok() {
            return Err(WorktreeError::Occupied(destination));
        }
        let revision = checked(
            project.path(),
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{base}^{{commit}}"),
            ],
        )?;
        let root = checked(project.path(), &["rev-parse", "--show-toplevel"])?;
        let root = PathBuf::from(text(&root)).canonicalize()?;
        let prefix = project
            .path()
            .strip_prefix(&root)
            .map_err(|_| WorktreeError::InvalidPath)?;
        if !prefix.as_os_str().is_empty() {
            let kind = checked(
                project.path(),
                &[
                    "cat-file",
                    "-t",
                    &format!("{}:{}", text(&revision), prefix.to_string_lossy()),
                ],
            )?;
            if text(&kind) != "tree" {
                return Err(WorktreeError::MissingProjectDirectory);
            }
        }
        let parent = destination.parent().ok_or(WorktreeError::InvalidPath)?;
        fs::create_dir_all(parent)?;
        let destination = parent
            .canonicalize()?
            .join(destination.file_name().ok_or(WorktreeError::InvalidPath)?);
        checked(
            project.path(),
            &[
                "worktree",
                "add",
                "-b",
                branch,
                "--",
                &destination.to_string_lossy(),
                &text(&revision),
            ],
        )?;
        self.list(project.path(), base_directory)?
            .and_then(|listing| {
                listing
                    .worktrees
                    .into_iter()
                    .find(|entry| Path::new(&entry.path) == destination)
            })
            .ok_or(WorktreeError::UnknownWorktree)
    }

    fn remove(
        &self,
        project_path: impl AsRef<Path>,
        worktree_path: &str,
    ) -> Result<GitWorktree, WorktreeError> {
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
        if path.is_dir() && lifecycle::checkout_changes(path)? != (false, false) {
            return Err(WorktreeError::LocalFiles);
        }
        if !try_fast_remove(project.path(), path)? {
            checked(project.path(), &["worktree", "remove", "--", &entry.path])?;
        }
        if let Ok(mut labels) = read_labels(&common) {
            if labels.remove(&entry.path).is_some() {
                let _ = write_labels(&common, &labels);
            }
        }
        Ok(entry)
    }

    fn rename(
        &self,
        project_path: impl AsRef<Path>,
        worktree_path: &str,
        name: &str,
    ) -> Result<GitWorktree, WorktreeError> {
        let project = Project::open(project_path)?;
        let (_, common, worktrees) = self
            .list_entries(&project)?
            .ok_or(WorktreeError::NotRepository)?;
        let mut entry = worktrees
            .into_iter()
            .find(|entry| entry.path == worktree_path)
            .ok_or(WorktreeError::UnknownWorktree)?;
        if entry.main {
            return Err(WorktreeError::MainWorktree);
        }

        let name = validate_worktree_name(name)?;
        let mut labels = read_labels(&common)?;
        let folder = Path::new(&entry.path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        if name == folder {
            labels.remove(&entry.path);
            entry.label = None;
        } else {
            labels.insert(entry.path.clone(), name.clone());
            entry.label = Some(name);
        }
        write_labels(&common, &labels)?;
        Ok(entry)
    }

    fn repo_pull_request_states(
        &self,
        project: &Path,
    ) -> Result<Vec<crate::github::WorktreePullRequest>, crate::github::GitHubError> {
        #[cfg(test)]
        if let Some(github) = &self.github {
            return crate::github::repo_pull_request_states_with_executable(github, project);
        }
        crate::github::repo_pull_request_states(project)
    }

    fn verify_merged_pull_request(
        &self,
        project: &Path,
        number: u64,
        branch: &str,
        head_oid: &str,
    ) -> Result<crate::github::MergedPullRequestCheck, crate::github::GitHubError> {
        #[cfg(test)]
        if let Some(github) = &self.github {
            return crate::github::verify_merged_pull_request_with_executable(
                github, project, number, branch, head_oid,
            );
        }
        crate::github::verify_merged_pull_request(project, number, branch, head_oid)
    }

    fn base_directory(&self, value: &str) -> Result<PathBuf, WorktreeError> {
        let value = value.trim();
        let path = if value.is_empty() {
            self.home.join(".caelum/worktrees")
        } else if value == "~" {
            self.home.clone()
        } else if let Some(relative) = value.strip_prefix("~/") {
            self.home.join(relative)
        } else {
            PathBuf::from(value)
        };
        if !path.is_absolute()
            || path
                .components()
                .any(|part| matches!(part, Component::ParentDir))
        {
            return Err(WorktreeError::InvalidPath);
        }
        Ok(path)
    }
}

fn resolved_directory(path: &Path) -> PathBuf {
    path.canonicalize()
        .unwrap_or_else(|_| match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => resolved_directory(parent).join(name),
            _ => path.to_owned(),
        })
}

fn parse_worktrees(bytes: &[u8], prefix: &Path) -> Result<Vec<GitWorktree>, WorktreeError> {
    let mut entries = Vec::new();
    let mut current: Option<GitWorktree> = None;
    for field in bytes.split(|byte| *byte == 0) {
        let field = std::str::from_utf8(field).map_err(|_| WorktreeError::InvalidPath)?;
        if let Some(path) = field.strip_prefix("worktree ") {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            let directory = Path::new(path).join(prefix);
            let resolved = directory.canonicalize().ok().filter(|directory| {
                directory.is_dir()
                    && Path::new(path)
                        .canonicalize()
                        .is_ok_and(|root| directory.starts_with(root))
            });
            let available = resolved.is_some();
            let directory = resolved.unwrap_or(directory);
            current = Some(GitWorktree {
                path: path.to_owned(),
                project: ProjectInfo {
                    name: directory
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    path: directory.to_string_lossy().into_owned(),
                },
                label: None,
                branch: None,
                main: entries.is_empty(),
                locked: None,
                prunable: None,
                available,
            });
        } else if let Some(entry) = current.as_mut() {
            if let Some(branch) = field.strip_prefix("branch refs/heads/") {
                entry.branch = Some(branch.to_owned());
            }
            if field == "locked" || field.starts_with("locked ") {
                entry.locked = Some(field.strip_prefix("locked ").unwrap_or("").to_owned());
            }
            if field == "prunable" || field.starts_with("prunable ") {
                entry.prunable = Some(field.strip_prefix("prunable ").unwrap_or("").to_owned());
            }
            if field == "bare" {
                return Err(WorktreeError::NotRepository);
            }
        }
    }
    if let Some(entry) = current {
        entries.push(entry);
    }
    Ok(entries)
}

const LABELS_FILE: &str = "caelum-worktree-labels.json";
const TRASH_DIR: &str = ".caelum-trash";
static TRASH_COUNTER: AtomicU64 = AtomicU64::new(0);

fn labels_path(common: &Path) -> PathBuf {
    common.join(LABELS_FILE)
}

fn repo_dirs(project: &Path) -> Result<Option<(PathBuf, PathBuf)>, WorktreeError> {
    let output = git(
        project,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ],
    )?;
    if !output.status.success() {
        if String::from_utf8_lossy(&output.stderr).contains("not a git repository") {
            return Ok(None);
        }
        return Err(command_error(output));
    }
    let text = text(&output.stdout);
    let mut lines = text.lines();
    let root = lines.next().ok_or(WorktreeError::NotRepository)?;
    let common = lines.next().ok_or(WorktreeError::NotRepository)?;
    Ok(Some((
        PathBuf::from(root).canonicalize()?,
        PathBuf::from(common).canonicalize()?,
    )))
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
/// `git worktree prune` finishes immediately and recursive deletion runs off
/// the worktree actor. The caller has checked local files; submodules fall back to Git.
fn try_fast_remove(project: &Path, worktree: &Path) -> Result<bool, WorktreeError> {
    if !worktree.is_dir() || worktree.join(".gitmodules").exists() {
        return Ok(false);
    }
    let Some(parent) = worktree.parent() else {
        return Ok(false);
    };
    let trash_root = parent.join(TRASH_DIR);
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
    if let Err(error) = checked(project, &["worktree", "prune", "--expire=now"]) {
        let _ = fs::rename(&staged, worktree);
        let _ = fs::remove_dir(&trash_root);
        return Err(error);
    }
    let _ = trash_cleanup_sender().send((staged, trash_root));
    Ok(true)
}

fn read_labels(common: &Path) -> Result<BTreeMap<String, String>, WorktreeError> {
    let path = labels_path(common);
    match fs::read(&path) {
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|error| WorktreeError::InvalidLabels(error.to_string())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(error.into()),
    }
}

fn write_labels(common: &Path, labels: &BTreeMap<String, String>) -> Result<(), WorktreeError> {
    let path = labels_path(common);
    if labels.is_empty() {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        return Ok(());
    }
    let temporary = common.join(format!("{LABELS_FILE}.{}.tmp", std::process::id()));
    let data = serde_json::to_vec_pretty(labels)
        .map_err(|error| WorktreeError::InvalidLabels(error.to_string()))?;
    fs::write(&temporary, data)?;
    fs::rename(temporary, path)?;
    Ok(())
}

fn validate_worktree_name(name: &str) -> Result<String, WorktreeError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(WorktreeError::InvalidName);
    }
    Ok(name.to_owned())
}

fn validate_branch(path: &Path, branch: &str) -> Result<(), WorktreeError> {
    if branch.is_empty() || branch.len() > 200 || branch.starts_with('-') {
        return Err(WorktreeError::InvalidBranch);
    }
    let result = git(path, &["check-ref-format", &format!("refs/heads/{branch}")])?;
    if !result.status.success() {
        return Err(WorktreeError::InvalidBranch);
    }
    Ok(())
}

/// Uses the resolved listing, so previews never perform Git or filesystem work.
pub fn destination_preview(listing: &GitWorktrees, branch: &str) -> PathBuf {
    PathBuf::from(&listing.storage_directory).join(slug(branch.trim()))
}

pub fn suggested_branch(listing: &GitWorktrees) -> String {
    if let Some(branch) = &listing.suggested_branch {
        return branch.clone();
    }
    branches::next_suggested_branch(
        |branch| listing.branches.iter().any(|b| b == branch),
        &listing.storage_directory,
        &listing.worktrees,
    )
}

pub(crate) fn slug(value: &str) -> String {
    let result: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(100)
        .collect();
    if result.is_empty() {
        "project".into()
    } else {
        result
    }
}

fn path_id(path: &Path) -> u64 {
    path.as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf29ce484222325, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        })
}

fn git(path: &Path, args: &[&str]) -> Result<Output, WorktreeError> {
    Ok(Command::new("git")
        .current_dir(path)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env("LC_ALL", "C")
        .output()?)
}

fn checked(path: &Path, args: &[&str]) -> Result<Vec<u8>, WorktreeError> {
    let output = git(path, args)?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(command_error(output))
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.strip_suffix(b"\n").unwrap_or(bytes)).into_owned()
}
fn command_error(output: Output) -> WorktreeError {
    WorktreeError::Git(String::from_utf8_lossy(&output.stderr).trim().to_owned())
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
    #[error("The selected base does not contain this project's directory.")]
    MissingProjectDirectory,
    #[error("Enter a worktree name of 1–100 characters without control characters.")]
    InvalidName,
    #[error("worktree name metadata is invalid: {0}")]
    InvalidLabels(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use caelum_protocol::{WorktreeActivity, WorktreeLifecycle, WorktreeLifecycleFlag};
    use serde_json::{json, Value};
    use std::{
        sync::{
            atomic::{AtomicU64, Ordering},
            Arc,
        },
        time::{SystemTime, UNIX_EPOCH},
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn pull_request(number: u64, state: &str, branch: &str, head_oid: &str, fork: bool) -> Value {
        json!({
            "number": number,
            "state": state,
            "headRefName": branch,
            "headRefOid": head_oid,
            "isCrossRepository": fork
        })
    }

    fn revision(path: &Path) -> String {
        text(&checked(path, &["rev-parse", "HEAD"]).unwrap())
    }

    fn commit(path: &Path, message: &str) {
        fs::write(path.join("committed.txt"), message).unwrap();
        checked(path, &["add", "."]).unwrap();
        checked(
            path,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                message,
            ],
        )
        .unwrap();
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis()
            .try_into()
            .unwrap()
    }

    struct Repository {
        directory: PathBuf,
        repo: PathBuf,
        client: WorktreeClient,
    }
    impl Repository {
        fn new() -> Self {
            let directory = std::env::temp_dir().join(format!(
                "caelum-worktrees-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let repo = directory.join("project with spaces");
            fs::create_dir_all(repo.join("src")).unwrap();
            let directory = directory.canonicalize().unwrap();
            checked(&repo, &["init", "-b", "main"]).unwrap();
            fs::write(repo.join("src/file.txt"), "original\n").unwrap();
            checked(&repo, &["add", "."]).unwrap();
            checked(
                &repo,
                &[
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.com",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "initial",
                ],
            )
            .unwrap();
            let client = WorktreeClient::new(directory.join("home"));
            Self {
                directory,
                repo: repo.canonicalize().unwrap(),
                client,
            }
        }

        fn install_github(&mut self, list: &Value, views: &[(u64, Value)]) -> PathBuf {
            let directory = self.directory.join("github");
            fs::create_dir_all(&directory).unwrap();
            fs::write(directory.join("list.json"), list.to_string()).unwrap();
            let mut script = String::from(
                "#!/bin/sh\ncd \"$(dirname \"$0\")\"\ncase \"$*\" in\n  *\"pr list\"*) cat list.json ;;\n  *\"pr view\"*) case \"$3\" in\n",
            );
            for (number, view) in views {
                fs::write(directory.join(format!("{number}.json")), view.to_string()).unwrap();
                script.push_str(&format!("    {number}) cat {number}.json ;;\n"));
            }
            script.push_str("    *) exit 2 ;;\nesac ;;\n  *) exit 1 ;;\nesac\n");
            let executable = directory.join("gh");
            crate::test_support::write_executable(&executable, script);
            self.client = WorktreeClient::with_github(self.directory.join("home"), executable);
            directory
        }
    }
    impl Drop for Repository {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    #[test]
    fn cloned_clients_serialize_creates_with_the_same_destination() {
        let test = Repository::new();
        let (first, second) = std::thread::scope(|scope| {
            let create = || {
                test.client
                    .clone()
                    .create(&test.repo, "feature", "main", "")
            };
            let first = scope.spawn(create);
            let second = scope.spawn(create);
            (first.join().unwrap(), second.join().unwrap())
        });
        let entry = match (first, second) {
            (Ok(entry), Err(WorktreeError::Occupied(path)))
            | (Err(WorktreeError::Occupied(path)), Ok(entry)) => {
                assert_eq!(Path::new(&entry.path), path);
                entry
            }
            results => panic!("expected one successful create and one occupied path: {results:?}"),
        };
        assert!(Path::new(&entry.path).is_dir());
    }

    #[test]
    fn creates_discovers_and_removes_real_worktrees_without_deleting_branches() {
        let test = Repository::new();
        let before = test.client.list(&test.repo, "").unwrap().unwrap();
        assert_eq!(before.worktrees.len(), 1);
        assert_eq!(before.default_base, "main");
        let preview = test
            .client
            .destination(&test.repo, "feature/search", "")
            .unwrap();
        assert!(preview.starts_with(test.directory.join("home/.caelum/worktrees")));
        let entry = test
            .client
            .create(&test.repo, "feature/search", "main", "")
            .unwrap();
        assert_eq!(
            entry.path,
            preview.canonicalize().unwrap().to_string_lossy()
        );
        assert_eq!(
            fs::read_to_string(Path::new(&entry.path).join("src/file.txt")).unwrap(),
            "original\n"
        );
        let from_checkout = test.client.list(&entry.path, "").unwrap().unwrap();
        assert_eq!(from_checkout.default_base, "main");
        assert_eq!(from_checkout.project, before.project);
        assert_eq!(from_checkout.storage_directory, before.storage_directory);
        assert_eq!(from_checkout.worktrees.len(), 2);
        test.client.remove(&test.repo, &entry.path).unwrap();
        assert!(!Path::new(&entry.path).exists());
        checked(
            &test.repo,
            &["rev-parse", "--verify", "refs/heads/feature/search"],
        )
        .unwrap();
        assert_eq!(
            test.client
                .list(&test.repo, "")
                .unwrap()
                .unwrap()
                .worktrees
                .len(),
            1
        );
    }

    #[test]
    fn refuses_dirty_locked_original_and_foreign_checkouts() {
        let test = Repository::new();
        let other = Repository::new();
        let entry = test
            .client
            .create(&test.repo, "feature", "main", "")
            .unwrap();
        let path = Path::new(&entry.path);
        fs::write(path.join("src/file.txt"), "changed").unwrap();
        assert!(test.client.remove(&test.repo, &entry.path).is_err());
        fs::write(path.join("src/file.txt"), "original\n").unwrap();
        fs::write(path.join("unsaved.txt"), "keep").unwrap();
        assert!(test.client.remove(&test.repo, &entry.path).is_err());
        fs::remove_file(path.join("unsaved.txt")).unwrap();
        fs::write(path.join(".gitignore"), "private.tmp\n").unwrap();
        commit(path, "Ignore local scratch file");
        fs::write(path.join("private.tmp"), "keep").unwrap();
        assert!(matches!(
            test.client.remove(&test.repo, &entry.path),
            Err(WorktreeError::LocalFiles)
        ));
        assert_eq!(fs::read(path.join("private.tmp")).unwrap(), b"keep");
        checked(
            &test.repo,
            &["worktree", "lock", "--reason", "in use", &entry.path],
        )
        .unwrap();
        assert!(matches!(
            test.client.remove(&test.repo, &entry.path),
            Err(WorktreeError::Locked)
        ));
        assert!(matches!(
            test.client.remove(&test.repo, &test.repo.to_string_lossy()),
            Err(WorktreeError::MainWorktree)
        ));
        assert!(matches!(
            other.client.remove(&other.repo, &entry.path),
            Err(WorktreeError::UnknownWorktree)
        ));
        assert!(path.is_dir());
    }

    #[test]
    fn renames_worktree_labels_without_changing_branches_or_checkout_paths() {
        let test = Repository::new();
        let entry = test
            .client
            .create(&test.repo, "work/session-1", "main", "")
            .unwrap();
        let renamed = test
            .client
            .rename(&test.repo, &entry.path, "Fix checkout picker")
            .unwrap();

        assert_eq!(renamed.path, entry.path);
        assert_eq!(renamed.branch, entry.branch);
        assert_eq!(renamed.label.as_deref(), Some("Fix checkout picker"));
        let listing = test.client.list(&test.repo, "").unwrap().unwrap();
        assert_eq!(
            listing
                .worktrees
                .iter()
                .find(|tree| tree.path == entry.path)
                .unwrap()
                .label
                .as_deref(),
            Some("Fix checkout picker")
        );

        test.client
            .rename(&test.repo, &entry.path, "work-session-1")
            .unwrap();
        assert_eq!(
            test.client
                .list(&test.repo, "")
                .unwrap()
                .unwrap()
                .worktrees
                .iter()
                .find(|tree| tree.path == entry.path)
                .unwrap()
                .label,
            None
        );
        assert!(Path::new(&entry.path).is_dir());
        assert!(checked(
            &test.repo,
            &["show-ref", "--verify", "refs/heads/work/session-1"]
        )
        .is_ok());
        test.client
            .rename(&test.repo, &entry.path, "Fix checkout picker")
            .unwrap();
        test.client.remove(&test.repo, &entry.path).unwrap();
        let (_, common) = repo_dirs(&test.repo).unwrap().unwrap();
        assert!(!labels_path(&common).exists());
    }

    #[test]
    fn worktree_labels_reject_empty_names_and_the_main_checkout() {
        let test = Repository::new();
        let entry = test
            .client
            .create(&test.repo, "feature", "main", "")
            .unwrap();
        assert!(matches!(
            test.client.rename(&test.repo, &entry.path, " \n "),
            Err(WorktreeError::InvalidName)
        ));
        assert!(matches!(
            test.client
                .rename(&test.repo, &test.repo.to_string_lossy(), "Primary"),
            Err(WorktreeError::MainWorktree)
        ));
    }

    #[test]
    fn validates_names_locations_and_bases_without_overwriting_files() {
        let test = Repository::new();
        for branch in ["", "-force", "../outside", "bad name", "@{-1}"] {
            assert!(test.client.create(&test.repo, branch, "main", "").is_err());
        }
        assert!(test
            .client
            .create(&test.repo, "bad-base", "--help", "")
            .is_err());
        assert!(test
            .client
            .destination(&test.repo, "feature", "relative/path")
            .is_err());
        assert!(test
            .client
            .destination(&test.repo, "feature", "~/../outside")
            .is_err());
        let custom = test.directory.join("custom location");
        let entry = test
            .client
            .create(&test.repo, "feature", "main", &custom.to_string_lossy())
            .unwrap();
        assert!(Path::new(&entry.path).starts_with(custom.canonicalize().unwrap()));
        #[cfg(unix)]
        {
            let alias = test.directory.join("storage alias");
            std::os::unix::fs::symlink(&custom, &alias).unwrap();
            assert_eq!(
                test.client
                    .list(&test.repo, &alias.to_string_lossy())
                    .unwrap()
                    .unwrap()
                    .storage_directory,
                test.client
                    .list(&test.repo, &custom.to_string_lossy())
                    .unwrap()
                    .unwrap()
                    .storage_directory,
            );
        }
        assert!(test
            .client
            .create(&test.repo, "feature", "main", "")
            .is_err());
        let occupied = test.client.destination(&test.repo, "occupied", "").unwrap();
        fs::create_dir_all(&occupied).unwrap();
        fs::write(occupied.join("keep"), "existing").unwrap();
        assert!(matches!(
            test.client.create(&test.repo, "occupied", "main", ""),
            Err(WorktreeError::Occupied(_))
        ));
        assert_eq!(
            fs::read_to_string(occupied.join("keep")).unwrap(),
            "existing"
        );
        assert!(
            !git(&test.repo, &["show-ref", "--verify", "refs/heads/occupied"])
                .unwrap()
                .status
                .success()
        );
    }

    #[test]
    fn separate_clones_have_different_storage_and_subprojects_keep_their_scope() {
        let first = Repository::new();
        let second = Repository::new();
        let a = first.client.list(&first.repo, "").unwrap().unwrap();
        let b = first.client.list(&second.repo, "").unwrap().unwrap();
        assert_ne!(a.storage_directory, b.storage_directory);
        let child = first
            .client
            .create(first.repo.join("src"), "nested", "main", "")
            .unwrap();
        assert_eq!(
            Path::new(&child.project.path),
            Path::new(&child.path).join("src")
        );
        let nested = first.client.list(&child.project.path, "").unwrap().unwrap();
        assert_eq!(Path::new(&nested.project.path), first.repo.join("src"));
        assert_eq!(nested.storage_directory, a.storage_directory);
    }

    #[test]
    fn discovers_external_detached_missing_and_newline_paths() {
        let test = Repository::new();
        let path = test.directory.join("external\ncheckout");
        checked(
            &test.repo,
            &[
                "worktree",
                "add",
                "--detach",
                &path.to_string_lossy(),
                "HEAD",
            ],
        )
        .unwrap();
        let listing = test.client.list(&test.repo, "").unwrap().unwrap();
        let external = listing.worktrees.iter().find(|entry| !entry.main).unwrap();
        assert_eq!(external.branch, None);
        assert_eq!(Path::new(&external.path), path.canonicalize().unwrap());
        fs::remove_dir_all(&path).unwrap();
        let listing = test.client.list(&test.repo, "").unwrap().unwrap();
        let external = listing.worktrees.iter().find(|entry| !entry.main).unwrap();
        assert!(!external.available);
        assert!(external.prunable.is_some());
        test.client.remove(&test.repo, &external.path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn scoped_worktrees_do_not_follow_directories_outside_the_checkout() {
        let test = Repository::new();
        let entry = test
            .client
            .create(&test.repo, "linked", "main", "")
            .unwrap();
        let scoped = Path::new(&entry.path).join("src");
        fs::remove_dir_all(&scoped).unwrap();
        std::os::unix::fs::symlink(test.repo.join("src"), &scoped).unwrap();
        let listing = test
            .client
            .list(test.repo.join("src"), "")
            .unwrap()
            .unwrap();
        let linked = listing.worktrees.iter().find(|entry| !entry.main).unwrap();
        assert!(!linked.available);
        assert_eq!(Path::new(&linked.project.path), scoped);
        assert_ne!(linked.project.path, listing.project.path);

        fs::create_dir(test.repo.join("uncommitted")).unwrap();
        assert!(test
            .client
            .create(test.repo.join("uncommitted"), "missing-scope", "main", "")
            .is_err());
        assert!(!git(
            &test.repo,
            &["show-ref", "--verify", "refs/heads/missing-scope"]
        )
        .unwrap()
        .status
        .success());
    }

    #[test]
    fn lists_unborn_repositories_and_leaves_non_git_folders_alone() {
        let test = Repository::new();
        let empty = test.directory.join("empty");
        fs::create_dir(&empty).unwrap();
        assert!(test.client.list(&empty, "").unwrap().is_none());
        checked(&empty, &["init", "-b", "main"]).unwrap();
        let listing = test.client.list(&empty, "").unwrap().unwrap();
        assert_eq!(listing.worktrees.len(), 1);
        assert!(listing.worktrees[0].available);
        assert_eq!(listing.default_base, "main");
        assert!(test.client.create(&empty, "first", "main", "").is_err());
    }

    #[test]
    fn filters_gone_merged_symref_handoff_and_duplicate_remote_branches() {
        let test = Repository::new();
        let origin = test.directory.join("origin.git");
        checked(
            &test.directory,
            &["init", "--bare", &origin.to_string_lossy()],
        )
        .unwrap();
        checked(
            &test.repo,
            &["remote", "add", "origin", &origin.to_string_lossy()],
        )
        .unwrap();
        checked(&test.repo, &["push", "-u", "origin", "main"]).unwrap();
        checked(&test.repo, &["remote", "set-head", "origin", "main"]).unwrap();

        let commit = |message: &str| {
            checked(
                &test.repo,
                &[
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.com",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-am",
                    message,
                ],
            )
            .unwrap();
        };

        // Already-merged local branch (also tests suggested_branch collision avoidance).
        checked(&test.repo, &["branch", "work/session-1", "main"]).unwrap();
        checked(&test.repo, &["branch", "feat/merged", "main"]).unwrap();

        // Squash-merged / deleted-remote branch ([gone] upstream, unmerged commit).
        checked(&test.repo, &["checkout", "-b", "feat/gone"]).unwrap();
        fs::write(test.repo.join("src/file.txt"), "gone\n").unwrap();
        commit("gone work");
        checked(&test.repo, &["push", "-u", "origin", "feat/gone"]).unwrap();
        checked(&test.repo, &["checkout", "main"]).unwrap();
        checked(&test.repo, &["push", "origin", "--delete", "feat/gone"]).unwrap();

        // Active unmerged local branch with matching origin ref (origin ref should deduplicate).
        checked(&test.repo, &["checkout", "-b", "feat/active"]).unwrap();
        fs::write(test.repo.join("src/file.txt"), "active\n").unwrap();
        commit("active work");
        checked(&test.repo, &["push", "-u", "origin", "feat/active"]).unwrap();
        checked(&test.repo, &["checkout", "main"]).unwrap();

        // Remote-only unmerged branch (no local branch -> should remain visible).
        checked(&test.repo, &["checkout", "-b", "feat/teammate"]).unwrap();
        fs::write(test.repo.join("src/file.txt"), "teammate\n").unwrap();
        commit("teammate work");
        checked(&test.repo, &["push", "origin", "feat/teammate"]).unwrap();
        checked(&test.repo, &["checkout", "main"]).unwrap();
        checked(&test.repo, &["branch", "-D", "feat/teammate"]).unwrap();

        // Internal Caelum VM handoff branch on origin.
        checked(
            &test.repo,
            &[
                "checkout",
                "-b",
                "caelum/0de49055-36ee-42b9-9ad0-f7d55624d481",
            ],
        )
        .unwrap();
        fs::write(test.repo.join("src/file.txt"), "handoff\n").unwrap();
        commit("handoff");
        checked(
            &test.repo,
            &[
                "push",
                "origin",
                "caelum/0de49055-36ee-42b9-9ad0-f7d55624d481",
            ],
        )
        .unwrap();
        checked(&test.repo, &["checkout", "main"]).unwrap();
        checked(
            &test.repo,
            &[
                "branch",
                "-D",
                "caelum/0de49055-36ee-42b9-9ad0-f7d55624d481",
            ],
        )
        .unwrap();

        checked(&test.repo, &["fetch", "--prune", "origin"]).unwrap();

        let listing = test.client.list(&test.repo, "").unwrap().unwrap();
        assert_eq!(listing.default_base, "main");
        assert_eq!(listing.branches.first().map(String::as_str), Some("main"));
        assert!(listing.branches.iter().any(|b| b == "feat/active"));
        assert!(listing.branches.iter().any(|b| b == "origin/feat/teammate"));
        assert!(!listing.branches.iter().any(|b| b == "origin"));
        assert!(!listing.branches.iter().any(|b| b == "feat/gone"));
        assert!(!listing.branches.iter().any(|b| b == "feat/merged"));
        assert!(!listing.branches.iter().any(|b| b == "work/session-1"));
        assert!(!listing.branches.iter().any(|b| b == "origin/feat/active"));
        assert!(!listing
            .branches
            .iter()
            .any(|b| b.contains("0de49055-36ee-42b9-9ad0-f7d55624d481")));
        assert_eq!(suggested_branch(&listing), "work/session-2");
    }

    #[test]
    fn classifies_only_managed_worktrees_with_lifecycle_safety_flags() {
        let mut test = Repository::new();
        let merged = test
            .client
            .create(&test.repo, "feature/merged", "main", "")
            .unwrap();
        let dirty = test
            .client
            .create(&test.repo, "feature/dirty", "main", "")
            .unwrap();
        let running = test
            .client
            .create(&test.repo, "feature/running", "main", "")
            .unwrap();
        let unpushed = test
            .client
            .create(&test.repo, "feature/unpushed", "main", "")
            .unwrap();
        let locked = test
            .client
            .create(&test.repo, "feature/locked", "main", "")
            .unwrap();
        let closed = test
            .client
            .create(&test.repo, "feature/closed", "main", "")
            .unwrap();
        let ignored = test
            .client
            .create(&test.repo, "feature/ignored", "main", "")
            .unwrap();
        let custom = test
            .client
            .create(
                &test.repo,
                "feature/custom",
                "main",
                &test.directory.join("custom-storage").to_string_lossy(),
            )
            .unwrap();
        let unmanaged = test.directory.join("unmanaged");
        checked(
            &test.repo,
            &[
                "worktree",
                "add",
                "-b",
                "feature/unmanaged",
                "--",
                &unmanaged.to_string_lossy(),
                "main",
            ],
        )
        .unwrap();

        let managed: BTreeSet<String> = [
            &merged, &dirty, &running, &unpushed, &locked, &closed, &ignored, &custom,
        ]
        .into_iter()
        .map(|entry| entry.path.clone())
        .collect();

        let merged_head = revision(Path::new(&merged.path));
        test.install_github(
            &json!([
                pull_request(41, "MERGED", "feature/merged", &merged_head, false),
                pull_request(
                    42,
                    "CLOSED",
                    "feature/closed",
                    &revision(Path::new(&closed.path)),
                    false
                )
            ]),
            &[],
        );
        fs::write(Path::new(&dirty.path).join("src/file.txt"), "changed\n").unwrap();
        fs::write(Path::new(&ignored.path).join(".gitignore"), "ignored.txt\n").unwrap();
        commit(Path::new(&ignored.path), "ignore local output");
        fs::write(Path::new(&ignored.path).join("ignored.txt"), "keep\n").unwrap();
        commit(Path::new(&unpushed.path), "local work");
        checked(
            &test.repo,
            &["worktree", "lock", "--reason", "test", &locked.path],
        )
        .unwrap();

        let now = now_ms();
        let activity = BTreeMap::from([
            (
                merged.path.clone(),
                WorktreeActivity {
                    last_activity_ms: Some(now - 8 * 86_400_000),
                    ..Default::default()
                },
            ),
            (
                running.path.clone(),
                WorktreeActivity {
                    last_activity_ms: Some(now),
                    busy: true,
                    ..Default::default()
                },
            ),
        ]);
        let snapshot = test
            .client
            .inspect_lifecycle(test.repo.to_str().unwrap(), &managed, 7, &activity)
            .unwrap();
        assert_eq!(snapshot.project, test.repo.to_string_lossy());
        assert_eq!(snapshot.worktrees.len(), managed.len());
        assert!(!snapshot
            .worktrees
            .iter()
            .any(|tree| tree.path == unmanaged.to_string_lossy()));
        assert!(!snapshot
            .worktrees
            .iter()
            .any(|tree| tree.path == test.repo.to_string_lossy()));

        let lifecycle = |branch: &str| {
            snapshot
                .worktrees
                .iter()
                .find(|tree| tree.branch.as_deref() == Some(branch))
                .unwrap()
        };
        let merged = lifecycle("feature/merged");
        assert_eq!(
            merged.flags,
            vec![
                WorktreeLifecycleFlag::Merged,
                WorktreeLifecycleFlag::CleanIdle
            ]
        );
        assert_eq!(merged.pr_number, Some(41));
        assert_eq!(merged.head_oid, merged_head);
        assert!(merged.eligible());

        let dirty = lifecycle("feature/dirty");
        assert!(dirty.flags.contains(&WorktreeLifecycleFlag::Dirty));
        assert!(!dirty.flags.contains(&WorktreeLifecycleFlag::CleanIdle));
        assert!(!dirty.eligible());

        let ignored = lifecycle("feature/ignored");
        assert!(ignored.flags.contains(&WorktreeLifecycleFlag::Ignored));
        assert!(!ignored.flags.contains(&WorktreeLifecycleFlag::Dirty));
        assert!(!ignored.eligible());

        let custom = lifecycle("feature/custom");
        assert!(!custom.flags.contains(&WorktreeLifecycleFlag::Unavailable));

        let running = lifecycle("feature/running");
        assert!(running.flags.contains(&WorktreeLifecycleFlag::Running));
        assert!(!running.flags.contains(&WorktreeLifecycleFlag::CleanIdle));
        assert!(!running.eligible());

        let unpushed = lifecycle("feature/unpushed");
        assert!(unpushed.flags.contains(&WorktreeLifecycleFlag::Unpushed));
        assert!(!unpushed.flags.contains(&WorktreeLifecycleFlag::Dirty));
        assert!(!unpushed.eligible());

        let locked = lifecycle("feature/locked");
        assert!(locked.flags.contains(&WorktreeLifecycleFlag::Locked));
        assert!(!locked.eligible());

        let closed = lifecycle("feature/closed");
        assert_eq!(closed.flags, vec![WorktreeLifecycleFlag::Closed]);
        assert_eq!(closed.pr_number, Some(42));
        assert!(!closed.eligible());
    }

    #[test]
    fn prefers_the_pull_request_for_the_exact_worktree_head() {
        let mut test = Repository::new();
        let entry = test
            .client
            .create(&test.repo, "feature/mixed", "main", "")
            .unwrap();
        let head = revision(Path::new(&entry.path));
        test.install_github(
            &json!([
                pull_request(52, "OPEN", "feature/mixed", &"c".repeat(40), false),
                pull_request(51, "MERGED", "feature/mixed", &head, false)
            ]),
            &[],
        );
        let snapshot = test
            .client
            .inspect_lifecycle(
                test.repo.to_str().unwrap(),
                &BTreeSet::from([entry.path.clone()]),
                30,
                &BTreeMap::new(),
            )
            .unwrap();
        let worktree = snapshot.worktrees.first().unwrap();
        assert_eq!(worktree.branch.as_deref(), Some("feature/mixed"));
        assert_eq!(worktree.pr_number, Some(51));
        assert_eq!(worktree.flags, vec![WorktreeLifecycleFlag::Merged]);
        assert!(worktree.eligible());
    }

    #[test]
    fn prune_merged_rechecks_head_branch_pr_cleanliness_lock_and_busy_state() {
        let mut test = Repository::new();
        fs::write(test.repo.join(".gitignore"), "ignored.txt\n").unwrap();
        commit(&test.repo, "ignore local output");
        let branches = [
            "merged/ok",
            "merged/head",
            "merged/dirty",
            "merged/untracked",
            "merged/ignored",
            "merged/running",
            "merged/closed",
            "merged/fork",
            "merged/locked",
        ];
        let entries: Vec<GitWorktree> = branches
            .iter()
            .map(|branch| test.client.create(&test.repo, branch, "main", "").unwrap())
            .collect();
        let managed: BTreeSet<String> = entries.iter().map(|entry| entry.path.clone()).collect();
        let numbers: Vec<u64> = (101..).take(branches.len()).collect();
        let list: Vec<Value> = entries
            .iter()
            .zip(&numbers)
            .map(|(entry, number)| {
                pull_request(
                    *number,
                    "MERGED",
                    entry.branch.as_deref().unwrap(),
                    &revision(Path::new(&entry.path)),
                    false,
                )
            })
            .collect();
        let views: Vec<(u64, Value)> = list
            .iter()
            .map(|value| (value["number"].as_u64().unwrap(), value.clone()))
            .collect();
        let github = test.install_github(&json!(list), &views);
        let snapshot = test
            .client
            .inspect_lifecycle(test.repo.to_str().unwrap(), &managed, 30, &BTreeMap::new())
            .unwrap();
        assert_eq!(snapshot.worktrees.len(), branches.len());
        assert!(snapshot.worktrees.iter().all(WorktreeLifecycle::eligible));

        let target = |branch: &str| {
            snapshot
                .worktrees
                .iter()
                .find(|tree| tree.branch.as_deref() == Some(branch))
                .unwrap()
        };
        let index = |branch: &str| branches.iter().position(|value| *value == branch).unwrap();
        let path = |branch: &str| PathBuf::from(&target(branch).path);

        commit(&path("merged/head"), "after inspection");
        fs::write(path("merged/dirty").join("src/file.txt"), "dirty\n").unwrap();
        fs::write(
            path("merged/untracked").join("untracked.txt"),
            "untracked\n",
        )
        .unwrap();
        fs::write(path("merged/ignored").join("ignored.txt"), "ignored\n").unwrap();
        checked(
            &test.repo,
            &[
                "worktree",
                "lock",
                "--reason",
                "test",
                &target("merged/locked").path,
            ],
        )
        .unwrap();
        for branch in ["merged/closed", "merged/fork"] {
            let entry = target(branch);
            fs::write(
                github.join(format!("{}.json", numbers[index(branch)])),
                pull_request(
                    entry.pr_number.unwrap(),
                    if branch == "merged/closed" {
                        "CLOSED"
                    } else {
                        "MERGED"
                    },
                    entry.branch.as_deref().unwrap(),
                    &entry.head_oid,
                    branch == "merged/fork",
                )
                .to_string(),
            )
            .unwrap();
        }

        let running = target("merged/running").path.clone();
        let busy: Arc<dyn Fn(&str) -> bool + Send + Sync> = Arc::new(move |path| path == running);
        let report = test
            .client
            .prune_merged(
                test.repo.to_str().unwrap(),
                &managed,
                &snapshot.worktrees,
                true,
                busy,
            )
            .unwrap();
        assert!(report.automatic);
        assert_eq!(
            report.removed,
            vec![
                target("merged/ignored").path.clone(),
                target("merged/ok").path.clone(),
            ]
        );
        assert_eq!(report.skipped.len(), branches.len() - 2);
        assert!(!path("merged/ok").exists());
        assert!(!path("merged/ignored").exists());
        for branch in branches
            .iter()
            .filter(|branch| **branch != "merged/ok" && **branch != "merged/ignored")
        {
            assert!(path(branch).is_dir(), "{branch}");
            assert!(report
                .skipped
                .iter()
                .any(|(path, reason)| path == &target(branch).path && !reason.is_empty()));
        }
        let reason = |branch: &str| {
            &report
                .skipped
                .iter()
                .find(|(path, _)| path == &target(branch).path)
                .unwrap()
                .1
        };
        assert!(reason("merged/head").contains("HEAD"));
        assert!(reason("merged/dirty").contains("changes"));
        assert!(reason("merged/untracked").contains("changes"));
        assert!(reason("merged/running").contains("running"));
        assert!(reason("merged/closed").contains("freshly merged"));
        assert!(reason("merged/fork").contains("freshly merged"));
        assert!(reason("merged/locked").contains("locked"));
        for branch in branches {
            checked(
                &test.repo,
                &["show-ref", "--verify", &format!("refs/heads/{branch}")],
            )
            .unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn prune_rejects_symlinked_and_foreign_targets_without_touching_branches() {
        let mut test = Repository::new();
        let entry = test
            .client
            .create(&test.repo, "feature/link", "main", "")
            .unwrap();
        let head = revision(Path::new(&entry.path));
        test.install_github(
            &json!([pull_request(201, "MERGED", "feature/link", &head, false)]),
            &[],
        );
        let snapshot = test
            .client
            .inspect_lifecycle(
                test.repo.to_str().unwrap(),
                &BTreeSet::from([entry.path.clone()]),
                30,
                &BTreeMap::new(),
            )
            .unwrap();
        let target = snapshot.worktrees.first().unwrap().clone();
        assert!(target.eligible());

        let moved = test.directory.join("moved-worktree");
        fs::rename(Path::new(&entry.path), &moved).unwrap();
        std::os::unix::fs::symlink(&moved, Path::new(&entry.path)).unwrap();

        let other = Repository::new();
        let foreign = WorktreeLifecycle {
            path: other.repo.to_string_lossy().into_owned(),
            branch: Some("main".into()),
            head_oid: revision(&other.repo),
            pr_number: Some(202),
            flags: vec![WorktreeLifecycleFlag::Merged],
        };
        let busy: Arc<dyn Fn(&str) -> bool + Send + Sync> = Arc::new(|_| false);
        let managed = BTreeSet::from([target.path.clone()]);
        let report = test
            .client
            .prune_merged(
                test.repo.to_str().unwrap(),
                &managed,
                &[target, foreign],
                false,
                busy,
            )
            .unwrap();
        assert!(!report.automatic);
        assert!(report.removed.is_empty());
        assert_eq!(report.skipped.len(), 2);
        assert!(Path::new(&entry.path).is_symlink());
        assert!(moved.is_dir());
        assert!(checked(
            &test.repo,
            &["show-ref", "--verify", "refs/heads/feature/link"]
        )
        .is_ok());
    }
}

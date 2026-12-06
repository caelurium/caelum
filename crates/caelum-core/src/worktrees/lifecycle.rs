use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use caelum_protocol::{
    GitWorktree, WorktreeActivity, WorktreeLifecycle, WorktreeLifecycleFlag,
    WorktreeLifecycleSnapshot, WorktreePruneReport,
};

use crate::{github::WorktreePullRequestState, projects::Project};

use super::{
    checked, command_error, git, read_labels, repo_dirs, text, write_labels, WorktreeError,
    WorktreePaths,
};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// Classify every worktree in this client's persisted Caelum-managed set for
/// this project, regardless of the storage directory used when it was created.
pub(super) fn inspect(
    paths: &WorktreePaths,
    project_path: &str,
    managed: &BTreeSet<String>,
    idle_days: u32,
    activity: &BTreeMap<String, WorktreeActivity>,
) -> Result<WorktreeLifecycleSnapshot, WorktreeError> {
    let project = Project::open(project_path)?;
    let Some((_, common, entries)) = paths.list_entries(&project)? else {
        return Err(WorktreeError::NotRepository);
    };
    let now = now_ms();
    let window = u64::from(idle_days).saturating_mul(DAY_MS);
    let worktrees = entries
        .iter()
        .filter(|entry| !entry.main && managed.contains(&entry.path))
        .map(|entry| classify(paths, entry, &common, now, window, activity))
        .collect();
    Ok(WorktreeLifecycleSnapshot {
        project: project.path().to_string_lossy().into_owned(),
        worktrees,
    })
}

pub(super) fn prune(
    paths: &WorktreePaths,
    project_path: &str,
    managed: &BTreeSet<String>,
    targets: &[WorktreeLifecycle],
    automatic: bool,
    busy: &Arc<dyn Fn(&str) -> bool + Send + Sync>,
) -> Result<WorktreePruneReport, WorktreeError> {
    let project = Project::open(project_path)?;
    let Some((root, common, entries)) = paths.list_entries(&project)? else {
        return Err(WorktreeError::NotRepository);
    };
    let mut labels = read_labels(&common).unwrap_or_default();
    let mut labels_changed = false;
    let mut removed = Vec::new();
    let mut skipped = Vec::new();
    let context = Prune {
        paths,
        project: &project,
        root: &root,
        common: &common,
        managed,
        entries: &entries,
        busy,
    };

    for target in targets {
        match context.target(target) {
            Ok(()) => {
                removed.push(target.path.clone());
                labels_changed |= labels.remove(&target.path).is_some();
            }
            Err(reason) => skipped.push((target.path.clone(), reason)),
        }
    }
    if labels_changed {
        let _ = write_labels(&common, &labels);
    }
    Ok(WorktreePruneReport {
        project: project.path().to_string_lossy().into_owned(),
        removed,
        skipped,
        automatic,
    })
}

struct Prune<'a> {
    paths: &'a WorktreePaths,
    project: &'a Project,
    root: &'a Path,
    common: &'a Path,
    managed: &'a BTreeSet<String>,
    entries: &'a [GitWorktree],
    busy: &'a Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

impl Prune<'_> {
    fn target(&self, target: &WorktreeLifecycle) -> Result<(), String> {
        if let Some(reason) = ineligible_reason(target) {
            return Err(reason);
        }
        if !self.managed.contains(&target.path) {
            return Err("Path is not a Caelum-managed worktree for this project.".into());
        }
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.path == target.path)
            .ok_or_else(|| "Worktree is no longer listed by Git.".to_owned())?;
        if entry.main {
            return Err("The original checkout is never pruned.".into());
        }
        if entry.locked.is_some() {
            return Err("Worktree is locked in Git.".into());
        }
        if entry.prunable.is_some() {
            return Err("Worktree metadata is prunable; inspect it manually.".into());
        }

        let path = Path::new(&entry.path);
        let metadata = fs::symlink_metadata(path)
            .map_err(|_| "Worktree path is unavailable or changed.".to_owned())?;
        if !metadata.file_type().is_dir() {
            return Err("Worktree path is not a real directory.".into());
        }
        let canonical = path
            .canonicalize()
            .map_err(|_| "Worktree path cannot be resolved.".to_owned())?;
        if canonical != path {
            return Err("Worktree path resolves through a symlink or alias.".into());
        }

        let Some((actual_root, actual_common)) = repo_dirs(path)
            .map_err(|_| "Worktree repository metadata is unavailable.".to_owned())?
        else {
            return Err("Worktree is not a Git checkout.".into());
        };
        if actual_root != canonical || actual_common != self.common {
            return Err("Worktree does not belong to this repository.".into());
        }

        let expected_branch = target
            .branch
            .as_deref()
            .ok_or_else(|| "Worktree has no checked-out branch.".to_owned())?;
        let (head_oid, branch) = checkout_identity(path, self.common)
            .map_err(|_| "Worktree branch or HEAD cannot be read.".to_owned())?;
        if branch.as_deref() != Some(expected_branch) {
            return Err(format!(
                "Checked-out branch changed from '{expected_branch}'."
            ));
        }
        if !head_oid.eq_ignore_ascii_case(&target.head_oid) {
            return Err("Worktree HEAD changed since it was inspected.".into());
        }
        let (dirty, ignored) = checkout_changes(path)
            .map_err(|_| "Worktree cleanliness cannot be verified.".to_owned())?;
        if dirty {
            return Err("Worktree has uncommitted or untracked changes.".into());
        }
        if ignored {
            return Err("Worktree contains ignored files that would be deleted.".into());
        }

        let number = target
            .pr_number
            .ok_or_else(|| "No merged pull request is associated with this worktree.".to_owned())?;
        self.paths
            .verify_merged_pull_request(self.project.path(), number, expected_branch, &head_oid)
            .map_err(|error| format!("Pull request is not freshly merged: {error}"))?;

        let metadata = fs::symlink_metadata(path)
            .map_err(|_| "Worktree path is unavailable or changed.".to_owned())?;
        if !metadata.file_type().is_dir()
            || path.canonicalize().map_or(true, |current| current != path)
        {
            return Err("Worktree path changed to a symlink or alias.".into());
        }
        let (current_head, current_branch) = checkout_identity(path, self.common)
            .map_err(|_| "Worktree branch or HEAD cannot be read.".to_owned())?;
        if current_branch.as_deref() != Some(expected_branch)
            || !current_head.eq_ignore_ascii_case(&head_oid)
        {
            return Err("Worktree branch or HEAD changed since it was inspected.".into());
        }
        let (dirty, ignored) = checkout_changes(path)
            .map_err(|_| "Worktree cleanliness cannot be verified.".to_owned())?;
        if dirty {
            return Err("Worktree has uncommitted or untracked changes.".into());
        }
        if ignored {
            return Err("Worktree contains ignored files that would be deleted.".into());
        }

        if (self.busy)(&entry.path) {
            return Err(
                "An agent turn is running, or queued work or a checkout command is active in this worktree."
                    .into(),
            );
        }
        checked(self.root, &["worktree", "remove", "--", &entry.path])
            .map_err(|error| format!("Git refused to remove the worktree: {error}"))?;
        Ok(())
    }
}

fn ineligible_reason(target: &WorktreeLifecycle) -> Option<String> {
    if !target.flags.contains(&WorktreeLifecycleFlag::Merged) {
        return Some(if target.flags.contains(&WorktreeLifecycleFlag::Closed) {
            "Pull request was closed without being merged.".into()
        } else if target.flags.contains(&WorktreeLifecycleFlag::CleanIdle) {
            "Only a merged pull request can be pruned automatically.".into()
        } else {
            "Worktree has no merged pull request.".into()
        });
    }
    for (flag, reason) in [
        (
            WorktreeLifecycleFlag::Dirty,
            "Worktree has uncommitted or untracked changes.",
        ),
        (
            WorktreeLifecycleFlag::Unpushed,
            "Worktree has commits that were not pushed.",
        ),
        (
            WorktreeLifecycleFlag::Running,
            "An agent turn is running in this worktree.",
        ),
        (
            WorktreeLifecycleFlag::Queued,
            "Queued work is waiting for an agent turn in this worktree.",
        ),
        (
            WorktreeLifecycleFlag::Runner,
            "A checkout command is running in this worktree.",
        ),
        (
            WorktreeLifecycleFlag::Ignored,
            "Worktree contains ignored files that would be deleted.",
        ),
        (WorktreeLifecycleFlag::Locked, "Worktree is locked in Git."),
        (
            WorktreeLifecycleFlag::Unavailable,
            "Worktree availability could not be verified.",
        ),
    ] {
        if target.flags.contains(&flag) {
            return Some(reason.into());
        }
    }
    None
}

fn classify(
    paths: &WorktreePaths,
    entry: &GitWorktree,
    common: &Path,
    now: u64,
    idle_window: u64,
    activity: &BTreeMap<String, WorktreeActivity>,
) -> WorktreeLifecycle {
    let path = Path::new(&entry.path);
    let mut unavailable = !entry.available || entry.prunable.is_some();
    let mut head_oid = String::new();
    let mut branch = entry.branch.clone();
    let mut dirty = false;
    let mut ignored = false;
    let mut unpushed = false;
    let mut merged = false;
    let mut closed = false;
    let mut pr_number = None;

    if !unavailable {
        match checkout_identity(path, common) {
            Ok((head, checked_out)) => {
                head_oid = head;
                branch = checked_out;
                if branch.is_none() {
                    unavailable = true;
                }
            }
            Err(_) => unavailable = true,
        }
    }
    if !unavailable {
        match checkout_changes(path) {
            Ok((changes, ignored_files)) => {
                dirty = changes;
                ignored = ignored_files;
            }
            Err(_) => unavailable = true,
        }
    }
    let mut pushed_by_pull_request = false;
    if !unavailable {
        if let Some(branch) = branch.as_deref() {
            if let Ok(requests) = paths.pull_request_states(path, branch) {
                let open = requests
                    .iter()
                    .find(|request| request.state == WorktreePullRequestState::Open);
                let matching = requests.iter().find(|request| {
                    request.head_ref_name == branch
                        && request.head_oid.eq_ignore_ascii_case(&head_oid)
                });
                pr_number = matching
                    .or(open)
                    .or_else(|| requests.first())
                    .map(|request| request.number);
                if let Some(request) = matching {
                    pushed_by_pull_request = true;
                    match request.state {
                        WorktreePullRequestState::Merged => merged = true,
                        WorktreePullRequestState::Closed => closed = true,
                        WorktreePullRequestState::Open => {}
                    }
                }
            }
        }
    }
    if !unavailable && !pushed_by_pull_request {
        match has_unpushed(path) {
            Ok(value) => unpushed = value,
            Err(_) => unavailable = true,
        }
    }

    let matching_activity = activity
        .iter()
        .filter(|(project, _)| Path::new(project.as_str()).starts_with(&entry.path));
    let mut running = false;
    let mut queued = false;
    let mut runner = false;
    let mut last_activity = None;
    for (_, value) in matching_activity {
        running |= value.busy;
        queued |= value.queued;
        runner |= value.runner;
        if let Some(at) = value.last_activity_ms {
            last_activity = Some(last_activity.map_or(at, |old: u64| old.max(at)));
        }
    }
    let clean_idle = !unavailable
        && !dirty
        && !ignored
        && !running
        && !queued
        && !runner
        && last_activity.is_some_and(|last| now.saturating_sub(last) >= idle_window);

    let mut flags = Vec::new();
    if merged {
        flags.push(WorktreeLifecycleFlag::Merged);
    } else if closed {
        flags.push(WorktreeLifecycleFlag::Closed);
    }
    if clean_idle {
        flags.push(WorktreeLifecycleFlag::CleanIdle);
    }
    if dirty {
        flags.push(WorktreeLifecycleFlag::Dirty);
    }
    if ignored {
        flags.push(WorktreeLifecycleFlag::Ignored);
    }
    if unpushed {
        flags.push(WorktreeLifecycleFlag::Unpushed);
    }
    if running {
        flags.push(WorktreeLifecycleFlag::Running);
    }
    if queued {
        flags.push(WorktreeLifecycleFlag::Queued);
    }
    if runner {
        flags.push(WorktreeLifecycleFlag::Runner);
    }
    if entry.locked.is_some() {
        flags.push(WorktreeLifecycleFlag::Locked);
    }
    if unavailable {
        flags.push(WorktreeLifecycleFlag::Unavailable);
    }
    WorktreeLifecycle {
        path: entry.path.clone(),
        branch,
        head_oid,
        pr_number,
        flags,
    }
}

fn checkout_identity(
    path: &Path,
    common: &Path,
) -> Result<(String, Option<String>), WorktreeError> {
    let canonical = path.canonicalize()?;
    let Some((root, actual_common)) = repo_dirs(path)? else {
        return Err(WorktreeError::UnknownWorktree);
    };
    if root != canonical || actual_common != common {
        return Err(WorktreeError::UnknownWorktree);
    }
    let head = checked(
        path,
        &["rev-parse", "--verify", "--end-of-options", "HEAD^{commit}"],
    )?;
    let branch = git(path, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    let branch = branch
        .status
        .success()
        .then(|| text(&branch.stdout))
        .filter(|branch| !branch.is_empty());
    Ok((text(&head), branch))
}

pub(super) fn checkout_changes(path: &Path) -> Result<(bool, bool), WorktreeError> {
    let status = git(
        path,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
        ],
    )?;
    if !status.status.success() {
        return Err(command_error(status));
    }
    let mut dirty = false;
    let mut ignored = false;
    for record in status
        .stdout
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        if record.first() == Some(&b'!') {
            ignored = true;
        } else {
            dirty = true;
        }
    }
    Ok((dirty, ignored))
}

fn has_unpushed(path: &Path) -> Result<bool, WorktreeError> {
    let count = checked(path, &["rev-list", "--count", "HEAD", "--not", "--remotes"])?;
    let count = text(&count)
        .trim()
        .parse::<u64>()
        .map_err(|_| WorktreeError::Git("Could not count unpushed commits.".into()))?;
    Ok(count > 0)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

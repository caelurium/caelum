use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use caelum_protocol::{
    GitWorktree, WorktreeActivity, WorktreeLifecycle, WorktreeLifecycleFlag,
    WorktreeLifecycleSnapshot, WorktreePruneReport,
};

use crate::{
    github::{self, MergedPullRequestCheck, WorktreePullRequest, WorktreePullRequestState},
    projects::Project,
};

use super::{
    command::{checked, checkout_identity, git, text},
    discovery::{Checkout, Inventory},
    labels,
    status::Status,
    WorktreeError, WorktreePaths,
};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

impl WorktreePaths {
    fn repo_pull_request_states(
        &self,
        project: &Path,
    ) -> Result<Vec<WorktreePullRequest>, github::GitHubError> {
        #[cfg(test)]
        if let Some(github) = &self.github {
            return github::repo_pull_request_states_with_executable(github, project);
        }
        github::repo_pull_request_states(project)
    }

    fn verify_merged_pull_request(
        &self,
        project: &Path,
        number: u64,
        branch: &str,
        head_oid: &str,
    ) -> Result<MergedPullRequestCheck, github::GitHubError> {
        #[cfg(test)]
        if let Some(github) = &self.github {
            return github::verify_merged_pull_request_with_executable(
                github, project, number, branch, head_oid,
            );
        }
        github::verify_merged_pull_request(project, number, branch, head_oid)
    }
}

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
    let inventory = Inventory::open(&project)?;
    let candidates: Vec<_> = inventory
        .checkouts()
        .filter(|checkout| !checkout.main && managed.contains(checkout.path))
        .map(Checkout::resolve)
        .collect();
    let now = now_ms();
    let window = u64::from(idle_days).saturating_mul(DAY_MS);
    let repo_prs = if candidates
        .iter()
        .any(|entry| entry.available && entry.prunable.is_none())
    {
        paths
            .repo_pull_request_states(project.path())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let base = MergeBase::new(&inventory.root);
    let inspect_entry = |entry: &GitWorktree| {
        classify(
            entry,
            &inventory.common,
            now,
            window,
            activity,
            &repo_prs,
            &base,
        )
    };
    let worktrees = if candidates.len() <= 1 {
        candidates.iter().map(inspect_entry).collect()
    } else {
        let mut results = Vec::with_capacity(candidates.len());
        for chunk in candidates.chunks(6) {
            std::thread::scope(|scope| {
                let handles: Vec<_> = chunk
                    .iter()
                    .map(|entry| scope.spawn(|| inspect_entry(entry)))
                    .collect();
                for handle in handles {
                    if let Ok(item) = handle.join() {
                        results.push(item);
                    }
                }
            });
        }
        results
    };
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
    busy: &dyn Fn(&str) -> bool,
    blocked: &dyn Fn(&str) -> bool,
) -> Result<WorktreePruneReport, WorktreeError> {
    let project = Project::open(project_path)?;
    let mut inventory = Inventory::open(&project)?;
    let mut removed = Vec::new();
    let mut skipped = Vec::new();
    let context = Prune {
        paths,
        project: &project,
        inventory: &inventory,
        managed,
        busy,
        blocked,
        base: MergeBase::new(&inventory.root),
    };

    for target in targets {
        match context.target(target) {
            Ok(()) => removed.push(target.path.clone()),
            Err(reason) => skipped.push((target.path.clone(), reason)),
        }
    }
    let mut labels_changed = false;
    for path in &removed {
        labels_changed |= inventory.labels.remove(path).is_some();
    }
    if labels_changed {
        let _ = labels::write(&inventory.common, &inventory.labels);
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
    inventory: &'a Inventory<'a>,
    managed: &'a BTreeSet<String>,
    busy: &'a dyn Fn(&str) -> bool,
    blocked: &'a dyn Fn(&str) -> bool,
    base: MergeBase<'a>,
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
            .inventory
            .checkouts()
            .find(|entry| entry.path == target.path)
            .ok_or_else(|| "Worktree is no longer listed by Git.".to_owned())?
            .resolve();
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

        let expected_branch = target
            .branch
            .as_deref()
            .ok_or_else(|| "Worktree has no checked-out branch.".to_owned())?;
        let (head_oid, branch) = checkout_identity(path, &self.inventory.common)
            .map_err(|_| "Worktree branch or HEAD cannot be read.".to_owned())?;
        if branch.as_deref() != Some(expected_branch) {
            return Err(format!(
                "Checked-out branch changed from '{expected_branch}'."
            ));
        }
        if !head_oid.eq_ignore_ascii_case(&target.head_oid) {
            return Err("Worktree HEAD changed since it was inspected.".into());
        }

        let local_merged = || self.base.includes(path, &head_oid);
        match target.pr_number {
            Some(number) => match self.paths.verify_merged_pull_request(
                self.project.path(),
                number,
                expected_branch,
                &head_oid,
            ) {
                Ok(MergedPullRequestCheck::ExactHead) => {}
                Ok(MergedPullRequestCheck::BranchMergedDifferentHead) => {
                    if !local_merged() {
                        return Err(
                            "Pull request is not freshly merged for this worktree HEAD; refresh and try again."
                                .into(),
                        );
                    }
                }
                Ok(MergedPullRequestCheck::Rejected(reason)) => {
                    return Err(format!("Pull request is not freshly merged: {reason}"));
                }
                Err(error) => {
                    if !local_merged() {
                        return Err(format!("Pull request is not freshly merged: {error}"));
                    }
                }
            },
            None => {
                if !local_merged() {
                    return Err("No merged pull request is associated with this worktree.".into());
                }
            }
        }

        if (self.blocked)(&entry.path) || (self.busy)(&entry.path) {
            return Err("Work is running or queued, or idle status could not be verified.".into());
        }
        // PR and live-provider checks may block. Refresh Git ownership and
        // locks, then inspect the exact checkout and policy just before removal.
        let fresh = Inventory::discover(self.project)
            .map_err(|_| "Could not refresh Git worktree ownership.".to_owned())?
            .ok_or("Project is no longer a Git checkout.")?;
        if fresh.root != self.inventory.root
            || fresh.common != self.inventory.common
            || !fresh.linked(&entry.path).is_ok_and(|current| {
                current.locked.is_none() && current.prunable.is_none() && current.available
            })
        {
            return Err("Worktree ownership changed, is locked or is unavailable.".into());
        }
        let metadata = fs::symlink_metadata(path)
            .map_err(|_| "Worktree path is unavailable or changed.".to_owned())?;
        if !metadata.file_type().is_dir()
            || path.canonicalize().map_or(true, |current| current != path)
        {
            return Err("Worktree path changed to a symlink or alias.".into());
        }
        let (current_head, current_branch) = checkout_identity(path, &self.inventory.common)
            .map_err(|_| "Worktree branch or HEAD cannot be read.".to_owned())?;
        if current_branch.as_deref() != Some(expected_branch)
            || !current_head.eq_ignore_ascii_case(&head_oid)
        {
            return Err("Worktree branch or HEAD changed since it was inspected.".into());
        }
        let status = Status::inspect(path)
            .map_err(|_| "Could not verify Git status and ignored paths.".to_owned())?;
        if status.dirty() {
            return Err("Worktree has uncommitted or untracked changes.".into());
        }
        let ignored = status
            .ignored(path)
            .map_err(|_| "Could not verify disposable paths.".to_owned())?;
        match ignored {
            Some(WorktreeLifecycleFlag::Ignored) => {
                return Err(
                    "Found ignored files not marked disposable. Review them with Delete worktree."
                        .into(),
                );
            }
            Some(flag) if !target.flags.contains(&flag) => {
                return Err("New ignored files appeared after inspection.".into());
            }
            _ => {}
        }
        // A composer edit can invalidate the reservation during provider or Git checks.
        if (self.blocked)(&entry.path) {
            return Err("Worktree became active during cleanup.".into());
        }
        checked(
            &self.inventory.root,
            &["worktree", "remove", "--", &entry.path],
        )
        .map_err(|error| format!("Git refused to remove the worktree: {error}"))?;
        Ok(())
    }
}

fn ineligible_reason(target: &WorktreeLifecycle) -> Option<String> {
    if let Some(reason) = target.inspection_blocker() {
        return Some(reason.into());
    }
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
        (WorktreeLifecycleFlag::Locked, "Worktree is locked in Git."),
    ] {
        if target.flags.contains(&flag) {
            return Some(reason.into());
        }
    }
    None
}

fn classify(
    entry: &GitWorktree,
    common: &Path,
    now: u64,
    idle_window: u64,
    activity: &BTreeMap<String, WorktreeActivity>,
    repo_prs: &[WorktreePullRequest],
    base: &MergeBase<'_>,
) -> WorktreeLifecycle {
    let path = Path::new(&entry.path);
    let identity = if entry.available && entry.prunable.is_none() {
        checkout_identity(path, common).ok()
    } else {
        None
    };
    let (head_oid, branch) = identity.unwrap_or_else(|| (String::new(), entry.branch.clone()));
    let mut unavailable = head_oid.is_empty() || branch.is_none();
    let mut dirty = false;
    let mut ignored = None;
    let mut unpushed = false;
    let mut merged = false;
    let mut closed = false;
    let mut pr_number = None;

    if !unavailable {
        match Status::inspect(path).and_then(|status| {
            dirty = status.dirty();
            status.ignored(path)
        }) {
            Ok(flag) => ignored = flag,
            Err(_) => unavailable = true,
        }
    }
    let mut pushed = false;
    if !unavailable {
        if let Some(branch) = branch.as_deref() {
            // GitHub returns newest first; preserve that order within each priority.
            let request = repo_prs
                .iter()
                .filter(|request| request.head_ref_name == branch)
                .min_by_key(|request| {
                    if request.head_oid.eq_ignore_ascii_case(&head_oid) {
                        return 0;
                    }
                    match request.state {
                        WorktreePullRequestState::Open => 1,
                        WorktreePullRequestState::Merged => 2,
                        WorktreePullRequestState::Closed => 3,
                    }
                });
            pr_number = request.map(|request| request.number);
            if let Some(request) = request.filter(|pr| pr.head_oid.eq_ignore_ascii_case(&head_oid))
            {
                pushed = true;
                match request.state {
                    WorktreePullRequestState::Merged => merged = true,
                    WorktreePullRequestState::Closed => closed = true,
                    WorktreePullRequestState::Open => {}
                }
            } else if !request.is_some_and(|pr| pr.state == WorktreePullRequestState::Open)
                && base.includes(path, &head_oid)
            {
                if request.is_some_and(|pr| pr.state == WorktreePullRequestState::Closed) {
                    pr_number = None;
                }
                merged = true;
                pushed = true;
            }
        }
    }
    if !unavailable && !pushed {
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
    if let Some(flag) = ignored {
        flags.push(flag);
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

/// Resolve the fallback ref once per batch, and only for checkouts without
/// a definitive PR result. Each merge check still reads the live Git history.
struct MergeBase<'a> {
    root: &'a Path,
    reference: OnceLock<Option<String>>,
}

impl<'a> MergeBase<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            root,
            reference: OnceLock::new(),
        }
    }

    fn includes(&self, path: &Path, head_oid: &str) -> bool {
        self.reference
            .get_or_init(|| default_branch_ref(self.root))
            .as_deref()
            .is_some_and(|base| is_merged_branch(path, head_oid, base))
    }
}

fn default_branch_ref(path: &Path) -> Option<String> {
    if let Ok(output) = git(
        path,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
    ) {
        if output.status.success() {
            let reference = text(&output.stdout);
            if !reference.is_empty() {
                return Some(reference.into_owned());
            }
        }
    }
    for candidate in ["refs/remotes/origin/main", "refs/remotes/origin/master"] {
        if let Ok(output) = git(path, &["rev-parse", "--verify", "--quiet", candidate]) {
            if output.status.success() {
                return Some(candidate.into());
            }
        }
    }
    None
}

/// True when `head_oid` is a diverged feature branch whose commits are already
/// integrated into `default_ref` (via merge commit or squash/rebase patch-id),
/// while excluding untouched worktrees sitting on `default_ref`'s first-parent
/// history.
fn is_merged_branch(path: &Path, head_oid: &str, default_ref: &str) -> bool {
    if head_oid.is_empty() {
        return false;
    }
    let is_ancestor = git(
        path,
        &["merge-base", "--is-ancestor", head_oid, default_ref],
    )
    .is_ok_and(|output| output.status.success());
    if is_ancestor {
        let Ok(first_parents) = git(path, &["rev-list", "--first-parent", default_ref]) else {
            return false;
        };
        if !first_parents.status.success() {
            return false;
        }
        return !text(&first_parents.stdout)
            .lines()
            .any(|line| line.eq_ignore_ascii_case(head_oid));
    }
    let Ok(cherry) = git(path, &["cherry", default_ref, head_oid]) else {
        return false;
    };
    if !cherry.status.success() {
        return false;
    }
    let output = text(&cherry.stdout);
    let mut lines = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .peekable();
    lines.peek().is_some() && lines.all(|line| line.starts_with('-'))
}

fn has_unpushed(path: &Path) -> Result<bool, WorktreeError> {
    let count = checked(
        path,
        &[
            "rev-list",
            "--count",
            "--max-count=1",
            "HEAD",
            "--not",
            "--remotes",
        ],
    )?;
    let count = text(&count)
        .trim()
        .parse::<u64>()
        .map_err(|_| WorktreeError::Git("Could not count unpushed commits.".into()))?;
    Ok(count > 0)
}

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

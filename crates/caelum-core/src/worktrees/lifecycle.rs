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

use crate::{
    github::{MergedPullRequestCheck, WorktreePullRequest, WorktreePullRequestState},
    projects::Project,
};

use super::{
    checked, git, read_labels, repo_dirs, text, write_labels, WorktreeError, WorktreePaths,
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
    let Some((root, common, entries)) = paths.list_entries(&project)? else {
        return Err(WorktreeError::NotRepository);
    };
    let now = now_ms();
    let window = u64::from(idle_days).saturating_mul(DAY_MS);
    let repo_prs = paths
        .repo_pull_request_states(project.path())
        .unwrap_or_default();
    let default_ref = default_branch_ref(&root);
    let candidates: Vec<_> = entries
        .iter()
        .filter(|entry| !entry.main && managed.contains(&entry.path))
        .collect();
    let worktrees = if candidates.len() <= 1 {
        candidates
            .into_iter()
            .map(|entry| {
                classify(
                    entry,
                    &common,
                    now,
                    window,
                    activity,
                    &repo_prs,
                    default_ref.as_deref(),
                )
            })
            .collect()
    } else {
        let mut results = Vec::with_capacity(candidates.len());
        for chunk in candidates.chunks(6) {
            std::thread::scope(|scope| {
                let handles: Vec<_> = chunk
                    .iter()
                    .map(|entry| {
                        scope.spawn(|| {
                            classify(
                                entry,
                                &common,
                                now,
                                window,
                                activity,
                                &repo_prs,
                                default_ref.as_deref(),
                            )
                        })
                    })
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
    let default_ref = default_branch_ref(&root);
    let context = Prune {
        paths,
        project: &project,
        root: &root,
        common: &common,
        managed,
        entries: &entries,
        busy,
        default_ref: default_ref.as_deref(),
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
    default_ref: Option<&'a str>,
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
        let (dirty, _ignored) = checkout_changes(path)
            .map_err(|_| "Worktree cleanliness cannot be verified.".to_owned())?;
        if dirty {
            return Err("Worktree has uncommitted or untracked changes.".into());
        }

        let local_merged = self
            .default_ref
            .is_some_and(|base| is_merged_branch(path, &head_oid, base));
        match target.pr_number {
            Some(number) => match self.paths.verify_merged_pull_request(
                self.project.path(),
                number,
                expected_branch,
                &head_oid,
            ) {
                Ok(MergedPullRequestCheck::ExactHead) => {}
                Ok(MergedPullRequestCheck::BranchMergedDifferentHead) => {
                    if !local_merged {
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
                    if !local_merged {
                        return Err(format!("Pull request is not freshly merged: {error}"));
                    }
                }
            },
            None => {
                if !local_merged {
                    return Err("No merged pull request is associated with this worktree.".into());
                }
            }
        }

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

        if (self.busy)(&entry.path) {
            return Err(
                "An agent turn is running, or queued work or a checkout command is active in this worktree."
                    .into(),
            );
        }
        if ignored {
            checked(
                self.root,
                &["worktree", "remove", "--force", "--", &entry.path],
            )
        } else {
            checked(self.root, &["worktree", "remove", "--", &entry.path])
        }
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
    entry: &GitWorktree,
    common: &Path,
    now: u64,
    idle_window: u64,
    activity: &BTreeMap<String, WorktreeActivity>,
    repo_prs: &[WorktreePullRequest],
    default_ref: Option<&str>,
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
            let requests: Vec<&WorktreePullRequest> = repo_prs
                .iter()
                .filter(|request| request.head_ref_name == branch)
                .collect();
            let open = requests
                .iter()
                .copied()
                .find(|request| request.state == WorktreePullRequestState::Open);
            let matching = requests
                .iter()
                .copied()
                .find(|request| request.head_oid.eq_ignore_ascii_case(&head_oid));
            let merged_pr = requests
                .iter()
                .copied()
                .find(|request| request.state == WorktreePullRequestState::Merged);
            pr_number = matching
                .or(open)
                .or(merged_pr)
                .or_else(|| requests.first().copied())
                .map(|request| request.number);
            if let Some(request) = matching {
                pushed_by_pull_request = true;
                match request.state {
                    WorktreePullRequestState::Merged => merged = true,
                    WorktreePullRequestState::Closed => closed = true,
                    WorktreePullRequestState::Open => {}
                }
            } else if open.is_none()
                && default_ref.is_some_and(|base| is_merged_branch(path, &head_oid, base))
            {
                merged = true;
                pushed_by_pull_request = true;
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
    checkout_revision(path)
}

pub(super) fn checkout_revision(path: &Path) -> Result<(String, Option<String>), WorktreeError> {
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

pub(super) fn checkout_status(path: &Path) -> Result<Vec<u8>, WorktreeError> {
    checked(
        path,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
        ],
    )
}

fn checkout_changes(path: &Path) -> Result<(bool, bool), WorktreeError> {
    Ok(status_flags(&checkout_status(path)?))
}

pub(super) fn status_flags(status: &[u8]) -> (bool, bool) {
    let mut dirty = false;
    let mut ignored = false;
    for record in status
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        if record.first() == Some(&b'!') {
            ignored = true;
        } else {
            dirty = true;
        }
    }
    (dirty, ignored)
}

fn default_branch_ref(path: &Path) -> Option<String> {
    if let Ok(output) = git(
        path,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
    ) {
        if output.status.success() {
            let reference = text(&output.stdout);
            if !reference.is_empty() {
                return Some(reference);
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
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    !lines.is_empty() && lines.iter().all(|line| line.starts_with('-'))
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn run_git(dir: &Path, args: &[&str]) {
        checked(dir, args).unwrap();
    }

    fn commit_file(dir: &Path, file: &str, content: &str, message: &str) {
        fs::write(dir.join(file), content).unwrap();
        run_git(dir, &["add", "."]);
        run_git(
            dir,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                message,
            ],
        );
    }

    #[test]
    fn inspect_and_prune_detect_locally_merged_and_squash_merged_branches_without_github() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "caelum-lifecycle-local-merge-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        let remote = root.join("remote.git");
        let repo = root.join("repo");
        let home = root.join("home");
        fs::create_dir_all(&remote).unwrap();
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&home).unwrap();
        let remote = remote.canonicalize().unwrap();
        let repo = repo.canonicalize().unwrap();
        let home = home.canonicalize().unwrap();

        run_git(&remote, &["init", "--bare", "--initial-branch=main"]);
        run_git(&repo, &["init", "--initial-branch=main"]);
        run_git(
            &repo,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        commit_file(&repo, ".gitignore", "target/\n", "init");
        run_git(&repo, &["push", "-u", "origin", "main"]);

        let paths = WorktreePaths {
            home,
            github: Some({
                let failing_gh = root.join("gh-fail");
                crate::test_support::write_executable(&failing_gh, "#!/bin/sh\nexit 1\n");
                failing_gh
            }),
        };

        let merged_commit_wt = paths
            .create(&repo, "feature/merge-commit", "main", "")
            .unwrap();
        commit_file(Path::new(&merged_commit_wt.path), "a.txt", "a\n", "add a");
        fs::create_dir_all(Path::new(&merged_commit_wt.path).join("target")).unwrap();
        fs::write(Path::new(&merged_commit_wt.path).join("target/build"), "x").unwrap();
        run_git(
            &repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "merge",
                "--no-ff",
                "-m",
                "Merge feature/merge-commit",
                "feature/merge-commit",
            ],
        );

        let squashed_wt = paths.create(&repo, "feature/squashed", "main", "").unwrap();
        commit_file(Path::new(&squashed_wt.path), "b.txt", "b\n", "add b");
        fs::create_dir_all(Path::new(&squashed_wt.path).join("target")).unwrap();
        fs::write(Path::new(&squashed_wt.path).join("target/build"), "y").unwrap();
        run_git(&repo, &["merge", "--squash", "feature/squashed"]);
        run_git(
            &repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "Squash feature/squashed",
            ],
        );

        let untouched_wt = paths
            .create(&repo, "feature/untouched", "main", "")
            .unwrap();
        run_git(&repo, &["push", "origin", "main"]);

        let managed = BTreeSet::from([
            merged_commit_wt.path.clone(),
            squashed_wt.path.clone(),
            untouched_wt.path.clone(),
        ]);
        let snapshot = inspect(
            &paths,
            repo.to_str().unwrap(),
            &managed,
            30,
            &BTreeMap::new(),
        )
        .unwrap();
        let by_branch = |branch: &str| {
            snapshot
                .worktrees
                .iter()
                .find(|tree| tree.branch.as_deref() == Some(branch))
                .unwrap()
        };
        assert!(by_branch("feature/merge-commit").eligible());
        assert!(by_branch("feature/squashed").eligible());
        assert!(!by_branch("feature/untouched").eligible());

        let targets: Vec<_> = snapshot
            .worktrees
            .iter()
            .filter(|tree| tree.eligible())
            .cloned()
            .collect();
        let busy: Arc<dyn Fn(&str) -> bool + Send + Sync> = Arc::new(|_| false);
        let report = prune(
            &paths,
            repo.to_str().unwrap(),
            &managed,
            &targets,
            false,
            &busy,
        )
        .unwrap();
        assert_eq!(report.removed.len(), 2);
        assert!(report.skipped.is_empty());
        assert!(!Path::new(&merged_commit_wt.path).exists());
        assert!(!Path::new(&squashed_wt.path).exists());
        assert!(Path::new(&untouched_wt.path).is_dir());

        let _ = fs::remove_dir_all(&root);
    }
}

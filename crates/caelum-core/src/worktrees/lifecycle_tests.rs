use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use caelum_protocol::{GitWorktree, WorktreeActivity, WorktreeLifecycle, WorktreeLifecycleFlag};
use serde_json::{json, Value};

use super::{
    command::checked,
    lifecycle::now_ms,
    tests::{commit, pull_request, revision, Repository},
};

#[cfg(unix)]
#[test]
fn inspect_and_prune_detect_locally_merged_and_squash_merged_branches_without_github() {
    use super::{tests::commit_all, WorktreeClient, WorktreePaths};

    let test = Repository::new();
    let repo = &test.repo;
    let remote = test.directory.join("remote.git");
    let github = test.directory.join("gh-fail");
    crate::test_support::write_executable(&github, "#!/bin/sh\nexit 1\n");
    let client = WorktreeClient::from_paths(WorktreePaths {
        home: test.directory.join("home"),
        github: Some(github),
    });
    checked(
        repo,
        &[
            "init",
            "--bare",
            "--initial-branch=main",
            remote.to_str().unwrap(),
        ],
    )
    .unwrap();
    checked(repo, &["config", "user.name", "Test"]).unwrap();
    checked(repo, &["config", "user.email", "test@example.com"]).unwrap();
    checked(repo, &["config", "commit.gpgsign", "false"]).unwrap();
    checked(
        repo,
        &["config", "--local", "caelum.disposablePath", "target/"],
    )
    .unwrap();
    checked(repo, &["remote", "add", "origin", remote.to_str().unwrap()]).unwrap();
    fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    commit_all(repo, "ignore build output");
    checked(repo, &["push", "-u", "origin", "main"]).unwrap();

    let feature = |branch, file, content| {
        let entry = client.create(repo, branch, "main", "").unwrap();
        let path = Path::new(&entry.path);
        fs::write(path.join(file), content).unwrap();
        commit_all(path, branch);
        fs::create_dir_all(path.join("target")).unwrap();
        fs::write(path.join("target/build"), "output").unwrap();
        entry
    };
    let merged_commit_wt = feature("feature/merge-commit", "a.txt", "a\n");
    checked(
        repo,
        &[
            "merge",
            "--no-ff",
            "-m",
            "Merge feature/merge-commit",
            "feature/merge-commit",
        ],
    )
    .unwrap();
    let squashed_wt = feature("feature/squashed", "b.txt", "b\n");
    checked(repo, &["merge", "--squash", "feature/squashed"]).unwrap();
    checked(repo, &["commit", "-m", "Squash feature/squashed"]).unwrap();
    let untouched_wt = client
        .create(repo, "feature/untouched", "main", "")
        .unwrap();
    checked(repo, &["push", "origin", "main"]).unwrap();

    let managed = BTreeSet::from([
        merged_commit_wt.path.clone(),
        squashed_wt.path.clone(),
        untouched_wt.path.clone(),
    ]);
    let snapshot = client
        .inspect_lifecycle(repo.to_str().unwrap(), &managed, 30, &BTreeMap::new())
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
        .into_iter()
        .filter(WorktreeLifecycle::eligible)
        .collect();
    let report = client
        .prune_merged(
            repo.to_str().unwrap(),
            &managed,
            &targets,
            false,
            Arc::new(|_| false),
        )
        .unwrap();
    assert_eq!(report.removed.len(), 2);
    assert!(report.skipped.is_empty());
    assert!(!Path::new(&merged_commit_wt.path).exists());
    assert!(!Path::new(&squashed_wt.path).exists());
    assert!(Path::new(&untouched_wt.path).is_dir());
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
fn local_merge_does_not_inherit_an_older_closed_pull_request() {
    let mut test = Repository::new();
    let branch = "feature/reused";
    let closed = pull_request(42, "CLOSED", branch, &revision(&test.repo), false);
    test.install_github(&json!([closed]), &[(42, closed)]);
    let entry = test.client.create(&test.repo, branch, "main", "").unwrap();
    commit(Path::new(&entry.path), "new feature");
    checked(
        &test.repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "merge",
            "--no-ff",
            "-m",
            "merge feature",
            branch,
        ],
    )
    .unwrap();
    checked(
        &test.repo,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    )
    .unwrap();

    let project = test.repo.to_str().unwrap();
    let managed = BTreeSet::from([entry.path.clone()]);
    let snapshot = test
        .client
        .inspect_lifecycle(project, &managed, 30, &BTreeMap::new())
        .unwrap();
    assert!(snapshot.worktrees[0].eligible());
    assert_eq!(snapshot.worktrees[0].pr_number, None);
    let report = test
        .client
        .prune_merged(
            project,
            &managed,
            &snapshot.worktrees,
            false,
            Arc::new(|_| false),
        )
        .unwrap();
    assert_eq!(report.removed, [entry.path]);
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
        "merged/late-edit",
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
    let late = target("merged/late-edit").path.clone();
    let edited = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let during_probe = edited.clone();
    let editing = late.clone();
    let report = test
        .client
        .prune_merged_guarded(
            test.repo.to_str().unwrap(),
            &managed,
            &snapshot.worktrees,
            true,
            move |path| {
                if path == editing {
                    during_probe.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                path == running
            },
            move |path| path == late && edited.load(std::sync::atomic::Ordering::Relaxed),
        )
        .unwrap();
    assert!(report.automatic);
    assert_eq!(report.removed, [target("merged/ok").path.clone()]);
    assert_eq!(report.skipped.len(), branches.len() - 1);
    assert!(!path("merged/ok").exists());
    for branch in branches.iter().filter(|branch| **branch != "merged/ok") {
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
    assert!(reason("merged/ignored").contains("ignored"));
    assert!(reason("merged/running").contains("running"));
    assert!(reason("merged/late-edit").contains("active"));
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

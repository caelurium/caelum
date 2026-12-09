use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn removes_external_and_missing_worktrees() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "caelum-worktree-remove-{}-{nanos}",
        std::process::id()
    ));
    let repo = directory.join("repo");
    let home = directory.join("home");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&home).unwrap();
    checked(&repo, &["init", "-b", "main"]).unwrap();
    fs::write(repo.join("README.md"), "hello\n").unwrap();
    checked(&repo, &["add", "."]).unwrap();
    checked(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-m",
            "init",
        ],
    )
    .unwrap();
    let client = WorktreeClient::new(home);
    let external = directory.join("external-checkout");
    let missing = directory.join("missing-checkout");
    checked(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat/external",
            "--",
            external.to_str().unwrap(),
        ],
    )
    .unwrap();
    checked(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat/missing",
            "--",
            missing.to_str().unwrap(),
        ],
    )
    .unwrap();
    fs::remove_dir_all(&missing).unwrap();

    let listing = client.list(&repo, "").unwrap().unwrap();
    let external_entry = listing
        .worktrees
        .iter()
        .find(|w| w.branch.as_deref() == Some("feat/external"))
        .unwrap()
        .clone();
    let missing_entry = listing
        .worktrees
        .iter()
        .find(|w| w.branch.as_deref() == Some("feat/missing"))
        .unwrap()
        .clone();
    assert!(external_entry.available);
    assert!(!missing_entry.available);

    client
        .remove(&repo, &missing_entry.path)
        .expect("missing worktree should be removable");
    client
        .remove(&repo, &external_entry.path)
        .expect("external worktree should be removable");
    assert!(!external.exists());

    let after = client.list(&repo, "").unwrap().unwrap();
    assert_eq!(after.worktrees.len(), 1);
    assert!(after.worktrees[0].main);
    assert!(checked(&repo, &["show-ref", "--verify", "refs/heads/feat/external"]).is_ok());
    assert!(checked(&repo, &["show-ref", "--verify", "refs/heads/feat/missing"]).is_ok());
    let _ = fs::remove_dir_all(&directory);
}

use super::command::{checked, text};
use super::tests::{commit, revision, Repository};
use super::*;
use std::fs;

#[test]
fn removes_external_and_missing_worktrees() {
    let test = Repository::new();
    let repo = test.repo.as_path();
    let client = &test.client;
    let external = test.directory.join("external-checkout");
    let missing = test.directory.join("missing-checkout");
    checked(
        repo,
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
        repo,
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

    let listing = client.list(repo, "").unwrap().unwrap();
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
        .remove(repo, &external_entry.path)
        .expect("external worktree should be removable");
    assert!(!external.exists());
    client
        .remove(repo, &missing_entry.path)
        .expect("removing another checkout must preserve missing worktree metadata");

    let after = client.list(repo, "").unwrap().unwrap();
    assert_eq!(after.worktrees.len(), 1);
    assert!(after.worktrees[0].main);
    assert!(checked(repo, &["show-ref", "--verify", "refs/heads/feat/external"]).is_ok());
    assert!(checked(repo, &["show-ref", "--verify", "refs/heads/feat/missing"]).is_ok());
}

fn inspect(test: &Repository, path: &str) -> WorktreeChanges {
    let Removal::Confirm(changes) = test.client.remove_reviewed(&test.repo, path, None).unwrap()
    else {
        panic!("removed a dirty checkout without confirmation")
    };
    assert_eq!(changes.path, path);
    assert!(Path::new(path).is_dir());
    changes
}

#[test]
fn discard_removes_staged_unstaged_untracked_and_ignored_files_but_keeps_the_branch() {
    let test = Repository::new();
    let entry = test.client.create(&test.repo, "local", "main", "").unwrap();
    let path = Path::new(&entry.path);
    fs::write(path.join(".gitignore"), "*.tmp\n").unwrap();
    commit(path, "Unpushed work");
    let head = revision(path);
    fs::write(path.join("src/file.txt"), "staged").unwrap();
    checked(path, &["add", "src/file.txt"]).unwrap();
    fs::write(path.join("src/file.txt"), "unstaged").unwrap();
    fs::write(path.join("new file"), "untracked").unwrap();
    fs::write(path.join("build.tmp"), "ignored").unwrap();
    let changes = inspect(&test, &entry.path);
    assert!(!changes.ignored_only);
    assert_eq!(
        &*changes.affected_paths,
        &["src/file.txt", "new file", "build.tmp"]
    );
    assert_eq!(changes.branch.as_deref(), Some("local"));
    assert_eq!(changes.head_oid, head);
    assert_eq!(fs::read(path.join("src/file.txt")).unwrap(), b"unstaged");
    assert_eq!(
        checked(path, &["show", ":src/file.txt"]).unwrap(),
        b"staged"
    );
    assert!(matches!(
        test.client.remove_reviewed(&test.repo, &entry.path, Some(changes)),
        Ok(Removal::Removed(tree)) if tree.path == entry.path
    ));
    assert!(!path.exists());
    assert_eq!(
        text(&checked(&test.repo, &["rev-parse", "refs/heads/local"]).unwrap()),
        head
    );
    assert_eq!(
        fs::read(test.repo.join("src/file.txt")).unwrap(),
        b"original\n"
    );
}

#[test]
fn external_detached_worktrees_require_confirmation_even_for_only_ignored_files() {
    let test = Repository::new();
    let path = test.directory.join("external review");
    let target = path.to_str().unwrap();
    checked(&test.repo, &["worktree", "add", "--detach", "--", target]).unwrap();
    fs::write(test.repo.join(".git/info/exclude"), "cache/\n").unwrap();
    fs::create_dir(path.join("cache")).unwrap();
    fs::write(path.join("cache/result"), "ignored").unwrap();
    let changes = inspect(&test, target);
    assert!(changes.ignored_only);
    assert_eq!(changes.branch, None);
    assert_eq!(&*changes.affected_paths, &["cache/result"]);
    fs::write(path.join("cache/new data.db"), "private data").unwrap();
    assert!(matches!(
        test.client
            .remove_reviewed(&test.repo, target, Some(changes)),
        Err(WorktreeError::WorktreeChanged)
    ));
    let changes = inspect(&test, target);
    assert_eq!(
        &*changes.affected_paths,
        &["cache/new data.db", "cache/result"]
    );
    assert!(matches!(
        test.client
            .remove_reviewed(&test.repo, target, Some(changes)),
        Ok(Removal::Removed(_))
    ));
    assert!(!path.exists());
}

#[test]
fn discard_rechecks_the_reviewed_checkout_status_branch_and_git_lock() {
    let test = Repository::new();
    let entry = test.client.create(&test.repo, "local", "main", "").unwrap();
    let other = test.client.create(&test.repo, "other", "main", "").unwrap();
    let path = Path::new(&entry.path);
    fs::write(path.join("note"), "keep").unwrap();
    let changes = inspect(&test, &entry.path);
    let discard = |target| {
        test.client
            .remove_reviewed(&test.repo, target, Some(changes.clone()))
    };
    assert!(matches!(
        discard(&other.path),
        Err(WorktreeError::WorktreeChanged)
    ));
    assert!(matches!(
        discard(test.repo.to_str().unwrap()),
        Err(WorktreeError::MainWorktree)
    ));
    checked(&test.repo, &["worktree", "lock", &entry.path]).unwrap();
    assert!(matches!(discard(&entry.path), Err(WorktreeError::Locked)));
    checked(&test.repo, &["worktree", "unlock", &entry.path]).unwrap();
    fs::write(path.join("later"), "keep").unwrap();
    assert!(matches!(
        discard(&entry.path),
        Err(WorktreeError::WorktreeChanged)
    ));
    fs::remove_file(path.join("later")).unwrap();
    checked(path, &["switch", "-c", "replacement"]).unwrap();
    assert!(matches!(
        discard(&entry.path),
        Err(WorktreeError::WorktreeChanged)
    ));
    assert_eq!(fs::read(path.join("note")).unwrap(), b"keep");
    assert!(Path::new(&other.path).is_dir());
}

#[test]
fn a_replacement_at_the_same_path_and_revision_needs_its_own_confirmation() {
    let test = Repository::new();
    let entry = test.client.create(&test.repo, "local", "main", "").unwrap();
    let path = Path::new(&entry.path);
    fs::write(path.join("note"), "old").unwrap();
    let changes = inspect(&test, &entry.path);
    checked(&test.repo, &["worktree", "move", &entry.path, "old"]).unwrap();
    checked(
        &test.repo,
        &["worktree", "add", "--force", "--", &entry.path, "local"],
    )
    .unwrap();
    fs::write(path.join("note"), "new").unwrap();
    assert!(matches!(
        test.client
            .remove_reviewed(&test.repo, &entry.path, Some(changes)),
        Err(WorktreeError::WorktreeChanged)
    ));
    assert_eq!(fs::read(path.join("note")).unwrap(), b"new");
}

use super::{
    command::{checked, git, text},
    labels::labels_path,
    repo_dirs, suggested_branch, WorktreeClient, WorktreeError, WorktreePaths,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

pub(super) fn pull_request(
    number: u64,
    state: &str,
    branch: &str,
    head_oid: &str,
    fork: bool,
) -> Value {
    json!({
        "number": number,
        "state": state,
        "headRefName": branch,
        "headRefOid": head_oid,
        "isCrossRepository": fork
    })
}

pub(super) fn revision(path: &Path) -> String {
    text(&checked(path, &["rev-parse", "HEAD"]).unwrap()).into_owned()
}

pub(super) fn commit(path: &Path, message: &str) {
    fs::write(path.join("committed.txt"), message).unwrap();
    commit_all(path, message);
}

pub(super) fn commit_all(path: &Path, message: &str) {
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

pub(crate) struct Repository {
    pub(super) directory: PathBuf,
    pub(crate) repo: PathBuf,
    pub(crate) client: WorktreeClient,
}

impl Repository {
    pub(crate) fn new() -> Self {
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
        commit_all(&repo, "initial");
        let client = WorktreeClient::new(directory.join("home"));
        Self {
            directory,
            repo: repo.canonicalize().unwrap(),
            client,
        }
    }

    pub(super) fn install_github(&mut self, list: &Value, views: &[(u64, Value)]) -> PathBuf {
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
        self.client = WorktreeClient::from_paths(WorktreePaths {
            home: self.directory.join("home"),
            github: Some(executable),
        });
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
    assert!(from_checkout.worktrees.contains(&entry));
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
    assert!(nested.worktrees.contains(&child));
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
fn default_base_follows_origin_head_even_before_its_target_is_fetched() {
    let test = Repository::new();
    let base = || {
        test.client
            .list(&test.repo, "")
            .unwrap()
            .unwrap()
            .default_base
    };
    let head = "refs/remotes/origin/HEAD";
    let target = "refs/remotes/origin/trunk";
    checked(&test.repo, &["branch", "trunk"]).unwrap();
    checked(&test.repo, &["symbolic-ref", head, target]).unwrap();
    assert_eq!(base(), "trunk");
    checked(&test.repo, &["update-ref", target, "HEAD"]).unwrap();
    assert_eq!(base(), "trunk");
    checked(&test.repo, &["branch", "-d", "trunk"]).unwrap();
    assert_eq!(base(), "origin/trunk");
}

#[test]
fn detached_checkout_without_a_default_branch_uses_its_commit() {
    let test = Repository::new();
    checked(&test.repo, &["branch", "-m", "topic"]).unwrap();
    checked(&test.repo, &["checkout", "--detach"]).unwrap();
    let listing = test.client.list(&test.repo, "").unwrap().unwrap();
    assert_eq!(listing.default_base, revision(&test.repo));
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

    // Already-merged local branch (also tests suggested_branch collision avoidance).
    checked(&test.repo, &["branch", "work/session-1", "main"]).unwrap();
    checked(&test.repo, &["branch", "feat/merged", "main"]).unwrap();

    // Squash-merged / deleted-remote branch ([gone] upstream, unmerged commit).
    checked(&test.repo, &["checkout", "-b", "feat/gone"]).unwrap();
    fs::write(test.repo.join("src/file.txt"), "gone\n").unwrap();
    commit_all(&test.repo, "gone work");
    checked(&test.repo, &["push", "-u", "origin", "feat/gone"]).unwrap();
    checked(&test.repo, &["checkout", "main"]).unwrap();
    checked(&test.repo, &["push", "origin", "--delete", "feat/gone"]).unwrap();

    // Active unmerged local branch with matching origin ref (origin ref should deduplicate).
    checked(&test.repo, &["checkout", "-b", "feat/active"]).unwrap();
    fs::write(test.repo.join("src/file.txt"), "active\n").unwrap();
    commit_all(&test.repo, "active work");
    checked(&test.repo, &["push", "-u", "origin", "feat/active"]).unwrap();
    checked(&test.repo, &["checkout", "main"]).unwrap();

    // Remote-only unmerged branch (no local branch -> should remain visible).
    checked(&test.repo, &["checkout", "-b", "feat/teammate"]).unwrap();
    fs::write(test.repo.join("src/file.txt"), "teammate\n").unwrap();
    commit_all(&test.repo, "teammate work");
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
    commit_all(&test.repo, "handoff");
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

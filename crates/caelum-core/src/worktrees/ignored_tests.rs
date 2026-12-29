use super::command::{checked, text};
use super::tests::{commit, pull_request, revision, Repository};
use super::*;
use caelum_protocol::WorktreeLifecycleFlag;
use serde_json::json;
use std::fs;

fn merged() -> (Repository, PathBuf) {
    let mut test = Repository::new();
    fs::write(test.repo.join(".gitignore"), ".env\nlocal/\n").unwrap();
    commit(&test.repo, "Ignore local files");
    let entry = test
        .client
        .create(&test.repo, "merged", "main", "")
        .unwrap();
    let path = PathBuf::from(entry.path);
    let pr = pull_request(42, "MERGED", "merged", &revision(&path), false);
    test.install_github(&json!([pr]), &[(42, pr)]);
    (test, path)
}

fn preview(test: &Repository, path: &Path) -> WorktreeLifecycle {
    test.client
        .inspect_lifecycle(
            test.repo.to_str().unwrap(),
            &BTreeSet::from([path.to_str().unwrap().into()]),
            7,
            &BTreeMap::new(),
        )
        .unwrap()
        .worktrees
        .pop()
        .unwrap()
}

fn prune(test: &Repository, target: &WorktreeLifecycle) -> WorktreePruneReport {
    test.client
        .prune_merged(
            test.repo.to_str().unwrap(),
            &BTreeSet::from([target.path.clone()]),
            std::slice::from_ref(target),
            true,
            Arc::new(|_| false),
        )
        .unwrap()
}

#[test]
fn repository_and_global_ignores_are_not_disposal_permission() {
    let (test, path) = merged();
    let excludes = test.directory.join("global excludes");
    fs::write(&excludes, "*.db\n").unwrap();
    checked(
        &test.repo,
        &["config", "core.excludesFile", excludes.to_str().unwrap()],
    )
    .unwrap();
    for name in [".env", "development.db"] {
        fs::write(path.join(name), "private data").unwrap();
        let target = preview(&test, &path);
        assert!(target.flags.contains(&WorktreeLifecycleFlag::Merged));
        assert!(target.flags.contains(&WorktreeLifecycleFlag::Ignored));
        assert!(!target.eligible());
        let report = prune(&test, &target);
        assert_eq!(report.skipped[0].0, target.path);
        assert!(report.skipped[0].1.contains("ignored"));
        assert!(!report.skipped[0].1.contains("private data"));
        assert_eq!(fs::read(path.join(name)).unwrap(), b"private data");
        fs::remove_file(path.join(name)).unwrap();
    }
}

#[test]
fn every_ignored_file_must_still_be_approved_at_removal() {
    let (test, path) = merged();
    fs::create_dir_all(path.join("local/cache")).unwrap();
    fs::write(path.join("local/cache/build output"), "cache").unwrap();
    assert!(!preview(&test, &path).eligible());
    let approve = |rule| {
        checked(
            &test.repo,
            &["config", "--local", "--add", "caelum.disposablePath", rule],
        )
        .unwrap();
    };
    approve("local/cache/");
    approve("local/index");
    fs::write(path.join("local/index"), "cache").unwrap();
    let target = preview(&test, &path);
    assert!(target.eligible());
    assert!(target
        .flags
        .contains(&WorktreeLifecycleFlag::DisposableIgnored));

    // Git's --ignored=matching reports only `local/` both before and after.
    for name in ["local/cache-backup.db", "local/index.bak"] {
        fs::write(path.join(name), "keep").unwrap();
        assert!(!preview(&test, &path).eligible());
        assert!(prune(&test, &target).skipped[0].1.contains("ignored"));
        assert_eq!(fs::read(path.join(name)).unwrap(), b"keep");
        fs::remove_file(path.join(name)).unwrap();
    }
    checked(
        &test.repo,
        &["config", "--unset-all", "caelum.disposablePath"],
    )
    .unwrap();
    assert!(prune(&test, &target).removed.is_empty());
    approve("local/cache/");
    approve("local/index");
    assert_eq!(prune(&test, &target).removed, [target.path]);
    assert!(!path.exists());
}

#[test]
fn final_status_check_catches_ignored_files_created_during_live_work_check() {
    let (test, path) = merged();
    let target = preview(&test, &path);
    assert!(target.eligible());
    let report = test
        .client
        .prune_merged(
            test.repo.to_str().unwrap(),
            &BTreeSet::from([target.path.clone()]),
            &[target],
            false,
            Arc::new(|checkout| {
                fs::write(Path::new(checkout).join(".env"), "private").unwrap();
                false
            }),
        )
        .unwrap();
    assert!(report.skipped[0].1.contains("ignored"));
    assert_eq!(fs::read(path.join(".env")).unwrap(), b"private");
}

#[test]
fn failed_status_inspection_after_preview_keeps_the_checkout() {
    let (test, path) = merged();
    let target = preview(&test, &path);
    assert!(target.eligible());
    let index = checked(&path, &["rev-parse", "--git-path", "index"]).unwrap();
    fs::write(path.join(text(&index).as_ref()), "invalid index").unwrap();
    assert!(preview(&test, &path)
        .flags
        .contains(&WorktreeLifecycleFlag::Unavailable));
    let report = prune(&test, &target);
    assert!(report.skipped[0].1.contains("Git status"));
    assert!(path.is_dir());
}

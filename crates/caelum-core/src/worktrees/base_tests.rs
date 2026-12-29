use super::{
    command::{checked, checked_output, git, text},
    tests::{commit, revision, Repository},
    BASE_SCRIPT,
};
use std::{fs, path::Path, process::Command};

fn advance_remote(test: &Repository, remote: &str) -> String {
    let upstream = test.directory.join(remote);
    let url = upstream.to_str().unwrap();
    checked(&test.repo, &["clone", ".", url]).unwrap();
    checked(&test.repo, &["remote", "add", remote, url]).unwrap();
    checked(&test.repo, &["fetch", remote]).unwrap();
    commit(&upstream, "new upstream commit");
    revision(&upstream)
}

#[test]
fn creates_from_fresh_upstream_without_moving_local_main() {
    let test = Repository::new();
    let repo = &test.repo;
    let original = revision(repo);
    let latest = advance_remote(&test, "upstream");
    checked(repo, &["branch", "-u", "upstream/main"]).unwrap();

    let entry = test.client.create(repo, "fresh", "main", "").unwrap();
    assert_eq!(revision(Path::new(&entry.path)), latest);
    assert_eq!(revision(repo), original);

    fs::remove_dir_all(test.directory.join("upstream")).unwrap();
    assert!(test.client.create(repo, "stale", "main", "").is_err());
    assert!(!git(repo, &["show-ref", "--verify", "refs/heads/stale"])
        .unwrap()
        .status
        .success());
}

#[test]
fn ssh_creation_refreshes_origin_main_without_configured_upstream() {
    let test = Repository::new();
    let original = revision(&test.repo);
    let latest = advance_remote(&test, "origin");
    let script = include_str!("../remote/native/workspace/worktrees.sh");
    let output = Command::new("sh")
        .env("HOME", &test.directory)
        .args(["-c", &format!("{BASE_SCRIPT}\n{script}"), "worktrees"])
        .arg(&test.repo)
        .args(["add", "fresh", "main", "fresh"])
        .output()
        .unwrap();
    let output = checked_output(output).unwrap();
    assert_eq!(revision(Path::new(text(&output).as_ref())), latest);
    assert_eq!(revision(&test.repo), original);
}

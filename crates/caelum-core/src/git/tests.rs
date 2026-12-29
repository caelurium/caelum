use super::*;
use std::{fs, time::UNIX_EPOCH};
use tempfile::tempdir;

fn init_repository(root: &Path) -> PathBuf {
    let project = root.join("project");
    fs::create_dir_all(&project).expect("create project directory");
    git(&project, &["init", "--quiet"]);
    fs::write(project.join("tracked.txt"), "original\n").expect("create tracked file");
    git(&project, &["add", "tracked.txt"]);
    git(&project, &["commit", "--quiet", "-m", "initial"]);
    project
}

pub(super) fn git(directory: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(directory)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .output()
        .expect("run Git in test");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn branch_context_handles_unborn_named_and_detached_heads_in_nested_projects() {
    let directory = tempdir().unwrap();
    let root = directory.path().join("work\ntree");
    let project = root.join("nested");
    fs::create_dir_all(&project).unwrap();
    let client = GitClient::new();
    assert!(client.branch_context(&project).unwrap().is_none());
    git(&root, &["init", "-q", "-b", "topic/test"]);
    let check = |branch| {
        let context = client.branch_context(&project).unwrap().unwrap();
        assert_eq!(context.root, root.canonicalize().unwrap());
        assert_eq!(context.branch.as_deref(), branch);
        assert_eq!(
            client
                .repository_status(&project)
                .unwrap()
                .branch
                .as_deref(),
            branch
        );
    };
    check(Some("topic/test"));
    git(&root, &["commit", "--allow-empty", "-qm", "initial"]);
    git(&root, &["tag", "topic/test"]);
    check(Some("topic/test"));
    git(&root, &["switch", "--detach"]);
    check(None);
}

#[test]
fn returns_branch_and_changed_files_with_staged_unstaged_and_untracked_state() {
    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    fs::write(project.join("tracked.txt"), "staged change\n").unwrap();
    git(&project, &["add", "tracked.txt"]);
    fs::write(
        project.join("tracked.txt"),
        "staged change\nunstaged change\n",
    )
    .unwrap();
    fs::write(project.join("new.txt"), "new file\n").unwrap();
    fs::write(project.join("line\nbreak.txt"), "newline path\n").unwrap();

    let status = GitClient::new().repository_status(&project).unwrap();
    assert!(status
        .repository_root
        .as_deref()
        .is_some_and(|root| root == project.canonicalize().unwrap().to_string_lossy()));
    assert!(status.branch.is_some());
    assert_eq!(status.changes.len(), 3);
    let tracked = status
        .changes
        .iter()
        .find(|change| change.path == "tracked.txt")
        .unwrap();
    assert_eq!(tracked.index_status, "M");
    assert_eq!(tracked.worktree_status, "M");
    assert!(status
        .changes
        .iter()
        .any(|change| change.path == "line\nbreak.txt"));
    assert!(status.changes.iter().any(|change| change.path == "new.txt"));
}

#[test]
fn returns_separate_staged_unstaged_and_untracked_diffs() {
    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    fs::write(project.join("tracked.txt"), "staged change\n").unwrap();
    git(&project, &["add", "tracked.txt"]);
    fs::write(
        project.join("tracked.txt"),
        "staged change\nunstaged change\n",
    )
    .unwrap();
    fs::write(project.join("new.txt"), "new file body\n").unwrap();

    let tracked = GitClient::new().file_diff(&project, "tracked.txt").unwrap();
    assert!(tracked.staged.contains("staged change"));
    assert!(!tracked.staged.contains("unstaged change"));
    assert!(tracked.unstaged.contains("unstaged change"));
    assert!(tracked.untracked.is_empty());

    let untracked = GitClient::new().file_diff(&project, "new.txt").unwrap();
    assert!(untracked.staged.is_empty());
    assert!(untracked.unstaged.is_empty());
    assert!(untracked.untracked.contains("new file body"));
}

#[test]
fn single_side_diffs_keep_literal_paths_and_handle_removed_directories() {
    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    let client = GitClient::new();
    fs::create_dir(project.join("sub")).unwrap();
    fs::write(project.join("sub/[a].txt"), b"literal\xff\n").unwrap();
    fs::write(project.join("sub/a.txt"), "other\n").unwrap();
    git(&project, &["add", "sub"]);
    let staged = client.file_diff(&project, "sub/[a].txt").unwrap();
    assert!(staged.staged.contains("+literal�"));
    assert!(!staged.staged.contains("other"));
    assert!(staged.unstaged.is_empty() && staged.untracked.is_empty());
    git(&project, &["commit", "-qm", "add paths"]);
    fs::remove_dir_all(project.join("sub")).unwrap();
    let deleted = client.file_diff(&project, "sub/[a].txt").unwrap();
    assert!(deleted.unstaged.contains("-literal�"));
    assert!(!deleted.unstaged.contains("other"));
    assert!(deleted.staged.is_empty() && deleted.untracked.is_empty());
}

#[test]
fn revisions_track_repeated_edits_staging_and_deletion_with_unchanged_status_codes() {
    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    let file = project.join("tracked.txt");
    let client = GitClient::new();
    let snapshot = || {
        client
            .repository_status(&project)
            .unwrap()
            .changes
            .remove(0)
    };
    let edit = |text, seconds| {
        fs::write(&file, text).unwrap();
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_times(
                fs::FileTimes::new()
                    .set_modified(UNIX_EPOCH + std::time::Duration::new(seconds, 123_456_789)),
            )
            .unwrap();
    };
    edit("staged one\n", 1_700_000_000);
    git(&project, &["add", "tracked.txt"]);
    edit("working one\n", 1_700_000_001);
    let first = snapshot();
    edit("working two\n", 1_700_000_002);
    let second = snapshot();
    assert_eq!(first.index_status, second.index_status);
    assert_eq!(first.worktree_status, second.worktree_status);
    assert_ne!(first.modified_at, second.modified_at);
    assert_ne!(first.revision, second.revision);

    edit("staged two\n", 1_700_000_003);
    git(&project, &["add", "tracked.txt"]);
    edit("working two\n", 1_700_000_002);
    let staged = snapshot();
    assert_eq!(second.index_status, staged.index_status);
    assert_eq!(second.worktree_status, staged.worktree_status);
    assert_eq!(second.modified_at, staged.modified_at);
    assert_ne!(second.revision, staged.revision);

    fs::remove_file(&file).unwrap();
    let deleted = snapshot();
    assert_eq!(deleted.worktree_status, "D");
    assert_eq!(deleted.modified_at, None);
    assert_ne!(staged.revision, deleted.revision);
}

#[test]
fn non_repository_projects_return_an_empty_repository_snapshot() {
    let directory = tempdir().unwrap();
    let project = directory.path().join("plain-folder");
    fs::create_dir_all(&project).unwrap();

    let status = GitClient::new().repository_status(&project).unwrap();
    assert_eq!(status.repository_root, None);
    assert_eq!(status.branch, None);
    assert!(status.changes.is_empty());
}

#[test]
fn rejects_paths_outside_project_and_paths_that_are_not_changed() {
    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    fs::write(directory.path().join("outside.txt"), "outside\n").unwrap();

    assert!(matches!(
        GitClient::new().file_diff(&project, "../outside.txt"),
        Err(GitError::InvalidPath(_))
    ));
    assert!(matches!(
        GitClient::new().file_diff(&project, "tracked.txt"),
        Err(GitError::NotChanged(_))
    ));
}

#[test]
fn reports_git_command_failures() {
    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    let client = GitClient::with_executable(directory.path().join("missing-git"));

    assert!(matches!(
        client.repository_status(&project),
        Err(GitError::Unavailable { .. })
    ));
}

#[test]
fn porcelain_parser_rejects_malformed_records() {
    assert!(matches!(
        parse_status(b"M bad\0"),
        Err(GitError::MalformedStatus)
    ));
    assert!(parse_status(b"").unwrap().is_empty());
    assert!(parse_status(b"1 .M too-few-fields\0").is_err());
    assert!(parse_status(b"? \0").is_err());
    assert!(parse_status(b"? valid\0? missing terminator").is_err());
    assert!(parse_status(b"# branch.head main").is_err());
    assert!(parse_status(b"1 . N... 100644 100644 100644 head index path\0").is_err());
    assert!(parse_status(b"u UU N... 100644 100644 100644 100644 base ours theirs\0").is_err());
}

#[test]
fn porcelain_v2_preserves_paths_and_unmerged_status() {
    let changes = parse_status(b"1 .M N... 100644 100644 100644 head index path with spaces\0? line\nbreak\0u UU N... 100644 100644 100644 100644 base ours theirs conflict.txt\0").unwrap();
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[0].index_status, " ");
    assert_eq!(changes[0].worktree_status, "M");
    assert_eq!(changes[0].path, "path with spaces");
    assert_eq!(
        changes[0].revision,
        "1 .M N... 100644 100644 100644 head index "
    );
    assert_eq!(changes[1].index_status, "?");
    assert_eq!(changes[1].path, "line\nbreak");
    assert_eq!(changes[2].index_status, "U");
    assert_eq!(changes[2].worktree_status, "U");
    assert_eq!(changes[2].path, "conflict.txt");
}

#[test]
fn detects_repository_root_when_opening_a_nested_project_folder() {
    let directory = tempdir().unwrap();
    let repository = init_repository(directory.path());
    let nested_project = repository.join("nested");
    fs::create_dir(&nested_project).unwrap();
    fs::write(nested_project.join("nested.txt"), "nested change\n").unwrap();
    fs::write(
        repository.join("outside-project.txt"),
        "outside selected folder\n",
    )
    .unwrap();

    let status = GitClient::new().repository_status(&nested_project).unwrap();
    assert_eq!(
        status.repository_root.as_deref(),
        Some(
            repository
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .as_ref()
        )
    );
    assert_eq!(status.changes.len(), 1);
    assert_eq!(status.changes[0].path, "nested.txt");
    assert!(status.changes[0].modified_at.is_some());
    let diff = GitClient::new()
        .file_diff(&nested_project, "nested.txt")
        .unwrap();
    assert!(diff.untracked.contains("nested change"));

    git(&repository, &["add", "nested"]);
    git(&repository, &["commit", "-m", "Change selected project"]);
    git(&repository, &["add", "outside-project.txt"]);
    git(&repository, &["commit", "-m", "Change unrelated project"]);
    let commits = GitClient::new()
        .recent_commits(nested_project.to_str().unwrap())
        .unwrap();
    assert_eq!(commits.len(), 1);
    assert!(commits[0].ends_with("Change selected project"));
}

#[cfg(unix)]
#[test]
fn reports_git_command_failures_with_the_git_error_message() {
    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    let executable = directory.path().join("failing-git");
    crate::test_support::write_executable(
        &executable,
        "#!/bin/sh\necho 'intentional Git failure' >&2\nexit 42\n",
    );

    let result = GitClient::with_executable(executable).repository_status(&project);
    assert!(
        matches!(
            &result,
            Err(GitError::CommandFailed { message, .. }) if message == "intentional Git failure"
        ),
        "unexpected Git result: {result:?}"
    );
}

#[cfg(unix)]
#[test]
fn streamed_status_propagates_git_failure_even_after_partial_output() {
    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    let executable = directory.path().join("partial-status");
    crate::test_support::write_executable(
        &executable,
        r#"#!/bin/sh
if test "$4" = status; then
    printf '? valid\0malformed\0'
    echo 'status failed' >&2
    exit 42
fi
exec git "$@"
"#,
    );
    let error = GitClient::with_executable(executable)
        .repository_status(project)
        .unwrap_err();
    assert!(matches!(error, GitError::CommandFailed { message, .. } if message == "status failed"));
}

#[cfg(unix)]
#[test]
fn refuses_to_diff_symlinks_that_escape_the_selected_project() {
    use std::os::unix::fs::symlink;

    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    let outside = directory.path().join("outside.txt");
    fs::write(&outside, "outside\n").unwrap();
    symlink(&outside, project.join("linked.txt")).unwrap();
    git(&project, &["add", "linked.txt"]);

    assert!(matches!(
        GitClient::new().file_diff(&project, "linked.txt"),
        Err(GitError::Project(ProjectError::OutsideProject { .. }))
    ));
    symlink(directory.path(), project.join("linked-directory")).unwrap();
    assert!(matches!(
        GitClient::new().file_diff(&project, "linked-directory/gone.txt"),
        Err(GitError::OutsideProject(_))
    ));
}

#[test]
fn switch_conflict_reports_the_next_step_without_listing_files() {
    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    let file = project.join("readme.md");
    fs::write(&file, "base\n").unwrap();
    git(&project, &["add", "readme.md"]);
    git(&project, &["commit", "-m", "init"]);
    git(&project, &["branch", "target"]);
    fs::write(&file, "current\n").unwrap();
    git(&project, &["commit", "-am", "update"]);
    fs::write(&file, "local\n").unwrap();

    let error = GitClient::new()
        .switch_branch(&project, "target")
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Commit or stash your changes before switching to target."
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "local\n");
}

#[test]
fn switches_to_local_and_remote_branches_and_rejects_invalid_names() {
    let directory = tempdir().unwrap();
    let project = init_repository(directory.path());
    fs::write(project.join("readme.md"), "base\n").unwrap();
    git(&project, &["add", "readme.md"]);
    git(&project, &["commit", "-m", "init"]);
    git(&project, &["branch", "feat/local"]);

    let remote = directory.path().join("remote.git");
    fs::create_dir(&remote).unwrap();
    git(&remote, &["init", "--bare"]);
    git(
        &project,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&project, &["push", "origin", "HEAD:refs/heads/feat/remote"]);
    git(&project, &["fetch", "origin"]);

    let client = GitClient::new();
    let status = client.switch_branch(&project, "feat/local").unwrap();
    assert_eq!(status.branch.as_deref(), Some("feat/local"));

    let status = client
        .switch_branch(&project, "origin/feat/remote")
        .unwrap();
    assert_eq!(status.branch.as_deref(), Some("feat/remote"));

    assert!(client.switch_branch(&project, "--force").is_err());
    assert!(client.switch_branch(&project, "   ").is_err());
}

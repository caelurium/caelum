use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

use serde_json::Value;
use tempfile::TempDir;

use super::{execute_with, prepare_checkout, worktree, Policy};

const THREAD_ID: &str = "11111111-1111-1111-1111-111111111111";

const SERVER_TEMPLATE: &str = r#"#!/usr/bin/env python3
import json, os, subprocess, sys, time
directory = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(directory, "args"), "w") as f:
    f.write("\n".join(sys.argv[1:]))
with open(os.path.join(directory, "cwd"), "w") as f:
    f.write(os.getcwd())
with open(os.path.join(directory, "env"), "w") as f:
    f.write("\n".join(f"{key}={value}" for key, value in os.environ.items()))
thread_id = "__THREAD_ID__"
turn_id = "22222222-2222-2222-2222-222222222222"

def send(value):
    sys.stdout.write(json.dumps(value) + "\n")
    sys.stdout.flush()

def complete():
    send({"method": "item/completed", "params": {"threadId": thread_id, "turnId": turn_id, "completedAtMs": 0, "item": {"id": "item-1", "type": "agentMessage", "text": "Automation complete."}}})
    send({"method": "turn/completed", "params": {"threadId": thread_id, "turn": {"id": turn_id, "status": "completed", "items": [], "error": None}}})

for line in sys.stdin:
    message = json.loads(line)
    method = message.get("method")
    request_id = message.get("id")
    if method == "initialize":
        send({"id": request_id, "result": {"userAgent": "codex_cli_rs/0.174.0"}})
    elif method == "initialized":
        pass
    elif method == "thread/start":
        with open(os.path.join(directory, "thread"), "w") as f:
            f.write(json.dumps(message.get("params")))
__THREAD_BEHAVIOR__
    elif method == "turn/start":
        with open(os.path.join(directory, "turn"), "w") as f:
            f.write(json.dumps(message.get("params")))
        send({"id": request_id, "result": {"turn": {"id": turn_id, "status": "inProgress"}}})
__TURN_BEHAVIOR__
"#;

struct TestRepo {
    _temp: TempDir,
    root: PathBuf,
    base: String,
}

impl TestRepo {
    fn new() -> Self {
        Self::with_files(&[("tracked.txt", "tracked content\n")])
    }

    fn with_files(files: &[(&str, &str)]) -> Self {
        let temp = tempfile::tempdir().expect("create test directory");
        let root = temp.path().join("repo");
        fs::create_dir(&root).expect("create repository");
        git_output(&root, &["init", "-q"]);
        git_output(&root, &["config", "user.email", "test@example.com"]);
        git_output(&root, &["config", "user.name", "Test"]);
        for (path, contents) in files {
            let path = root.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create fixture directory");
            }
            fs::write(path, contents).expect("write fixture");
        }
        git_output(&root, &["add", "-A"]);
        git_output(&root, &["commit", "-qm", "initial"]);
        let base = git_text(&root, &["rev-parse", "HEAD"]);
        Self {
            _temp: temp,
            root,
            base,
        }
    }

    fn git(&self, args: &[&str]) -> String {
        git_text(&self.root, args)
    }
}

struct CheckoutGuard {
    repository: PathBuf,
    checkout: PathBuf,
}

impl CheckoutGuard {
    fn new(repository: &Path, checkout: &Path) -> Self {
        Self {
            repository: repository.to_path_buf(),
            checkout: checkout.to_path_buf(),
        }
    }
}

impl Drop for CheckoutGuard {
    fn drop(&mut self) {
        let _ = Command::new("git")
            .arg("-C")
            .arg(&self.repository)
            .args(["worktree", "remove", "--force", "--"])
            .arg(&self.checkout)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output();
        if let Some(parent) = self.checkout.parent() {
            let _ = fs::remove_dir_all(parent);
        }
    }
}

fn git_command(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

fn git_output(directory: &Path, args: &[&str]) -> Output {
    let output = git_command(directory).args(args).output().expect("run Git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn git_text(directory: &Path, args: &[&str]) -> String {
    String::from_utf8_lossy(&git_output(directory, args).stdout)
        .trim()
        .to_owned()
}

fn write_fake_server(directory: &Path, scenario: &str) -> PathBuf {
    let thread_behavior = if scenario == "no_session" {
        r#"        send({"id": request_id, "result": {"thread": {}}})"#
    } else {
        r#"        send({"id": request_id, "result": {"thread": {"id": thread_id, "cwd": os.getcwd()}}})"#
    };
    let turn_behavior = match scenario {
        "write" => {
            r#"        open(os.path.join(os.getcwd(), "generated.txt"), "w").write("generated\n")
        complete()"#
        }
        "ignored" => {
            r#"        os.makedirs(os.path.join(os.getcwd(), "ignored"), exist_ok=True)
        open(os.path.join(os.getcwd(), "ignored", "generated.txt"), "w").write("generated\n")
        complete()"#
        }
        "fail" => {
            r#"        send({"method": "turn/completed", "params": {"threadId": thread_id, "turn": {"id": turn_id, "status": "failed", "error": {"message": "model unavailable"}, "items": []}}})"#
        }
        "git_metadata" => {
            r#"        open(os.path.join(os.getcwd(), ".git"), "w").write("gitdir: /tmp/elsewhere\n")
        complete()"#
        }
        "timeout" => {
            r#"        import fcntl
        with open(os.path.join(directory, "starting"), "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            subprocess.Popen(["sleep", "30"], stdout=lock)
        os.rename(lock.name, os.path.join(directory, "started"))
        time.sleep(30)"#
        }
        "request" => {
            r#"        send({"method": "item/tool/requestUserInput", "id": 99, "params": {}})
        time.sleep(30)"#
        }
        _ => "        complete()",
    };
    let script = SERVER_TEMPLATE
        .replace("__THREAD_ID__", THREAD_ID)
        .replace("__THREAD_BEHAVIOR__", thread_behavior)
        .replace("__TURN_BEHAVIOR__", turn_behavior);
    let executable = directory.join("fake-codex");
    crate::test_support::write_executable(&executable, script);
    executable
}

fn contains_pair(values: &[&str], first: &str, second: &str) -> bool {
    values
        .windows(2)
        .any(|pair| pair[0] == first && pair[1] == second)
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn prepares_detached_checkout_at_verified_commit_without_hooks_or_filters() {
    let repo = TestRepo::with_files(&[
        ("tracked.txt", "tracked content\n"),
        (".gitattributes", "*.txt filter=evil\n"),
    ]);
    let filter_marker = repo.root.join("filter-marker");
    let hook_marker = repo.root.join("hook-marker");
    repo.git(&[
        "config",
        "filter.evil.smudge",
        &format!("sh -c 'echo filtered >> {}; cat'", filter_marker.display()),
    ]);
    repo.git(&["config", "filter.evil.required", "true"]);
    let hook = repo.root.join(".git/hooks/post-checkout");
    crate::test_support::write_executable(
        &hook,
        format!("#!/bin/sh\necho hooked > '{}'\n", hook_marker.display()),
    );

    let first = prepare_checkout(&repo.root, "run/one", Some(&repo.base), None, None).unwrap();
    let first_guard = CheckoutGuard::new(&repo.root, &first);
    let second = prepare_checkout(&repo.root, "run/two", None, None, None).unwrap();
    let second_guard = CheckoutGuard::new(&repo.root, &second);

    assert_ne!(first, second);
    assert!(!first.starts_with(&repo.root));
    assert!(!repo.root.starts_with(&first));
    assert!(!filter_marker.exists());
    assert!(!hook_marker.exists());
    assert_eq!(
        fs::read_to_string(first.join("tracked.txt")).unwrap(),
        "tracked content\n"
    );
    assert_eq!(git_text(&first, &["rev-parse", "HEAD"]), repo.base);
    assert_eq!(
        git_text(&first, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "HEAD"
    );
    drop(first_guard);
    drop(second_guard);
}

#[test]
fn rejects_tracked_symlinks_in_the_managed_checkout() {
    let repo = TestRepo::new();
    std::os::unix::fs::symlink("/etc/passwd", repo.root.join("escape")).unwrap();
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-qm", "add symlink"]);

    let error = prepare_checkout(&repo.root, "run-symlink", None, None, None).unwrap_err();
    assert!(error.contains("symlink"), "{error}");
}

#[test]
fn fetches_an_unmerged_pull_request_head_without_writing_refs_or_fetch_head() {
    let repo = TestRepo::new();
    let remote = repo._temp.path().join("remote.git");
    let output = git_command(repo._temp.path())
        .args(["init", "--bare", "-q"])
        .arg(&remote)
        .output()
        .unwrap();
    assert!(output.status.success());
    repo.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    repo.git(&["push", "-q", "origin", "HEAD:refs/heads/main"]);

    let contributor = repo._temp.path().join("contributor");
    let output = git_command(repo._temp.path())
        .args(["clone", "-q"])
        .arg(&remote)
        .arg(&contributor)
        .output()
        .unwrap();
    assert!(output.status.success());
    git_output(&contributor, &["config", "user.email", "test@example.com"]);
    git_output(&contributor, &["config", "user.name", "Test"]);
    fs::write(contributor.join("pull-request.txt"), "unmerged\n").unwrap();
    git_output(&contributor, &["add", "-A"]);
    git_output(&contributor, &["commit", "-qm", "pull request head"]);
    let head = git_text(&contributor, &["rev-parse", "HEAD"]);
    git_output(
        &contributor,
        &["push", "-q", "origin", "HEAD:refs/pull/7/head"],
    );

    let before = repo.git(&["for-each-ref", "--format=%(refname)"]);
    assert!(!repo.root.join(".git/FETCH_HEAD").exists());
    let absent = git_command(&repo.root)
        .args(["cat-file", "-e", &format!("{head}^{{commit}}")])
        .output()
        .unwrap();
    assert!(!absent.status.success());

    worktree::fetch_pull_request_for_test(&repo.root, 7).unwrap();

    assert_eq!(git_text(&repo.root, &["cat-file", "-t", &head]), "commit");
    let after = repo.git(&["for-each-ref", "--format=%(refname)"]);
    assert_eq!(before, after);
    assert!(!repo.root.join(".git/FETCH_HEAD").exists());
}

#[test]
fn event_base_fetch_validates_origin_and_rejects_a_force_pushed_head() {
    let repo = TestRepo::new();
    let remote = repo._temp.path().join("event-remote.git");
    let output = git_command(repo._temp.path())
        .args(["init", "--bare", "-q"])
        .arg(&remote)
        .output()
        .unwrap();
    assert!(output.status.success());
    repo.git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    repo.git(&["push", "-q", "origin", "HEAD:refs/heads/main"]);

    let contributor = repo._temp.path().join("event-contributor");
    let output = git_command(repo._temp.path())
        .args(["clone", "-q"])
        .arg(&remote)
        .arg(&contributor)
        .output()
        .unwrap();
    assert!(output.status.success());
    git_output(&contributor, &["config", "user.email", "test@example.com"]);
    git_output(&contributor, &["config", "user.name", "Test"]);
    fs::write(contributor.join("first.txt"), "first\n").unwrap();
    git_output(&contributor, &["add", "-A"]);
    git_output(&contributor, &["commit", "-qm", "first head"]);
    let first = git_text(&contributor, &["rev-parse", "HEAD"]);
    git_output(
        &contributor,
        &["push", "-q", "origin", "HEAD:refs/pull/7/head"],
    );
    git_output(
        &contributor,
        &["push", "-q", "origin", "HEAD:refs/pull/8/head"],
    );

    git_output(&contributor, &["checkout", "-q", "--orphan", "rewrite"]);
    git_output(&contributor, &["rm", "-q", "-rf", "."]);
    fs::write(contributor.join("second.txt"), "second\n").unwrap();
    git_output(&contributor, &["add", "-A"]);
    git_output(&contributor, &["commit", "-qm", "unrelated rewrite"]);
    git_output(
        &contributor,
        &["push", "-q", "--force", "origin", "HEAD:refs/pull/7/head"],
    );

    let error = worktree::fetch_event_base_for_test(
        &repo.root,
        &repo.root,
        Some(&first),
        Some("example/repo"),
        Some(7),
        Some("other/repo"),
    )
    .unwrap_err();
    assert!(error.contains("does not match"), "{error}");

    let error = worktree::fetch_event_base_for_test(
        &repo.root,
        &repo.root,
        Some(&first),
        Some("example/repo"),
        Some(7),
        Some("example/repo"),
    )
    .unwrap_err();
    assert!(error.contains("no longer points"), "{error}");

    worktree::fetch_event_base_for_test(
        &repo.root,
        &repo.root,
        Some(&first),
        Some("example/repo"),
        Some(8),
        Some("example/repo"),
    )
    .unwrap();
    assert_eq!(git_text(&repo.root, &["cat-file", "-t", &first]), "commit");
}

#[test]
fn rejects_invalid_bases_and_unsafe_roots() {
    let repo = TestRepo::new();
    let error = prepare_checkout(&repo.root, "run", Some("deadbeef"), None, None).unwrap_err();
    assert!(error.contains("full commit ID"));
    assert!(prepare_checkout(&repo.root, "run", Some(&"0".repeat(40)), None, None).is_err());
    let tree = repo.git(&["rev-parse", "HEAD^{tree}"]);
    assert!(prepare_checkout(&repo.root, "run", Some(&tree), None, None).is_err());
    let unsafe_root = repo.root.join("managed");
    let error = worktree::prepare(
        &repo.root,
        "run",
        None,
        None,
        None,
        Some(std::slice::from_ref(&unsafe_root)),
    )
    .err()
    .expect("unsafe root must fail");
    assert!(error.contains("inside"));
    assert!(!unsafe_root.exists());

    let not_repository = tempfile::tempdir().unwrap();
    assert!(prepare_checkout(not_repository.path(), "run", None, None, None).is_err());
}

#[test]
fn executes_codex_through_app_server_with_explicit_unattended_arguments() {
    let repo = TestRepo::new();
    let fake = write_fake_server(repo._temp.path(), "complete");
    let outcome = execute_with(
        &repo.root,
        "run-1",
        "Summarize the repository.",
        Policy::ReadOnly,
        Some(&repo.base),
        Some(&fake),
        Duration::from_secs(5),
    );
    let checkout = outcome.checkout.clone().expect("managed checkout");
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert_eq!(outcome.result.as_deref(), Ok("Automation complete."));
    assert_eq!(outcome.session_id.as_deref(), Some(THREAD_ID));
    let args = fs::read_to_string(repo._temp.path().join("args")).unwrap();
    let args: Vec<_> = args.lines().collect();
    assert_eq!(args.first().copied(), Some("app-server"));
    for required in ["--listen", "stdio://", "--session-source", "vscode"] {
        assert!(args.contains(&required), "missing {required}");
    }
    assert!(args.contains(&"--strict-config"));
    for (key, value) in [
        ("approval_policy", "\"never\""),
        ("mcp_servers", "{}"),
        ("features.hooks", "false"),
        ("web_search", "\"disabled\""),
        ("model_providers", "{}"),
    ] {
        assert!(
            contains_pair(&args, "-c", &format!("{key}={value}")),
            "missing {key}"
        );
    }
    assert!(!args.contains(&"--dangerously-bypass-approvals-and-sandbox"));
    assert_eq!(
        fs::read_to_string(repo._temp.path().join("cwd"))
            .unwrap()
            .trim(),
        checkout.to_string_lossy()
    );
    let thread = read_json(&repo._temp.path().join("thread"));
    assert_eq!(thread["sandbox"], "read-only");
    assert_eq!(thread["approvalPolicy"], "never");
    assert_eq!(thread["cwd"], checkout.to_string_lossy().as_ref());
    assert_eq!(thread["historyMode"], "paginated");
    assert_eq!(thread["environments"][0]["environmentId"], "local");
    let turn = read_json(&repo._temp.path().join("turn"));
    assert_eq!(turn["input"][0]["text"], "Summarize the repository.");
    assert_eq!(turn["approvalPolicy"], "never");
    assert_eq!(turn["sandboxPolicy"]["type"], "readOnly");
    assert_eq!(turn["sandboxPolicy"]["networkAccess"], false);
    let environment = fs::read_to_string(repo._temp.path().join("env")).unwrap();
    assert!(environment
        .lines()
        .any(|line| line == "GIT_CONFIG_NOSYSTEM=1"));
    assert!(environment
        .lines()
        .any(|line| line == "GIT_TERMINAL_PROMPT=0"));
    let codex_home = environment
        .lines()
        .find_map(|line| line.strip_prefix("CODEX_HOME="))
        .expect("isolated Codex home");
    assert!(!codex_home.is_empty());
    assert!(!Path::new(codex_home).join("config.toml").exists());
    assert!(!environment.lines().any(|line| line.starts_with("GIT_DIR=")));
    assert!(!environment
        .lines()
        .any(|line| line.starts_with("BASH_ENV=")));
    assert!(!environment
        .lines()
        .any(|line| line.starts_with("NODE_OPTIONS=")));
}

#[test]
fn model_and_effort_are_sent_to_the_codex_thread_and_turn() {
    let repo = TestRepo::new();
    let fake = write_fake_server(repo._temp.path(), "complete");
    let outcome = super::execute_with_options(
        &repo.root,
        "run-model",
        "Use the selected model.",
        Policy::ReadOnly,
        Some(&repo.base),
        None,
        None,
        Some("gpt-6.1-sol"),
        Some("high"),
        Some(&fake),
        Duration::from_secs(5),
    );
    let checkout = outcome.checkout.clone().expect("managed checkout");
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert_eq!(outcome.result.as_deref(), Ok("Automation complete."));
    assert_eq!(
        read_json(&repo._temp.path().join("thread"))["model"],
        "gpt-6.1-sol"
    );
    assert_eq!(read_json(&repo._temp.path().join("turn"))["effort"], "high");
}

#[test]
fn codex_rejects_repository_configuration_before_the_prompt() {
    let repo = TestRepo::with_files(&[
        ("tracked.txt", "tracked content\n"),
        (".codex/config.toml", "model = \"custom\"\n"),
    ]);
    let fake = write_fake_server(repo._temp.path(), "complete");
    let outcome = execute_with(
        &repo.root,
        "run-repo-config",
        "Do work.",
        Policy::ReadOnly,
        Some(&repo.base),
        Some(&fake),
        Duration::from_secs(5),
    );
    let checkout = outcome.checkout.clone().expect("managed checkout");
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert!(outcome
        .result
        .as_ref()
        .is_err_and(|error| error.contains("repository customization")));
    assert!(outcome.session_id.is_none());
}

#[test]
fn workspace_write_allows_changes_inside_the_managed_checkout() {
    let repo = TestRepo::new();
    let fake = write_fake_server(repo._temp.path(), "write");
    let outcome = execute_with(
        &repo.root,
        "run-write",
        "Generate a file.",
        Policy::WorktreeWrite,
        Some(&repo.base),
        Some(&fake),
        Duration::from_secs(5),
    );
    let checkout = outcome.checkout.clone().expect("managed checkout");
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert!(outcome.result.is_ok(), "{:?}", outcome.result);
    assert_eq!(
        fs::read_to_string(checkout.join("generated.txt")).unwrap(),
        "generated\n"
    );
    let thread = read_json(&repo._temp.path().join("thread"));
    assert_eq!(thread["sandbox"], "workspace-write");
    let turn = read_json(&repo._temp.path().join("turn"));
    assert_eq!(turn["sandboxPolicy"]["type"], "workspaceWrite");
    assert_eq!(turn["sandboxPolicy"]["networkAccess"], false);
    assert_eq!(turn["sandboxPolicy"]["excludeSlashTmp"], true);
}

#[test]
fn workspace_write_rejects_changed_git_metadata() {
    let repo = TestRepo::new();
    let fake = write_fake_server(repo._temp.path(), "git_metadata");
    let outcome = execute_with(
        &repo.root,
        "run-git-metadata",
        "Rewrite the repository pointer.",
        Policy::WorktreeWrite,
        Some(&repo.base),
        Some(&fake),
        Duration::from_secs(5),
    );
    let checkout = outcome.checkout.clone().expect("managed checkout");
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert!(outcome
        .result
        .as_ref()
        .is_err_and(|error| error.contains("Git metadata")));
}

#[test]
fn read_only_policy_rejects_checkout_changes() {
    let repo = TestRepo::with_files(&[
        ("tracked.txt", "tracked content\n"),
        (".gitignore", "ignored/\n"),
    ]);
    let fake = write_fake_server(repo._temp.path(), "ignored");
    let outcome = execute_with(
        &repo.root,
        "run-read",
        "Try to write.",
        Policy::ReadOnly,
        Some(&repo.base),
        Some(&fake),
        Duration::from_secs(5),
    );
    let checkout = outcome.checkout.clone().expect("managed checkout");
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert!(outcome
        .result
        .as_ref()
        .is_err_and(|error| error.contains("Read-only Codex run")));
    assert!(checkout.join("ignored/generated.txt").exists());
}

#[test]
fn resolves_symlinked_projects_outside_the_primary_checkout() {
    let repo = TestRepo::new();
    let link = repo._temp.path().join("project-link");
    std::os::unix::fs::symlink(&repo.root, &link).unwrap();
    let checkout = prepare_checkout(&link, "run-link", None, None, None).unwrap();
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert!(!checkout.starts_with(&repo.root));
    assert_eq!(
        fs::read_to_string(checkout.join("tracked.txt")).unwrap(),
        "tracked content\n"
    );
}

#[test]
fn failed_turn_keeps_the_checkout_and_session_for_reopening() {
    let repo = TestRepo::new();
    let fake = write_fake_server(repo._temp.path(), "fail");
    let outcome = execute_with(
        &repo.root,
        "run-fail",
        "Fail.",
        Policy::WorktreeWrite,
        None,
        Some(&fake),
        Duration::from_secs(5),
    );
    let checkout = outcome.checkout.clone().expect("managed checkout");
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert!(outcome
        .result
        .as_ref()
        .is_err_and(|error| error.contains("model unavailable")));
    assert_eq!(outcome.session_id.as_deref(), Some(THREAD_ID));
}

#[test]
fn missing_session_id_fails_closed() {
    let repo = TestRepo::new();
    let fake = write_fake_server(repo._temp.path(), "no_session");
    let outcome = execute_with(
        &repo.root,
        "run-no-session",
        "Finish.",
        Policy::ReadOnly,
        None,
        Some(&fake),
        Duration::from_secs(5),
    );
    let checkout = outcome.checkout.clone().expect("managed checkout");
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert!(outcome
        .result
        .as_ref()
        .is_err_and(|error| error.contains("session ID")));
    assert!(outcome.session_id.is_none());
}

#[test]
fn interactive_provider_requests_fail_closed() {
    let repo = TestRepo::new();
    let fake = write_fake_server(repo._temp.path(), "request");
    let outcome = execute_with(
        &repo.root,
        "run-request",
        "Ask a question.",
        Policy::ReadOnly,
        None,
        Some(&fake),
        Duration::from_secs(5),
    );
    let checkout = outcome.checkout.clone().expect("managed checkout");
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert!(outcome
        .result
        .as_ref()
        .is_err_and(|error| error.contains("interactive")));
    assert_eq!(outcome.session_id.as_deref(), Some(THREAD_ID));
}

#[test]
fn timeout_reaps_the_entire_codex_process_group() {
    let repo = TestRepo::new();
    let fake = write_fake_server(repo._temp.path(), "timeout");
    let outcome = execute_with(
        &repo.root,
        "run-timeout",
        "Wait.",
        Policy::WorktreeWrite,
        None,
        Some(&fake),
        Duration::from_secs(1),
    );
    let checkout = outcome.checkout.clone().expect("managed checkout");
    let _guard = CheckoutGuard::new(&repo.root, &checkout);

    assert!(outcome
        .result
        .as_ref()
        .is_err_and(|error| error.contains("timed out")));
    // Only the grandchild holds the lock after spawn. A timeout before
    // it even started must not count as a successful process-group kill.
    let lock = fs::File::open(repo._temp.path().join("started")).expect("grandchild started");
    crate::automations::tests::wait_until("grandchild exit", Duration::from_secs(2), || {
        lock.try_lock().is_ok()
    });
}

#[test]
fn missing_executable_and_empty_prompt_do_not_create_checkouts() {
    let repo = TestRepo::new();
    let missing = repo._temp.path().join("missing-codex");
    let outcome = execute_with(
        &repo.root,
        "run-missing",
        "Run.",
        Policy::ReadOnly,
        None,
        Some(&missing),
        Duration::from_secs(1),
    );
    assert!(outcome
        .result
        .unwrap_err()
        .contains("Codex executable was not found"));
    assert!(outcome.checkout.is_none());

    let outcome = execute_with(
        &repo.root,
        "run-empty",
        "   ",
        Policy::ReadOnly,
        None,
        None,
        Duration::from_secs(1),
    );
    assert!(outcome
        .result
        .unwrap_err()
        .contains("prompt cannot be empty"));
    assert!(outcome.checkout.is_none());
}

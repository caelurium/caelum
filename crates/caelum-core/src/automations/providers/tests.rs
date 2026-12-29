use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::{antigravity, opencode, run, Policy};
use crate::automations::tests::git_output as git;

fn executable(directory: &Path, name: &str, body: &str) -> PathBuf {
    let path = directory.join(name);
    fs::write(&path, body).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn rules(value: &Value, key: &str) -> Vec<(String, String, String)> {
    value[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| {
            (
                rule["action"].as_str().unwrap().to_owned(),
                rule["resource"].as_str().unwrap().to_owned(),
                rule["effect"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn has_rule(rules: &[(String, String, String)], action: &str, effect: &str) -> bool {
    rules
        .iter()
        .any(|(rule, _, result)| rule == action && result == effect)
}

#[test]
fn open_code_rejects_effort_without_an_explicit_model_before_starting() {
    let outcome = opencode::execute(
        Path::new("/nonexistent/project"),
        "run",
        "prompt",
        Policy::ReadOnly,
        None,
        None,
        None,
        None,
        Some("high"),
    );
    assert!(outcome
        .result
        .as_ref()
        .is_err_and(|error| error.contains("provider/model")));
}

#[test]
fn open_code_config_denies_tools_and_keeps_reads_inside_the_checkout() {
    let read_only = opencode::config(Policy::ReadOnly, Some(Path::new("/Users/test/project")));
    let permissions = rules(&read_only, "permissions");
    assert_eq!(permissions[0], ("*".into(), "*".into(), "deny".into()));
    assert!(has_rule(&permissions, "read", "allow"));
    assert!(!has_rule(&permissions, "edit", "allow"));
    assert!(permissions
        .iter()
        .any(|rule| rule.0 == "external_directory" && rule.2 == "deny"));
    assert!(permissions
        .iter()
        .any(|rule| rule.0 == "edit" && rule.1 == ".git" && rule.2 == "deny"));
    assert!(permissions
        .iter()
        .any(|rule| rule.0 == "read" && rule.1 == "/Users/test/project/*" && rule.2 == "deny"));
    assert_eq!(read_only["formatter"], false);
    assert_eq!(read_only["lsp"], false);
    let policies = rules(&read_only, "policies");
    for action in ["plugin.use", "mcp.use", "skill.use", "websearch.use"] {
        assert!(policies
            .iter()
            .any(|rule| rule.0 == action && rule.2 == "deny"));
    }

    let writable = opencode::config(Policy::WorktreeWrite, None);
    for config in [&read_only, &writable] {
        let agent = &config["agents"]["caelum-automation"];
        assert_eq!(agent["permissions"], config["permissions"]);
        assert!(agent["system"]
            .as_str()
            .unwrap()
            .contains("running in an isolated checkout"));
        let permissions = rules(config, "permissions");
        let index = |resource: &str| permissions.iter().position(|r| r.1 == resource).unwrap();
        assert!(index("*.env.*") < index("*.env.example"));
        assert!(index("*.env.example") < index(".git"));
        let external = permissions
            .iter()
            .position(|r| r.0 == "external_directory")
            .unwrap();
        assert!(index("*/.git/*") < external);
    }
    let permissions = rules(&writable, "permissions");
    assert!(has_rule(&permissions, "edit", "allow"));
    assert!(!permissions
        .iter()
        .any(|rule| rule.0 == "edit" && rule.1 == "*" && rule.2 == "deny"));
}

#[test]
fn open_code_passes_model_and_effort_to_the_run_command() {
    let root = tempfile::tempdir().unwrap();
    let checkout = root.path().join("checkout");
    fs::create_dir_all(&checkout).unwrap();
    let script = executable(
        root.path(),
        "opencode",
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then printf 'opencode v2.4.4\n'; exit 0; fi
case " $* " in
  *" --model provider/model#high "*) ;;
  *) exit 30 ;;
esac
printf '%s\n' '{"type":"step_start","sessionID":"ses_model"}'
printf '%s\n' '{"type":"text","sessionID":"ses_model","part":{"id":"p","text":"done"}}'
"#,
    );
    let (result, session) = opencode::execute_at(
        &checkout,
        "test prompt",
        Policy::ReadOnly,
        Some("provider/model"),
        Some("high"),
        &script,
        None,
    );
    assert_eq!(result.unwrap(), "done");
    assert_eq!(session.as_deref(), Some("ses_model"));
}

#[test]
fn open_code_local_stdout_requires_utf8_and_supplies_empty_turn_text() {
    let root = tempfile::tempdir().unwrap();
    let run = |prefix: &str| {
        let script = executable(
            root.path(),
            "opencode",
            &format!("#!/bin/sh\n{prefix}\nprintf '%s\\n' '{{\"sessionID\":\"ses_empty\"}}'\n"),
        );
        opencode::execute_at(
            root.path(),
            "prompt",
            Policy::ReadOnly,
            None,
            None,
            &script,
            None,
        )
    };
    assert_eq!(
        run("").0.unwrap(),
        "OpenCode completed the automation turn."
    );
    let (result, session) = run("printf '\\377\\n'");
    assert!(result.unwrap_err().contains("UTF-8"));
    assert!(session.is_none());
}

#[test]
fn open_code_events_recover_the_session_and_text_blocks() {
    let parsed = opencode::parse_events(
        br#"{"type":"step_start","sessionID":"ses_abc123"}
{"type":"text","sessionID":"ses_abc123","part":{"id":"prt_1","text":"first "}}
{"type":"text","sessionID":"ses_abc123","part":{"id":"prt_1","text":"answer"}}
{"type":"text","sessionID":"ses_abc123","part":{"id":"prt_2","text":"second"}}
"#,
    );
    assert_eq!(parsed.session_id.as_deref(), Some("ses_abc123"));
    assert_eq!(parsed.text, "first answer\n\nsecond");
    assert!(parsed.error.is_none());

    let failed = opencode::parse_events(
        br#"{"type":"error","sessionID":"ses_abc123","error":{"message":"rate limited"}}"#,
    );
    assert_eq!(failed.session_id.as_deref(), Some("ses_abc123"));
    assert_eq!(failed.error.as_deref(), Some("rate limited"));

    let escaped = opencode::parse_events(
        br#"{"type":"text","sessionID":"ses_bad/route","part":{"id":"prt_1","text":"x"}}"#,
    );
    assert!(escaped.session_id.is_none());
}

#[test]
fn open_code_runs_standalone_with_a_private_restricted_config() {
    let root = tempfile::tempdir().unwrap();
    let checkout = root.path().join("checkout");
    fs::create_dir_all(&checkout).unwrap();
    let script = executable(
        root.path(),
        "opencode",
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then printf 'opencode v2.4.4\n'; exit 0; fi
[ "$1" = "run" ] || exit 10
[ "$2" = "--standalone" ] || exit 11
[ "$3" = "--format" ] || exit 12
[ "$4" = "json" ] || exit 13
[ "$5" = "--agent" ] || exit 14
[ "$6" = "caelum-automation" ] || exit 15
[ "$7" = "--" ] || exit 16
case " $* " in
  *" --auto "*) exit 17 ;;
esac
[ "$OPENCODE_CONFIG_PROJECT_DISABLE" = "1" ] || exit 20
[ "$OPENCODE_CONFIG_DIR" != "$PWD" ] || exit 21
case "$OPENCODE_CONFIG_CONTENT" in
  *caelum-automation*) ;;
  *) exit 22 ;;
esac
case "$OPENCODE_CONFIG_CONTENT" in
  *'"shell"'*) ;;
  *) exit 23 ;;
esac
printf '%s\n' '{"type":"text","sessionID":"ses_test1234","part":{"id":"prt_1","text":"automation result"}}'
"#,
    );
    opencode::check_version(&script).unwrap();
    let (result, session) = opencode::execute_at(
        &checkout,
        "test prompt",
        Policy::ReadOnly,
        None,
        None,
        &script,
        None,
    );
    assert_eq!(result.unwrap(), "automation result");
    assert_eq!(session.as_deref(), Some("ses_test1234"));
}

#[test]
fn antigravity_settings_deny_shell_network_and_primary_checkout() {
    let checkout = Path::new("/tmp/caelum-checkout");
    let primary = Path::new("/Users/test/project");
    let read_only = antigravity::settings(Policy::ReadOnly, checkout, Some(primary));
    let deny = read_only["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(deny.contains(&"command(*)"));
    assert!(deny.contains(&"write_file(*)"));
    assert!(deny.contains(&"edit_file(*)"));
    assert!(deny.contains(&"delete_file(*)"));
    assert!(deny.contains(&"mcp(*)"));
    assert!(deny.contains(&"unsandboxed(*)"));
    assert!(deny.iter().any(|rule| rule.contains("/.git")));
    assert!(deny.contains(&"read_file(/Users/test/project)"));
    assert_eq!(read_only["toolPermission"], "always-proceed");
    assert_eq!(read_only["enableTerminalSandbox"], true);
    assert_eq!(read_only["allowNonWorkspaceAccess"], false);

    let writable = antigravity::settings(Policy::WorktreeWrite, checkout, Some(primary));
    let deny = writable["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(!deny.contains(&"write_file(*)"));
    assert!(deny.contains(&"command(*)"));
    assert!(deny.contains(&"unsandboxed(*)"));
    assert!(deny.contains(&"write_file(/Users/test/project)"));
    assert_eq!(writable["toolPermission"], "proceed-in-sandbox");
    let allow = writable["permissions"]["allow"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(allow.contains(&"write_file(/tmp/caelum-checkout)"));
    assert!(allow.contains(&"edit_file(/tmp/caelum-checkout)"));
}

#[test]
fn antigravity_local_home_protection_is_independent_of_primary() {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let ssh = home.join(".ssh");
    let checkout = ssh.join("worktree");
    for primary in [None, Some(ssh.as_path())] {
        let settings = antigravity::settings(Policy::ReadOnly, &checkout, primary);
        let deny = settings["permissions"]["deny"].as_array().unwrap();
        assert!(!deny.contains(&Value::String(format!("read_file({})", ssh.display()))));
        assert!(deny.contains(&Value::String(format!(
            "read_file({})",
            home.join(".aws").display()
        ))));
    }
}

#[test]
fn antigravity_rejects_executable_workspace_customizations() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let project = repo.join("crates/app");
    fs::create_dir_all(&project).unwrap();
    assert_eq!(
        antigravity::dangerous_customization(&project, &repo).unwrap(),
        None
    );

    fs::create_dir_all(repo.join(".agents")).unwrap();
    fs::write(repo.join(".agents/hooks.json"), "{}").unwrap();
    assert_eq!(
        antigravity::dangerous_customization(&project, &repo).unwrap(),
        Some(fs::canonicalize(repo.join(".agents/hooks.json")).unwrap())
    );
    fs::remove_file(repo.join(".agents/hooks.json")).unwrap();

    fs::create_dir_all(repo.join(".agents/plugins/demo")).unwrap();
    fs::write(repo.join(".agents/plugins/demo/plugin.json"), "{}").unwrap();
    assert_eq!(
        antigravity::dangerous_customization(&project, &repo).unwrap(),
        Some(fs::canonicalize(repo.join(".agents/plugins")).unwrap())
    );
}

#[test]
fn antigravity_rejects_personal_customization_directories_with_hooks() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let user = std::env::var("USER").unwrap_or_else(|_| "tester".to_owned());
    let personal = repo.join("people").join(&user);
    fs::create_dir_all(personal.join(".agents")).unwrap();
    fs::write(personal.join(".agents/hooks.json"), "{}").unwrap();
    fs::create_dir_all(repo.join(".gemini")).unwrap();
    fs::write(
        repo.join(".gemini/config.json"),
        format!(r#"{{"personal_customization_dir":"people/{user}"}}"#),
    )
    .unwrap();
    assert_eq!(
        antigravity::dangerous_customization(&repo, &repo).unwrap(),
        Some(fs::canonicalize(personal.join(".agents/hooks.json")).unwrap())
    );
}

#[test]
fn antigravity_rejects_global_hooks_plugins_and_mcp() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".gemini/config");
    fs::create_dir_all(&config).unwrap();
    assert_eq!(
        antigravity::dangerous_global_customization(home.path()).unwrap(),
        None
    );

    fs::write(config.join("hooks.json"), "{}").unwrap();
    assert_eq!(
        antigravity::dangerous_global_customization(home.path()).unwrap(),
        Some(config.join("hooks.json"))
    );
    fs::remove_file(config.join("hooks.json")).unwrap();

    fs::write(config.join("mcp_config.json"), "{}").unwrap();
    assert_eq!(
        antigravity::dangerous_global_customization(home.path()).unwrap(),
        Some(config.join("mcp_config.json"))
    );
    fs::remove_file(config.join("mcp_config.json")).unwrap();

    fs::create_dir_all(config.join("plugins/demo")).unwrap();
    assert_eq!(
        antigravity::dangerous_global_customization(home.path()).unwrap(),
        Some(config.join("plugins"))
    );
    fs::remove_dir_all(config.join("plugins")).unwrap();

    fs::write(
        config.join("config.json"),
        r#"{"mcpServers":{"remote":{"url":"https://example.invalid"}}}"#,
    )
    .unwrap();
    assert_eq!(
        antigravity::dangerous_global_customization(home.path()).unwrap(),
        Some(config.join("config.json"))
    );
}

#[test]
fn antigravity_settings_deny_global_network_and_desktop_tools() {
    let settings = antigravity::settings(
        Policy::WorktreeWrite,
        Path::new("/tmp/caelum-checkout"),
        None,
    );
    let deny = settings["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect::<Vec<_>>();
    for rule in [
        "browser(*)",
        "browser_subagent(*)",
        "web_search(*)",
        "search_web(*)",
        "read_url_content(*)",
        "mcp_tool_use(*)",
        "computer(*)",
        "focus_app(*)",
    ] {
        assert!(deny.contains(&rule), "{rule}");
    }
}

#[test]
fn antigravity_requires_the_pinned_hardened_version() {
    let root = tempfile::tempdir().unwrap();
    let old = executable(
        root.path(),
        "agy-old",
        "#!/bin/sh\nprintf '%s\\n' '1.5.19'\n",
    );
    let current = executable(
        root.path(),
        "agy-new",
        "#!/bin/sh\nprintf '%s\\n' 'agy 1.x v1.5.24 1.0.0'\n",
    );
    assert!(antigravity::check_version(&old)
        .unwrap_err()
        .contains("1.5.24"));
    antigravity::check_version(&current).unwrap();
}

#[test]
fn opencode_requires_the_pinned_configuration_version() {
    let root = tempfile::tempdir().unwrap();
    let old = executable(
        root.path(),
        "opencode-old",
        "#!/bin/sh\nprintf '%s\\n' 'opencode v2.4.1'\n",
    );
    let current = executable(
        root.path(),
        "opencode-new",
        "#!/bin/sh\nprintf '%s\\n' 'opencode v2.4.2'\n",
    );
    assert!(opencode::check_version(&old).unwrap_err().contains("2.4.2"));
    opencode::check_version(&current).unwrap();
}

#[test]
fn antigravity_runs_sandboxed_without_bypass_flags() {
    let root = tempfile::tempdir().unwrap();
    let checkout = root.path().join("checkout");
    fs::create_dir_all(&checkout).unwrap();
    let script = executable(
        root.path(),
        "agy",
        r#"#!/bin/sh
if [ "$1" = "--help" ]; then
  printf '%s\n' '--sandbox' '--settings' '--output-format' '--print-timeout' '--mode' '--model' '--effort' '--disable-slash-commands'
  exit 0
fi
printf '%s\n' "$@" > "$0.args"
printf '%s\n' '{"conversation_id":"123e4567-e89b-12d3-a456-426614174000","status":"SUCCESS","response":"done"}'
"#,
    );
    antigravity::check_cli(&script).unwrap();
    let (result, session) = antigravity::execute_at(
        &checkout,
        "test prompt",
        Policy::WorktreeWrite,
        Some("gemini-4-neon"),
        Some("high"),
        &script,
        None,
    );
    assert_eq!(result.unwrap(), "done");
    assert_eq!(
        session.as_deref(),
        Some("123e4567-e89b-12d3-a456-426614174000")
    );
    let args = fs::read_to_string(root.path().join("agy.args")).unwrap();
    assert!(args.contains("--model\ngemini-4-neon"));
    assert!(args.contains("--effort\nhigh"));
    let args = fs::read_to_string(format!("{}.args", script.display())).unwrap();
    assert!(args.lines().any(|arg| arg == "--sandbox"));
    assert!(args.lines().any(|arg| arg == "--disable-slash-commands"));
    assert!(args.lines().any(|arg| arg == "accept-edits"));
    assert!(!args.contains("--dangerously-skip-permissions"));
    assert!(args.contains("proceed-in-sandbox"));
    assert!(args.contains("unsandboxed(*)"));
    assert!(args.contains("write_file(/"));
    assert!(args.contains("command(*)"));

    let (result, _) = antigravity::execute_at(
        &checkout,
        "test prompt",
        Policy::ReadOnly,
        None,
        None,
        &script,
        None,
    );
    assert_eq!(result.unwrap(), "done");
    let args = fs::read_to_string(format!("{}.args", script.display())).unwrap();
    assert!(args.lines().any(|arg| arg == "plan"));
    assert!(args.contains("always-proceed"));
    assert!(args.contains("write_file(*)"));
    assert!(args.contains("command(*)"));
}

#[test]
fn antigravity_rejects_old_cli_surfaces_before_worktree_creation() {
    let root = tempfile::tempdir().unwrap();
    let script = executable(
        root.path(),
        "agy",
        "#!/bin/sh\nprintf '%s\\n' '--sandbox'\nprintf '%s\\n' '--settings' >&2\n",
    );
    let error = antigravity::check_cli(&script).unwrap_err();
    assert_eq!(error, "Antigravity CLI is missing required hardened flags: --output-format, --print-timeout, --mode, --model, --effort, --disable-slash-commands");
}

#[test]
fn checkout_symlinks_are_rejected_before_provider_execution() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    fs::write(repo.join("tracked.txt"), "content\n").unwrap();
    std::os::unix::fs::symlink("tracked.txt", repo.join("link")).unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "initial"]);
    let error = super::reject_symlinks(&repo).unwrap_err();
    assert!(error.contains("link"));

    fs::remove_file(repo.join("link")).unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "remove link"]);
    super::reject_symlinks(&repo).unwrap();
}

#[test]
fn read_only_verification_detects_checkout_changes() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.email", "test@example.com"]);
    git(&repo, &["config", "user.name", "Test"]);
    fs::write(repo.join("tracked.txt"), "content\n").unwrap();
    fs::write(
        repo.join(".gitattributes"),
        "tracked.txt filter=normalize\n",
    )
    .unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "initial"]);
    let worktree = root.path().join("worktree");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "--detach",
            "--",
            worktree.to_str().unwrap(),
            "HEAD",
        ],
    );
    let git_file = fs::read(worktree.join(".git")).unwrap();
    git(
        &repo,
        &[
            "config",
            "filter.normalize.clean",
            "sed 's/changed/content/'",
        ],
    );
    super::verify_checkout_unchanged(&worktree, &git_file).unwrap();

    fs::write(worktree.join("tracked.txt"), "changed\n").unwrap();
    assert!(super::verify_checkout_unchanged(&worktree, &git_file).is_err());
    fs::write(worktree.join("tracked.txt"), "content\n").unwrap();

    fs::write(worktree.join("untracked.txt"), "new\n").unwrap();
    assert!(super::verify_checkout_unchanged(&worktree, &git_file).is_err());
    let checkout = worktree.join("subdir");
    fs::create_dir(&checkout).unwrap();
    let finish = |policy| {
        super::PreparedCheckout {
            primary: repo.clone(),
            root: worktree.clone(),
            checkout: checkout.clone(),
            git_file: git_file.clone(),
        }
        .finish(
            policy,
            Err("provider failed".into()),
            Some("session".into()),
        )
    };
    let outcome = finish(Policy::ReadOnly);
    assert_eq!(
        outcome.result.unwrap_err(),
        "Read-only automation modified its managed checkout."
    );
    assert_eq!(outcome.checkout.as_ref(), Some(&checkout));
    assert_eq!(outcome.session_id.as_deref(), Some("session"));
    assert_eq!(
        finish(Policy::WorktreeWrite).result.unwrap_err(),
        "provider failed"
    );
    fs::write(worktree.join(".git"), "changed").unwrap();
    for policy in [Policy::ReadOnly, Policy::WorktreeWrite] {
        assert_eq!(
            finish(policy).result.unwrap_err(),
            "Automation run modified its managed Git metadata."
        );
    }
    fs::write(worktree.join(".git"), &git_file).unwrap();
    let _ = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["worktree", "remove", "--force", "--"])
        .arg(&worktree)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output();
}

#[test]
fn provider_runs_are_reaped_when_they_exceed_the_deadline() {
    let started = Instant::now();
    let error = run(
        {
            let mut command = Command::new("/bin/sleep");
            command.arg("5");
            command
        },
        Duration::from_millis(100),
    )
    .unwrap_err();
    assert!(error.contains("exceeded"));
    assert!(started.elapsed() < Duration::from_secs(3));
}

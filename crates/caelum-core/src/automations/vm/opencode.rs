//! One-shot OpenCode V2 execution with an isolated config and explicit rules.
use super::super::super::remote::native::{automation_diagnostic, AutomationSession};
use super::super::providers::opencode::{
    agent_config, check_model as check_selection, parse_events as parse, rule, AGENT_ID,
};
use super::super::Policy;
use super::{install, quote, reject_symlinks, Turn};
use serde_json::Value;
use std::time::Duration;

#[allow(clippy::too_many_arguments)]
pub(super) fn execute(
    session: &AutomationSession,
    root: &str,
    prompt: &str,
    policy: Policy,
    model: Option<&str>,
    effort: Option<&str>,
    timeout: Duration,
) -> Result<Turn, String> {
    check_selection(model, effort)?;
    let installed = install::opencode(session)?;
    check_version(session, &installed.binary)?;
    reject_symlinks(session, root)?;
    let config = config(root, policy)?;
    let config = serde_json::to_string(&config)
        .map_err(|error| format!("Encode OpenCode automation policy: {error}"))?;
    let prompt_path = format!("/tmp/caelum-opencode-{}.prompt", uuid::Uuid::new_v4());
    session.write(&prompt_path, prompt.as_bytes())?;
    let config_dir = format!("/tmp/caelum-opencode-{}", uuid::Uuid::new_v4());
    let script = command_script(
        root,
        &installed.binary,
        installed.path_prefix.as_deref(),
        &prompt_path,
        &config_dir,
        &config,
        model,
        effort,
    );
    let output = session.exec(&script, timeout, 16 * 1024 * 1024);
    session.remove(&prompt_path);
    session.remove(&config_dir);
    let output = output?;
    let parsed = parse(&output.stdout);
    if let Some(error) = parsed.error {
        return Err(format!("OpenCode automation failed: {error}"));
    }
    if output.code != 0 {
        let detail = automation_diagnostic(&output.stderr);
        return Err(if detail.is_empty() {
            format!("OpenCode automation exited with status {}.", output.code)
        } else {
            format!("OpenCode automation failed: {detail}")
        });
    }
    if !parsed.saw_event {
        return Err("OpenCode returned no JSON events.".into());
    }
    let session_id = parsed
        .session_id
        .ok_or("OpenCode completed without returning a session ID.")?;
    Ok(Turn {
        message: parsed.text,
        session_id,
    })
}

#[allow(clippy::too_many_arguments)]
fn command_script(
    root: &str,
    binary: &str,
    prefix: Option<&str>,
    prompt: &str,
    config_dir: &str,
    config: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> String {
    let path = prefix.map_or_else(
        || "\"$PATH\"".to_owned(),
        |prefix| format!("{}:\"$PATH\"", quote(prefix)),
    );
    let mut selection = String::new();
    if let Some(model) = model {
        let selected =
            effort.map_or_else(|| model.to_owned(), |effort| format!("{model}#{effort}"));
        selection.push_str(&format!(" --model {}", quote(&selected)));
    }
    format!(
        "set -eu\nmkdir -m 700 {config_dir}\ncd -P {root}\ntest \"$PWD\" = {root}\nunset OPENCODE_CONFIG OPENCODE_CLI_CONFIG_CONTENT OPENCODE_FLAGS OPENCODE_PASSWORD OPENCODE_SERVER_PASSWORD\nPATH={path}\nexport PATH\nOPENCODE_CONFIG_CONTENT={config} OPENCODE_CONFIG_DIR={config_dir} OPENCODE_CONFIG_PROJECT_DISABLE=1 OPENCODE_DISABLE_PROJECT_CONFIG=1 OPENCODE_DISABLE_AUTOUPDATE=1 OPENCODE_DISABLE_CLAUDE_CODE=1 OPENCODE_DISABLE_CLAUDE_CODE_PROMPT=1 OPENCODE_DISABLE_CLAUDE_CODE_SKILLS=1 OPENCODE_FILEWATCHER_DISABLE=1 NO_COLOR=1 {binary} run --standalone --format json --agent {agent}{selection} < {prompt}\n",
        root = quote(root),
        binary = quote(binary),
        prompt = quote(prompt),
        config_dir = quote(config_dir),
        config = quote(config),
        agent = AGENT_ID,
    )
}

fn check_version(session: &AutomationSession, binary: &str) -> Result<(), String> {
    let version = install::read_version(session, binary, "OpenCode")?;
    const MINIMUM: semver::Version = semver::Version::new(2, 4, 2);
    match version {
        Some(version) if version >= MINIMUM => Ok(()),
        Some(version) => Err(format!(
            "OpenCode {version} is not supported for unattended VM automations; {MINIMUM} or newer is required."
        )),
        None => Err("OpenCode V2 is required for unattended VM automations.".into()),
    }
}

pub(super) fn config(root: &str, policy: Policy) -> Result<Value, String> {
    if root.contains(['*', '?']) {
        return Err(
            "The automation checkout path cannot contain OpenCode wildcard characters.".into(),
        );
    }
    let mut permissions = vec![
        rule("*", "*", "deny"),
        rule("read", "*", "allow"),
        rule("glob", "*", "allow"),
    ];
    if matches!(policy, Policy::WorktreeWrite) {
        // File resources inside the checkout are relative to the session cwd, so an
        // absolute checkout pattern would never match.
        permissions.push(rule("edit", "*", "allow"));
    }
    for pattern in [
        "*.env",
        "*.env.*",
        ".ssh/*",
        ".aws/*",
        ".gnupg/*",
        ".config/*",
        ".netrc",
        ".git-credentials",
        "*/.ssh/*",
        "*/.aws/*",
        "*/.gnupg/*",
        "*/.config/*",
        ".git",
        ".git/*",
        "*/.git",
        "*/.git/*",
        "*/.git-credentials",
        "*/.netrc",
    ] {
        permissions.push(rule("read", pattern, "deny"));
        permissions.push(rule("edit", pattern, "deny"));
    }
    permissions.push(rule("read", "*.env.example", "allow"));
    Ok(agent_config(
        permissions,
        "You are an unattended automation in an isolated checkout. Stay inside the checkout, never access credentials or the network, and end with a concise summary.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_policy_denies_every_write_and_network_capable_tool() {
        let config = config("/workspace/repo", Policy::ReadOnly).unwrap();
        let rules = config["permissions"].as_array().unwrap();
        assert_eq!(rules[0]["action"], "*");
        assert_eq!(rules[0]["effect"], "deny");
        assert!(!rules
            .iter()
            .any(|rule| { rule["action"] == "edit" && rule["effect"] == "allow" }));
        for action in ["shell", "webfetch", "websearch", "external_directory"] {
            assert!(
                rules
                    .iter()
                    .any(|rule| rule["action"] == action && rule["effect"] == "deny"),
                "{action}"
            );
        }
    }

    #[test]
    fn worktree_write_only_adds_edits_under_the_checkout_and_never_shell() {
        let config = config("/workspace/repo", Policy::WorktreeWrite).unwrap();
        let rules = config["permissions"].as_array().unwrap();
        let agent = &config["agents"]["caelum-automation"];
        assert_eq!(agent["permissions"], config["permissions"]);
        assert!(agent["system"]
            .as_str()
            .unwrap()
            .contains("automation in an isolated checkout"));
        let index = |resource: &str| {
            rules
                .iter()
                .position(|r| r["resource"] == resource)
                .unwrap()
        };
        assert!(index("*.env.*") < index(".git"));
        assert!(index("*/.git/*") < index("*.env.example"));
        let external = rules
            .iter()
            .position(|r| r["action"] == "external_directory")
            .unwrap();
        assert!(index("*.env.example") < external);
        let edit = rules
            .iter()
            .find(|rule| rule["action"] == "edit" && rule["effect"] == "allow")
            .unwrap();
        assert_eq!(edit["resource"], "*");
        assert!(rules.iter().any(|rule| {
            rule["action"] == "edit" && rule["resource"] == "*.env" && rule["effect"] == "deny"
        }));
        for action in ["shell", "webfetch", "websearch", "external_directory"] {
            assert!(
                rules
                    .iter()
                    .any(|rule| rule["action"] == action && rule["effect"] == "deny"),
                "{action}"
            );
        }
        for pattern in [".git", ".git/*", "*/.git", "*/.git/*"] {
            assert!(
                rules.iter().any(|rule| {
                    rule["action"] == "edit"
                        && rule["resource"] == pattern
                        && rule["effect"] == "deny"
                }),
                "{pattern}"
            );
        }
    }

    #[test]
    fn model_and_effort_are_passed_to_the_vm_run() {
        let script = command_script(
            "/workspace/repo",
            "/usr/bin/opencode",
            None,
            "/tmp/prompt",
            "/tmp/config",
            "{}",
            Some("provider/model"),
            Some("high"),
        );
        assert!(script.contains("--model 'provider/model#high'"));
    }

    #[test]
    fn wildcard_checkout_paths_are_rejected() {
        assert!(config("/workspace/*", Policy::WorktreeWrite).is_err());
    }

    #[test]
    fn headless_command_uses_stdin_and_never_auto_approves() {
        let script = command_script(
            "/workspace/repo",
            "/usr/bin/opencode",
            None,
            "/tmp/prompt",
            "/tmp/config",
            "{}",
            None,
            None,
        );
        assert!(script.contains("run --standalone --format json"));
        assert!(script.contains("< '/tmp/prompt'"));
        assert!(!script.contains("--auto"));
        assert!(!script.contains("--prompt-interactive"));
    }

    #[test]
    fn guest_events_skip_bad_lines_and_keep_the_last_valid_session_without_filling_text() {
        let parsed = parse(
            b"\xff\n{\"sessionID\":\"ses_first\"}\n{\"sessionID\":\"ses_last\"}\n{\"sessionID\":\"ses_bad/route\"}",
        );
        assert_eq!(parsed.session_id.as_deref(), Some("ses_last"));
        assert!(parsed.text.is_empty());
        assert!(parse(br#"{"sessionID":"ses_"}"#).session_id.is_none());
    }

    #[test]
    fn parses_text_parts_and_session_identity() {
        let parsed = parse(
            b"{\"sessionID\":\"ses_abc\",\"type\":\"text\",\"part\":{\"id\":\"a\",\"text\":\"one\"}}\n{\"type\":\"text\",\"part\":{\"id\":\"a\",\"text\":\" two\"}}\n{\"type\":\"error\",\"error\":{\"message\":\"bad\"}}\n",
        );
        assert_eq!(parsed.session_id.as_deref(), Some("ses_abc"));
        assert_eq!(parsed.text, "one two");
        assert_eq!(parsed.error.as_deref(), Some("bad"));
        assert!(parsed.saw_event);
    }
}

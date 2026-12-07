//! One-shot OpenCode V2 execution with an isolated config and explicit rules.
use super::quote;

use super::super::super::remote::native::{automation_diagnostic, AutomationSession};
use super::super::Policy;
use super::install;
use serde_json::{json, Value};
use std::time::Duration;

const AGENT_ID: &str = "caelum-automation";

pub(super) struct Turn {
    pub message: String,
    pub session_id: String,
}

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
        .filter(|id| valid_session_id(id))
        .ok_or("OpenCode completed without returning a session ID.")?;
    Ok(Turn {
        message: parsed.text,
        session_id,
    })
}

fn check_selection(model: Option<&str>, effort: Option<&str>) -> Result<(), String> {
    if effort.is_some() && model.is_none() {
        return Err(
            "OpenCode reasoning effort requires an explicit provider/model selection.".into(),
        );
    }
    if let Some(model) = model {
        let valid = model.split_once('/').is_some_and(|(provider, id)| {
            !provider.is_empty()
                && !id.is_empty()
                && !provider.contains(['#', ' ', '\n', '\r'])
                && !id.contains(['#', ' ', '\n', '\r'])
        });
        if !valid {
            return Err("OpenCode model must use the provider/model form.".into());
        }
    }
    Ok(())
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
    let output = session.exec(
        &format!("{} --version", quote(binary)),
        Duration::from_secs(30),
        8 * 1024,
    )?;
    if output.code != 0 {
        return Err("Could not read the OpenCode version on the automation VM.".into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.split_whitespace().find_map(|token| {
        let token = token.trim_start_matches('v');
        token
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_digit())
            .then(|| semver::Version::parse(token).ok())
            .flatten()
    });
    const MINIMUM: semver::Version = semver::Version::new(2, 4, 2);
    match version {
        Some(version) if version >= MINIMUM => Ok(()),
        Some(version) => Err(format!(
            "OpenCode {version} is not supported for unattended VM automations; {MINIMUM} or newer is required."
        )),
        None => Err("OpenCode V2 is required for unattended VM automations.".into()),
    }
}

fn reject_symlinks(session: &AutomationSession, root: &str) -> Result<(), String> {
    let script = format!(
        "set -eu\ncd -P {root}\ntest \"$PWD\" = {root}\ngit -c core.hooksPath=/dev/null ls-files --stage -z\n",
        root = quote(root)
    );
    let output = session.exec(&script, Duration::from_secs(60), 8 * 1024 * 1024)?;
    if output.code != 0 {
        return Err("Could not inspect the automation checkout for symlinks.".into());
    }
    if let Some(entry) = output
        .stdout
        .split(|byte| *byte == 0)
        .find(|entry| entry.starts_with(b"120000 "))
    {
        let path = entry
            .splitn(2, |byte| *byte == b'\t')
            .nth(1)
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .unwrap_or_else(|| "unknown".to_owned());
        return Err(format!(
            "The automation checkout contains symlink `{path}`; refusing to follow it."
        ));
    }
    Ok(())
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
    for (action, resource) in [
        ("external_directory", "*"),
        ("shell", "*"),
        ("webfetch", "*"),
        ("websearch", "*"),
        ("subagent", "*"),
        ("skill", "*"),
        ("question", "*"),
        ("execute", "*"),
        ("generate_image", "*"),
        ("generate_video", "*"),
        ("browser", "*"),
    ] {
        permissions.push(rule(action, resource, "deny"));
    }
    Ok(json!({
        "$schema": "https://opencode.ai/config.json",
        "formatter": false,
        "lsp": false,
        "snapshots": false,
        "permissions": permissions,
        "agents": {
            AGENT_ID: {
                "description": "Unattended Caelum automation run",
                "mode": "primary",
                "system": "You are an unattended automation in an isolated checkout. Stay inside the checkout, never access credentials or the network, and end with a concise summary.",
                "permissions": permissions,
            }
        },
        "policies": [
            policy_rule("plugin.use", "*", "deny"),
            policy_rule("mcp.use", "*", "deny"),
            policy_rule("skill.use", "*", "deny"),
            policy_rule("websearch.use", "*", "deny"),
            policy_rule("tool.use", "shell:*", "deny"),
            policy_rule("tool.use", "webfetch:*", "deny"),
            policy_rule("tool.use", "websearch:*", "deny"),
            policy_rule("tool.use", "external_directory:*", "deny"),
            policy_rule("tool.use", "subagent:*", "deny"),
            policy_rule("tool.use", "execute:*", "deny"),
            policy_rule("tool.use", "question:*", "deny"),
            policy_rule("tool.use", "generate_image:*", "deny")
        ]
    }))
}

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({ "action": action, "resource": resource, "effect": effect })
}

fn policy_rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({ "action": action, "resource": resource, "effect": effect })
}

struct Parsed {
    text: String,
    session_id: Option<String>,
    error: Option<String>,
    saw_event: bool,
}

fn parse(input: &[u8]) -> Parsed {
    let mut parts: Vec<(String, String)> = Vec::new();
    let mut session_id = None;
    let mut error = None;
    let mut saw_event = false;
    for line in input.split(|byte| *byte == b'\n') {
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        saw_event = true;
        if let Some(id) = value
            .get("sessionID")
            .and_then(Value::as_str)
            .filter(|id| valid_session_id(id))
        {
            session_id = Some(id.to_owned());
        }
        match value.get("type").and_then(Value::as_str) {
            Some("text") => {
                let Some(text) = value.pointer("/part/text").and_then(Value::as_str) else {
                    continue;
                };
                let id = value
                    .pointer("/part/id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("part-{}", parts.len()));
                if let Some((_, current)) = parts.iter_mut().find(|(part, _)| part == &id) {
                    current.push_str(text);
                } else {
                    parts.push((id, text.to_owned()));
                }
            }
            Some("error") => {
                error = Some(
                    value
                        .pointer("/error/message")
                        .and_then(Value::as_str)
                        .or_else(|| value.get("error").and_then(Value::as_str))
                        .or_else(|| value.get("message").and_then(Value::as_str))
                        .unwrap_or("OpenCode reported an automation failure")
                        .to_owned(),
                );
            }
            _ => {}
        }
    }
    Parsed {
        text: parts
            .into_iter()
            .map(|(_, text)| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
        session_id,
        error,
        saw_event,
    }
}

fn valid_session_id(id: &str) -> bool {
    id.starts_with("ses_")
        && id.len() > 4
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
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

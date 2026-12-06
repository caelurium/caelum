use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{json, Value};

use super::{
    failed, prepare_checkout_for_run, sanitize_provider_environment, stderr_tail, stdout, Captured,
    Outcome, Policy, PROVIDER_TIMEOUT,
};

const AGENT_ID: &str = "caelum-automation";
const VERSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[allow(clippy::too_many_arguments)]
pub(super) fn execute(
    project: &Path,
    run_id: &str,
    prompt: &str,
    policy: Policy,
    base_oid: Option<&str>,
    repository: Option<&str>,
    pull_request: Option<u64>,
    model: Option<&str>,
    effort: Option<&str>,
) -> Outcome {
    if let Err(error) = check_model(model, effort) {
        return failed(error);
    }
    let executable = match executable() {
        Ok(executable) => executable,
        Err(error) => return failed(error),
    };
    if let Err(error) = check_version(&executable) {
        return failed(error);
    }
    if let Err(error) = check_system_config() {
        return failed(error);
    }
    let prepared =
        match prepare_checkout_for_run(project, run_id, base_oid, repository, pull_request) {
            Ok(prepared) => prepared,
            Err(outcome) => return outcome,
        };
    let (result, session_id) = execute_at(
        &prepared.checkout,
        prompt,
        policy,
        model,
        effort,
        &executable,
        Some(prepared.primary.as_path()),
    );
    let result = if matches!(policy, Policy::ReadOnly) {
        match super::verify_checkout_unchanged(&prepared.root, &prepared.git_file) {
            Ok(()) => result,
            Err(error) => Err(error),
        }
    } else {
        match super::verify_git_metadata(&prepared.root, &prepared.git_file) {
            Ok(()) => result,
            Err(error) => Err(error),
        }
    };
    Outcome {
        result,
        checkout: Some(prepared.checkout),
        session_id,
    }
}

pub(super) fn execute_at(
    checkout: &Path,
    prompt: &str,
    policy: Policy,
    model: Option<&str>,
    effort: Option<&str>,
    executable: &Path,
    protected: Option<&Path>,
) -> (Result<String, String>, Option<String>) {
    let config = match serde_json::to_string(&config(policy, protected)) {
        Ok(config) => config,
        Err(error) => {
            return (
                Err(format!("could not encode OpenCode policy: {error}")),
                None,
            )
        }
    };
    let config_dir = match tempfile::Builder::new()
        .prefix("caelum-opencode-automation-")
        .tempdir()
    {
        Ok(directory) => directory,
        Err(error) => {
            return (
                Err(format!(
                    "could not prepare an isolated OpenCode config: {error}"
                )),
                None,
            )
        }
    };
    let Some(config_path) = config_dir.path().to_str() else {
        return (
            Err("the temporary OpenCode config path is not UTF-8".to_owned()),
            None,
        );
    };

    let mut command = Command::new(executable);
    command
        .arg("run")
        .arg("--standalone")
        .arg("--format")
        .arg("json")
        .arg("--agent")
        .arg(AGENT_ID);
    if let Some(model) = model {
        let selected =
            effort.map_or_else(|| model.to_owned(), |effort| format!("{model}#{effort}"));
        command.arg("--model").arg(selected);
    }
    command.arg("--").arg(prompt).current_dir(checkout);
    sanitize_provider_environment(&mut command, checkout);
    command
        .env("OPENCODE_CONFIG_DIR", config_path)
        .env("OPENCODE_CONFIG_CONTENT", config)
        .env("OPENCODE_CONFIG_PROJECT_DISABLE", "1")
        .env("OPENCODE_DISABLE_PROJECT_CONFIG", "1")
        .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
        .env("OPENCODE_DISABLE_CLAUDE_CODE", "1")
        .env("OPENCODE_DISABLE_CLAUDE_CODE_PROMPT", "1")
        .env("OPENCODE_DISABLE_CLAUDE_CODE_SKILLS", "1")
        .env("OPENCODE_FILEWATCHER_DISABLE", "1")
        .env("NO_COLOR", "1");
    let captured = match super::run(command, PROVIDER_TIMEOUT) {
        Ok(captured) => captured,
        Err(error) => return (Err(format!("OpenCode automation failed: {error}")), None),
    };
    let parsed = match stdout(&captured) {
        Ok(output) => parse_events(output.as_bytes()),
        Err(error) => Parsed {
            text: String::new(),
            session_id: None,
            error: Some(error),
            saw_event: false,
        },
    };

    let result = if let Some(error) = parsed.error {
        Err(error)
    } else if !captured.status.success() {
        Err(exit_error(&captured))
    } else if !parsed.saw_event {
        Err("OpenCode returned no JSON events".to_owned())
    } else if parsed.session_id.is_none() {
        Err("OpenCode completed without returning a session ID".to_owned())
    } else if parsed.text.trim().is_empty() {
        Ok("OpenCode completed the automation turn.".to_owned())
    } else {
        Ok(parsed.text)
    };
    (result, parsed.session_id)
}

fn check_model(model: Option<&str>, effort: Option<&str>) -> Result<(), String> {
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

fn check_system_config() -> Result<(), String> {
    if Path::new("/etc/opencode").exists() {
        return Err(
            "OpenCode automation refuses to load the system configuration at /etc/opencode. Remove it or use another provider or execution target."
                .into(),
        );
    }
    Ok(())
}

fn exit_error(captured: &Captured) -> String {
    let detail = stderr_tail(captured);
    if detail.is_empty() {
        format!("OpenCode exited with status {}", captured.status)
    } else {
        format!("OpenCode exited with status {}: {detail}", captured.status)
    }
}

pub(super) fn executable() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("CAELUM_OPENCODE_BIN").filter(|path| !path.is_empty()) {
        let path = PathBuf::from(path);
        return crate::executable::executable(&path)
            .then_some(path)
            .ok_or_else(|| "CAELUM_OPENCODE_BIN does not point to an executable file".to_owned());
    }
    crate::executable::find("opencode")
        .ok_or_else(|| "Could not find `opencode` on PATH. Install OpenCode V2 first.".to_owned())
}

pub(super) fn check_version(executable: &Path) -> Result<(), String> {
    let mut command = Command::new(executable);
    command.arg("--version");
    let captured = super::run(command, VERSION_TIMEOUT)
        .map_err(|error| format!("Could not check the OpenCode version: {error}"))?;
    if !captured.status.success() {
        return Err(format!(
            "Could not check the OpenCode version: {}",
            exit_error(&captured)
        ));
    }
    let version = stdout(&captured)?
        .split_whitespace()
        .find_map(|token| {
            let token = token.trim_start_matches('v');
            token
                .chars()
                .next()
                .is_some_and(|character| character.is_ascii_digit())
                .then(|| semver::Version::parse(token).ok())
                .flatten()
        })
        .ok_or_else(|| "OpenCode did not report a version".to_owned())?;
    const MINIMUM: semver::Version = semver::Version::new(2, 4, 2);
    if version >= MINIMUM {
        Ok(())
    } else {
        Err(format!(
            "OpenCode {version} is not supported for unattended automations; OpenCode {MINIMUM} or newer is required."
        ))
    }
}

pub(super) struct Parsed {
    pub(super) text: String,
    pub(super) session_id: Option<String>,
    pub(super) error: Option<String>,
    pub(super) saw_event: bool,
}

pub(super) fn parse_events(input: &[u8]) -> Parsed {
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
    let text = parts
        .into_iter()
        .map(|(_, text)| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    Parsed {
        text,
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

pub(super) fn config(policy: Policy, protected: Option<&Path>) -> Value {
    let mut permissions = vec![
        rule("*", "*", "deny"),
        rule("read", "*", "allow"),
        rule("glob", "*", "allow"),
    ];
    if matches!(policy, Policy::WorktreeWrite) {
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
        "*/.git-credentials",
        "*/.netrc",
    ] {
        permissions.push(rule("read", pattern, "deny"));
        permissions.push(rule("edit", pattern, "deny"));
    }
    permissions.push(rule("read", "*.env.example", "allow"));
    for action in ["read", "edit"] {
        for pattern in [".git", ".git/*", "*/.git", "*/.git/*"] {
            permissions.push(rule(action, pattern, "deny"));
        }
    }
    if let Some(protected) = protected {
        let protected = protected.to_string_lossy();
        for action in ["read", "edit"] {
            permissions.push(rule(action, &protected, "deny"));
            permissions.push(rule(action, &format!("{protected}/*"), "deny"));
        }
    }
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

    json!({
        "$schema": "https://opencode.ai/config.json",
        "formatter": false,
        "lsp": false,
        "snapshots": false,
        "permissions": permissions,
        "agents": {
            AGENT_ID: {
                "description": "Unattended Caelum automation run",
                "mode": "primary",
                "system": "You are an unattended automation running in an isolated checkout. Stay inside the checkout, never access credentials or the network, and end with a concise summary.",
                "permissions": permissions.clone()
            }
        },
        "policies": [
            rule("plugin.use", "*", "deny"),
            rule("mcp.use", "*", "deny"),
            rule("skill.use", "*", "deny"),
            rule("websearch.use", "*", "deny"),
            rule("tool.use", "shell:*", "deny"),
            rule("tool.use", "webfetch:*", "deny"),
            rule("tool.use", "websearch:*", "deny"),
            rule("tool.use", "external_directory:*", "deny"),
            rule("tool.use", "subagent:*", "deny"),
            rule("tool.use", "execute:*", "deny"),
            rule("tool.use", "question:*", "deny"),
            rule("tool.use", "generate_image:*", "deny")
        ]
    })
}

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({ "action": action, "resource": resource, "effect": effect })
}

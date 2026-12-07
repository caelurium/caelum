use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{json, Value};

use super::{
    failed, failed_checkout, prepare_checkout_for_run, repository_root,
    sanitize_provider_environment, stderr_tail, stdout, Captured, Outcome, Policy,
    PREFLIGHT_TIMEOUT, PROVIDER_TIMEOUT,
};

const PRINT_TIMEOUT: &str = "19m";
const REQUIRED_FLAGS: [&str; 8] = [
    "--sandbox",
    "--settings",
    "--output-format",
    "--print-timeout",
    "--mode",
    "--model",
    "--effort",
    "--disable-slash-commands",
];
const CUSTOMIZATION_DIRS: [&str; 4] = [".agents", ".agent", "_agents", "_agent"];
const EXECUTABLE_CUSTOMIZATIONS: [&str; 4] =
    ["hooks.json", "mcp_config.json", "mcp.json", "plugins.json"];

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
    let executable = match executable() {
        Ok(executable) => executable,
        Err(error) => return failed(error),
    };
    if let Err(error) = check_cli(&executable) {
        return failed(error);
    }
    if let Err(error) = check_version(&executable) {
        return failed(error);
    }
    match global_customization() {
        Ok(Some(path)) => {
            return failed(format!(
                "Antigravity automation refuses to load executable global customization `{}`. Remove it or use another provider.",
                path.display()
            ))
        }
        Ok(None) => {}
        Err(error) => return failed(error),
    }
    let primary = match repository_root(project) {
        Ok(primary) => primary,
        Err(error) => return failed(error),
    };
    match dangerous_customization(project, &primary) {
        Ok(Some(path)) => {
            return failed(format!(
                "Antigravity automation refuses to load executable workspace customization `{}`. Remove it or use another provider.",
                path.display()
            ))
        }
        Ok(None) => {}
        Err(error) => return failed(error),
    }
    let prepared =
        match prepare_checkout_for_run(project, run_id, base_oid, repository, pull_request) {
            Ok(prepared) => prepared,
            Err(outcome) => return outcome,
        };
    match dangerous_customization(&prepared.checkout, &prepared.root) {
        Ok(Some(path)) => {
            return failed_checkout(
                format!(
                    "Antigravity automation refuses to load executable customization `{}` from the pinned checkout.",
                    path.display()
                ),
                prepared.checkout,
            )
        }
        Ok(None) => {}
        Err(error) => return failed_checkout(error, prepared.checkout),
    }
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

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_at(
    checkout: &Path,
    prompt: &str,
    policy: Policy,
    model: Option<&str>,
    effort: Option<&str>,
    executable: &Path,
    primary: Option<&Path>,
) -> (Result<String, String>, Option<String>) {
    let settings = match serde_json::to_string(&settings(policy, checkout, primary)) {
        Ok(settings) => settings,
        Err(error) => {
            return (
                Err(format!("could not encode Antigravity policy: {error}")),
                None,
            )
        }
    };
    let mut command = Command::new(executable);
    command
        .arg("--print")
        .arg(prompt)
        .arg("--sandbox")
        .arg("--mode")
        .arg(mode(policy))
        .arg("--output-format")
        .arg("json")
        .arg("--print-timeout")
        .arg(PRINT_TIMEOUT)
        .arg("--disable-slash-commands");
    if let Some(model) = model {
        command.arg("--model").arg(model);
    }
    if let Some(effort) = effort {
        command.arg("--effort").arg(effort);
    }
    command
        .arg("--settings")
        .arg(settings)
        .current_dir(checkout)
        .env("NO_COLOR", "1");
    sanitize_provider_environment(&mut command, checkout);
    let captured = match super::run(command, PROVIDER_TIMEOUT) {
        Ok(captured) => captured,
        Err(error) => return (Err(format!("Antigravity automation failed: {error}")), None),
    };
    parse_output(&captured)
}

fn mode(policy: Policy) -> &'static str {
    match policy {
        Policy::ReadOnly => "plan",
        Policy::WorktreeWrite => "accept-edits",
    }
}

pub(super) fn executable() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("CAELUM_ANTIGRAVITY_BIN").filter(|path| !path.is_empty()) {
        let path = PathBuf::from(path);
        return crate::executable::executable(&path)
            .then_some(path)
            .ok_or_else(|| {
                "CAELUM_ANTIGRAVITY_BIN does not point to an executable file".to_owned()
            });
    }
    crate::executable::find("agy")
        .ok_or_else(|| "Could not find `agy` on PATH. Install Antigravity CLI first.".to_owned())
}

pub(super) fn check_cli(executable: &Path) -> Result<(), String> {
    let mut command = Command::new(executable);
    command.arg("--help");
    let captured = super::run(command, PREFLIGHT_TIMEOUT)
        .map_err(|error| format!("Could not inspect the Antigravity CLI: {error}"))?;
    if !captured.status.success() {
        return Err(format!(
            "Could not inspect the Antigravity CLI: {}",
            stderr_tail(&captured)
        ));
    }
    let help = format!(
        "{}\n{}",
        String::from_utf8_lossy(&captured.stdout),
        String::from_utf8_lossy(&captured.stderr)
    );
    let missing = REQUIRED_FLAGS
        .into_iter()
        .filter(|flag| !help.contains(flag))
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Antigravity CLI is missing required hardened flags: {}",
            missing.join(", ")
        ))
    }
}

const MINIMUM_VERSION: semver::Version = semver::Version::new(1, 5, 24);

pub(super) fn check_version(executable: &Path) -> Result<(), String> {
    let mut command = Command::new(executable);
    command.arg("--version");
    let captured = super::run(command, PREFLIGHT_TIMEOUT)
        .map_err(|error| format!("Could not check the Antigravity version: {error}"))?;
    if !captured.status.success() {
        return Err(format!(
            "Could not check the Antigravity version: {}",
            stderr_tail(&captured)
        ));
    }
    let text = stdout(&captured)?;
    let version = text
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
        .ok_or_else(|| "Antigravity did not report a version".to_owned())?;
    if version >= MINIMUM_VERSION {
        Ok(())
    } else {
        Err(format!(
            "Antigravity {version} is not supported for unattended automations; {MINIMUM_VERSION} or newer is required."
        ))
    }
}

pub(super) fn global_customization() -> Result<Option<PathBuf>, String> {
    let Some(home) = env::var_os("HOME").filter(|home| !home.is_empty()) else {
        return Err("the HOME directory is unavailable, so global Antigravity customizations cannot be checked".to_owned());
    };
    dangerous_global_customization(&PathBuf::from(home))
}

pub(super) fn dangerous_global_customization(home: &Path) -> Result<Option<PathBuf>, String> {
    let config = home.join(".gemini").join("config");
    if let Some(path) = executable_customizations(&config)? {
        return Ok(Some(path));
    }
    for settings in [
        config.join("config.json"),
        home.join(".gemini/settings.json"),
        home.join(".gemini/antigravity-cli/settings.json"),
    ] {
        let text = match fs::read_to_string(&settings) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("could not read {}: {error}", settings.display())),
        };
        let value: Value = serde_json::from_str(&text)
            .map_err(|error| format!("could not parse {}: {error}", settings.display()))?;
        for key in [
            "hooks",
            "mcp",
            "mcpServers",
            "plugins",
            "extensions",
            "orchestrator",
            "permissions",
            "toolPermission",
            "agentMode",
            "enableTerminalSandbox",
            "allowNonWorkspaceAccess",
        ] {
            if value.get(key).is_some_and(customization_present) {
                return Ok(Some(settings));
            }
        }
    }
    Ok(None)
}

fn customization_present(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(enabled) => *enabled,
        Value::String(text) => !text.trim().is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(object) => !object.is_empty(),
        Value::Number(_) => true,
    }
}

pub(super) fn settings(policy: Policy, checkout: &Path, primary: Option<&Path>) -> Value {
    let mut deny = vec![
        "command(*)".to_owned(),
        "mcp(*)".to_owned(),
        "mcp_tool_use(*)".to_owned(),
        "list_mcp_resources(*)".to_owned(),
        "read_mcp_resource(*)".to_owned(),
        "read_url(*)".to_owned(),
        "read_url_content(*)".to_owned(),
        "execute_url(*)".to_owned(),
        "download_url(*)".to_owned(),
        "web_search(*)".to_owned(),
        "search_web(*)".to_owned(),
        "google_search(*)".to_owned(),
        "browser(*)".to_owned(),
        "browser_subagent(*)".to_owned(),
        "open_browser_url(*)".to_owned(),
        "computer(*)".to_owned(),
        "desktop(*)".to_owned(),
        "focus_app(*)".to_owned(),
        "unsandboxed(*)".to_owned(),
        "ask_question(*)".to_owned(),
    ];
    let (agent_mode, tool_permission, allow) = match policy {
        Policy::ReadOnly => {
            deny.push("delete_file(*)".to_owned());
            deny.push("edit_file(*)".to_owned());
            deny.push("move_file(*)".to_owned());
            deny.push("write_file(*)".to_owned());
            ("plan", "always-proceed", Vec::new())
        }
        Policy::WorktreeWrite => (
            "",
            "proceed-in-sandbox",
            vec![
                format!("edit_file({})", checkout.display()),
                format!("write_file({})", checkout.display()),
            ],
        ),
    };
    let checkout_text = checkout.to_string_lossy();
    for action in ["delete_file", "edit_file", "read_file", "write_file"] {
        for path in [
            format!("{checkout_text}/.git"),
            format!("{checkout_text}/.git/*"),
        ] {
            deny.push(format!("{action}({path})"));
        }
    }
    if let Some(primary) = primary.filter(|primary| !checkout.starts_with(primary)) {
        let primary = primary.to_string_lossy();
        for action in ["delete_file", "edit_file", "read_file", "write_file"] {
            deny.push(format!("{action}({primary})"));
        }
    }
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        for path in [
            home.join(".ssh"),
            home.join(".aws"),
            home.join(".gnupg"),
            home.join(".config"),
            home.join(".gemini"),
            home.join(".git-credentials"),
            home.join(".netrc"),
            home.join(".local/share/opencode"),
            home.join(".local/state/opencode"),
            home.join(".local/share/keyrings"),
            home.join("Library/Keychains"),
            home.join(".caelum/workspace-v1.json"),
            home.join(".caelum/branches.sqlite3"),
        ] {
            if checkout.starts_with(&path) {
                continue;
            }
            for action in ["delete_file", "edit_file", "read_file", "write_file"] {
                deny.push(format!("{action}({})", path.display()));
            }
        }
    }
    json!({
        "agentMode": agent_mode,
        "toolPermission": tool_permission,
        "enableTerminalSandbox": true,
        "allowNonWorkspaceAccess": false,
        "permissions": {
            "allow": allow,
            "ask": [],
            "deny": deny
        }
    })
}

pub(super) fn dangerous_customization(
    project: &Path,
    root: &Path,
) -> Result<Option<PathBuf>, String> {
    let project = fs::canonicalize(project)
        .map_err(|error| format!("could not resolve {}: {error}", project.display()))?;
    let root = fs::canonicalize(root)
        .map_err(|error| format!("could not resolve {}: {error}", root.display()))?;
    if !project.starts_with(&root) {
        return Err("the project is outside its repository root".to_owned());
    }
    let mut directory = Some(project.as_path());
    while let Some(current) = directory {
        for name in CUSTOMIZATION_DIRS {
            if let Some(path) = executable_customizations(&current.join(name))? {
                return Ok(Some(path));
            }
        }
        if current == root {
            break;
        }
        directory = current.parent();
    }
    if let Some(personal) = personal_customization_dir(&root)? {
        if let Some(path) = executable_customizations(&personal)? {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn executable_customizations(base: &Path) -> Result<Option<PathBuf>, String> {
    for file in EXECUTABLE_CUSTOMIZATIONS {
        let path = base.join(file);
        if path.is_file() {
            return Ok(Some(path));
        }
    }
    let plugins = base.join("plugins");
    match fs::read_dir(&plugins) {
        Ok(mut entries) => {
            if entries
                .next()
                .transpose()
                .map_err(|error| format!("could not read {}: {error}", plugins.display()))?
                .is_some()
            {
                return Ok(Some(plugins));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("could not read {}: {error}", plugins.display())),
    }
    Ok(None)
}

fn personal_customization_dir(root: &Path) -> Result<Option<PathBuf>, String> {
    let config = root.join(".gemini/config.json");
    let text = match fs::read_to_string(&config) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("could not read {}: {error}", config.display())),
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("could not parse {}: {error}", config.display()))?;
    let Some(directory) = value
        .get("personal_customization_dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|directory| !directory.is_empty())
    else {
        return Ok(None);
    };
    let user = env::var("USER")
        .or_else(|_| env::var("USERNAME"))
        .unwrap_or_default();
    let directory = directory.replace("{user}", &user);
    let directory = Path::new(&directory);
    let base = if directory.is_absolute() {
        directory.to_path_buf()
    } else {
        root.join(directory)
    };
    Ok(Some(base.join(".agents")))
}

pub(super) fn parse_output(captured: &Captured) -> (Result<String, String>, Option<String>) {
    let output = match stdout(captured) {
        Ok(output) => output,
        Err(error) => return (Err(error), None),
    };
    let value = serde_json::from_str::<Value>(output.trim())
        .ok()
        .or_else(|| {
            output
                .lines()
                .rev()
                .find_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        });
    let Some(value) = value else {
        let detail = stderr_tail(captured);
        return (
            Err(if detail.is_empty() {
                "Antigravity returned no JSON result".to_owned()
            } else {
                format!("Antigravity returned no JSON result: {detail}")
            }),
            None,
        );
    };
    let session_id = value
        .get("conversation_id")
        .and_then(Value::as_str)
        .filter(|id| valid_session_id(id))
        .map(str::to_owned);
    let status = value
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let error = value
        .get("error")
        .and_then(Value::as_str)
        .filter(|error| !error.trim().is_empty())
        .map(str::to_owned);
    let result = if !captured.status.success() {
        Err(error.unwrap_or_else(|| {
            let detail = stderr_tail(captured);
            if detail.is_empty() {
                format!("Antigravity exited with status {}", captured.status)
            } else {
                format!(
                    "Antigravity exited with status {}: {detail}",
                    captured.status
                )
            }
        }))
    } else if status != "SUCCESS" {
        Err(error.unwrap_or_else(|| {
            format!(
                "Antigravity automation ended with {}",
                if status.is_empty() {
                    "an unknown status"
                } else {
                    status
                }
            )
        }))
    } else {
        Ok(value
            .get("response")
            .and_then(Value::as_str)
            .filter(|response| !response.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| "Antigravity completed the automation turn.".to_owned()))
    };
    let result = if result.is_ok() && session_id.is_none() {
        Err("Antigravity completed without returning a conversation ID".to_owned())
    } else {
        result
    };
    (result, session_id)
}

fn valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

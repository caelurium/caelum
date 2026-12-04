//! Dedicated Codex app-server transport for one unattended turn.
//!
//! Threads created here use the interactive app-server source kind, so the
//! persisted session is discoverable by Caelum after the automation exits.

use std::{
    ffi::OsString,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

use serde_json::{json, Value};

use super::{
    process::{self, ProtocolProcess, ReadError},
    Policy,
};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_MESSAGE: usize = 64 * 1024;
const MAX_ERROR: usize = 8 * 1024;
const MINIMUM_VERSION: semver::Version = semver::Version::new(0, 174, 0);

pub(super) struct RunResult {
    pub session_id: Option<String>,
    pub message: Option<String>,
    pub error: Option<String>,
    pub timed_out: bool,
}

enum Failure {
    Timeout,
    Error(String),
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    executable: &Path,
    cwd: &Path,
    root: &Path,
    prompt: &str,
    policy: Policy,
    model: Option<&str>,
    effort: Option<&str>,
    home: &Path,
    tmp: &Path,
    timeout: Duration,
) -> Result<RunResult, String> {
    reject_repo_config(cwd, root)?;
    let codex_home = process::prepare_codex_home(home)?;
    let mut command = Command::new(executable);
    command.args(server_args()).current_dir(cwd);
    process::sanitize_environment(&mut command, executable, cwd, home, tmp, &codex_home);
    let mut server = ProtocolProcess::spawn(&mut command)?;
    let deadline = Instant::now()
        .checked_add(timeout)
        .unwrap_or_else(Instant::now);
    let startup = Instant::now()
        .checked_add(STARTUP_TIMEOUT)
        .unwrap_or(deadline)
        .min(deadline);

    let initialized = match request(
        &mut server,
        1,
        "initialize",
        json!({
            "capabilities": { "experimentalApi": true },
            "clientInfo": {
                "name": "caelum",
                "title": "Caelum",
                "version": env!("CARGO_PKG_VERSION")
            }
        }),
        startup,
    ) {
        Ok(result) => result,
        Err(failure) => return Ok(outcome(server, None, None, Some(failure), None)),
    };
    match app_server_version(&initialized) {
        Some(version) if version >= MINIMUM_VERSION => {}
        Some(version) => {
            return Ok(outcome(
                server,
                None,
                None,
                Some(Failure::Error(format!(
                    "Codex {version} is not supported for unattended automations; {MINIMUM_VERSION} or newer is required."
                ))),
                None,
            ))
        }
        None => {
            return Ok(outcome(
                server,
                None,
                None,
                Some(Failure::Error(
                    "Codex did not report a supported app-server version.".into(),
                )),
                None,
            ))
        }
    };
    if let Err(failure) = server.send(&json!({ "method": "initialized", "params": {} })) {
        return Ok(outcome(
            server,
            None,
            None,
            Some(Failure::Error(failure)),
            None,
        ));
    }

    let mut thread_params = json!({
        "cwd": cwd.to_string_lossy(),
        "approvalPolicy": "never",
        "approvalsReviewer": "user",
        "sandbox": sandbox_mode(policy),
        "serviceName": "caelum",
        "environments": environment(cwd),
        "model": model
    });
    thread_params["historyMode"] = "paginated".into();
    let started = match request(&mut server, 2, "thread/start", thread_params, startup) {
        Ok(result) => result,
        Err(failure) => return Ok(outcome(server, None, None, Some(failure), None)),
    };
    let session = started
        .pointer("/thread/id")
        .and_then(Value::as_str)
        .filter(|id| valid_session_id(id))
        .map(str::to_owned);
    let Some(session) = session else {
        return Ok(outcome(
            server,
            None,
            None,
            Some(Failure::Error(
                "Codex did not return a valid session ID.".into(),
            )),
            None,
        ));
    };

    let turn_started = request(
        &mut server,
        3,
        "turn/start",
        json!({
            "threadId": session,
            "effort": effort,
            "input": [{ "type": "text", "text": prompt }],
            "approvalPolicy": "never",
            "approvalsReviewer": "user",
            "sandboxPolicy": sandbox_policy(policy)
        }),
        startup,
    );
    if let Err(failure) = turn_started {
        return Ok(outcome(server, Some(session), None, Some(failure), None));
    }

    let mut message = None;
    let mut delta = String::new();
    let mut delta_item = None;
    let mut stream_error = None;
    loop {
        let value = match server.receive(deadline) {
            Ok(value) => value,
            Err(ReadError::Timeout) => {
                return Ok(outcome(
                    server,
                    Some(session),
                    message.or((!delta.is_empty()).then_some(delta)),
                    Some(Failure::Timeout),
                    None,
                ))
            }
            Err(ReadError::Closed(error)) => {
                return Ok(outcome(
                    server,
                    Some(session),
                    message.or((!delta.is_empty()).then_some(delta)),
                    Some(Failure::Error(error)),
                    None,
                ))
            }
        };
        if let Some(method) = value["method"].as_str() {
            if value.get("id").is_some() {
                decline_request(&mut server, &value);
                return Ok(outcome(
                    server,
                    Some(session),
                    message.or((!delta.is_empty()).then_some(delta)),
                    Some(Failure::Error(
                        "Codex requested interactive input during an unattended run.".into(),
                    )),
                    None,
                ));
            }
            match method {
                "item/completed" if thread_matches(&value, &session) => {
                    if let Some(item) = value.pointer("/params/item") {
                        if let Some(text) = agent_message(item) {
                            message = Some(text);
                        }
                        if item["type"].as_str() == Some("error") {
                            if let Some(text) = item["message"].as_str() {
                                stream_error = Some(bounded(text, MAX_ERROR));
                            }
                        }
                    }
                }
                "item/agentMessage/delta" if thread_matches(&value, &session) => {
                    let item_id = value
                        .pointer("/params/itemId")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if delta_item.as_deref() != Some(item_id) {
                        delta.clear();
                        delta_item = Some(item_id.to_owned());
                    }
                    if let Some(text) = value.pointer("/params/delta").and_then(Value::as_str) {
                        append_bounded(&mut delta, text, MAX_MESSAGE);
                    }
                }
                "turn/completed" => {
                    if !thread_matches(&value, &session) {
                        continue;
                    }
                    let turn = &value["params"]["turn"];
                    if let Some(items) = turn["items"].as_array() {
                        for item in items {
                            if let Some(text) = agent_message(item) {
                                message = Some(text);
                            }
                        }
                    }
                    let status = turn["status"].as_str().unwrap_or("unknown");
                    if status == "completed" {
                        return Ok(outcome(
                            server,
                            Some(session),
                            message.or((!delta.is_empty()).then_some(delta)),
                            None,
                            None,
                        ));
                    }
                    let error = turn
                        .pointer("/error/message")
                        .and_then(Value::as_str)
                        .map(|message| bounded(message, MAX_ERROR))
                        .or(stream_error)
                        .unwrap_or_else(|| format!("Codex turn ended with status {status}."));
                    return Ok(outcome(server, Some(session), message, None, Some(error)));
                }
                "error" => {
                    if let Some(text) = value.pointer("/params/message").and_then(Value::as_str) {
                        stream_error = Some(bounded(text, MAX_ERROR));
                    }
                }
                _ => {}
            }
        }
    }
}

fn request(
    server: &mut ProtocolProcess,
    id: u64,
    method: &str,
    params: Value,
    deadline: Instant,
) -> Result<Value, Failure> {
    server
        .send(&json!({ "method": method, "id": id, "params": params }))
        .map_err(Failure::Error)?;
    loop {
        let value = match server.receive(deadline) {
            Ok(value) => value,
            Err(ReadError::Timeout) => return Err(Failure::Timeout),
            Err(ReadError::Closed(error)) => return Err(Failure::Error(error)),
        };
        if value.get("method").is_some() && value.get("id").is_some() {
            decline_request(server, &value);
            return Err(Failure::Error(
                "Codex requested interactive input during an unattended run.".into(),
            ));
        }
        if value.get("id") != Some(&json!(id)) {
            continue;
        }
        if let Some(error) = value.get("error") {
            return Err(Failure::Error(rpc_error(error)));
        }
        return Ok(value.get("result").cloned().unwrap_or(Value::Null));
    }
}

fn decline_request(server: &mut ProtocolProcess, request: &Value) {
    let Some(id) = request.get("id") else {
        return;
    };
    let _ = server.send(&json!({
        "id": id,
        "error": {
            "code": -32601,
            "message": "Caelum automation does not accept interactive provider requests."
        }
    }));
}

fn outcome(
    server: ProtocolProcess,
    session_id: Option<String>,
    message: Option<String>,
    failure: Option<Failure>,
    turn_error: Option<String>,
) -> RunResult {
    let timed_out = matches!(failure, Some(Failure::Timeout));
    let error = match failure {
        Some(Failure::Error(error)) => Some(error),
        Some(Failure::Timeout) | None => turn_error,
    };
    let stderr = server.finish();
    let stderr = stderr.trim();
    let error = error.map(|error| {
        if stderr.is_empty() {
            error
        } else {
            format!("{error} {}", bounded(stderr, MAX_ERROR))
        }
    });
    RunResult {
        session_id,
        message,
        error,
        timed_out,
    }
}

fn thread_matches(value: &Value, session: &str) -> bool {
    value.pointer("/params/threadId").and_then(Value::as_str) == Some(session)
}

fn agent_message(item: &Value) -> Option<String> {
    (item["type"].as_str() == Some("agentMessage"))
        .then(|| item["text"].as_str())
        .flatten()
        .map(|text| bounded(text, MAX_MESSAGE))
}

fn append_bounded(target: &mut String, value: &str, limit: usize) {
    let room = limit.saturating_sub(target.len());
    if room == 0 {
        return;
    }
    let mut end = value.len().min(room);
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    target.push_str(&value[..end]);
}

fn bounded(value: &str, limit: usize) -> String {
    if value.len() <= limit {
        return value.to_owned();
    }
    let mut end = limit;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &value[..end])
}

fn rpc_error(error: &Value) -> String {
    let message = error["message"]
        .as_str()
        .unwrap_or("Codex app-server rejected the request.");
    bounded(message, MAX_ERROR)
}

fn app_server_version(initialized: &Value) -> Option<semver::Version> {
    initialized["userAgent"]
        .as_str()
        .and_then(|value| value.split_whitespace().next())
        .and_then(|value| value.rsplit_once('/'))
        .and_then(|(_, version)| semver::Version::parse(version).ok())
}

fn environment(cwd: &Path) -> Value {
    let cwd = cwd.to_string_lossy().into_owned();
    json!([{
        "environmentId": "local",
        "cwd": cwd,
        "runtimeWorkspaceRoots": [cwd.clone()]
    }])
}

fn sandbox_mode(policy: Policy) -> &'static str {
    match policy {
        Policy::ReadOnly => "read-only",
        Policy::WorktreeWrite => "workspace-write",
    }
}

fn sandbox_policy(policy: Policy) -> Value {
    match policy {
        Policy::ReadOnly => json!({
            "type": "readOnly",
            "networkAccess": false
        }),
        Policy::WorktreeWrite => json!({
            "type": "workspaceWrite",
            "writableRoots": [],
            "networkAccess": false,
            "excludeTmpdirEnvVar": false,
            "excludeSlashTmp": true
        }),
    }
}

fn server_args() -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "app-server",
        "--listen",
        "stdio://",
        "--session-source",
        "vscode",
        "--strict-config",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    for (key, value) in config_overrides() {
        args.push("-c".into());
        args.push(format!("{key}={value}").into());
    }
    args
}

fn config_overrides() -> &'static [(&'static str, &'static str)] {
    &[
        ("approval_policy", "\"never\""),
        ("approvals_reviewer", "\"user\""),
        ("features.apps", "false"),
        ("features.code_mode", "false"),
        ("features.code_mode_host", "false"),
        ("features.hooks", "false"),
        ("features.js_repl", "false"),
        ("features.memories", "false"),
        ("features.multi_agent", "false"),
        ("features.multi_agent_v2", "false"),
        ("features.plugins", "false"),
        ("features.search_tool", "false"),
        ("features.shell_snapshot", "false"),
        ("features.skip_host_skill_discovery", "true"),
        ("features.tool_suggest", "false"),
        ("features.worktrees", "false"),
        ("hooks", "{}"),
        ("mcp_servers", "{}"),
        ("marketplaces", "{}"),
        ("model_providers", "{}"),
        ("notify", "[]"),
        ("plugins", "{}"),
        ("sandbox_workspace_write.network_access", "false"),
        ("skills.bundled.enabled", "false"),
        ("skills.include_instructions", "false"),
        ("web_search", "\"disabled\""),
    ]
}

fn reject_repo_config(cwd: &Path, root: &Path) -> Result<(), String> {
    let mut directory = Some(cwd);
    while let Some(current) = directory {
        for name in [
            "config.toml",
            "hooks.json",
            "mcp_servers.json",
            "rules",
            "plugins",
        ] {
            let path = current.join(".codex").join(name);
            if path.exists() {
                return Err(format!(
                    "Codex automation refuses to load repository customization `{}`. Remove it or use another provider or execution target.",
                    path.display()
                ));
            }
        }
        if current == root {
            break;
        }
        directory = current.parent();
    }
    Ok(())
}

fn valid_session_id(id: &str) -> bool {
    (8..=128).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

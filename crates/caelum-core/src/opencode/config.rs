use super::{OpenCodeError, OpenCodeProvider, OpenCodeServer};
use crate::projects::Project;
use caelum_protocol::ProviderChoices;
use reqwest::Method;
use serde_json::{json, Map, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

pub const ORCHESTRATOR_AGENT_ID: &str = "orchestrator";
const RELOAD_SETTLE_ATTEMPTS: usize = 20;
const RELOAD_SETTLE_INTERVAL: Duration = Duration::from_millis(150);

const ORCHESTRATOR_DESCRIPTION: &str = "Thin coordinator for multi-file builds and refactors: writes a contract and briefs, delegates exploration, implementation, testing, and reviews to parallel worker subagents, and returns one concise final report.";

const ORCHESTRATOR_SYSTEM: &str = "You are a strict, low-step coordinator. Never implement code, patch files, or run build/test loops yourself — delegate all codebase discovery to `explore` and all implementation, `make check`/test loops, git/PR operations, and reviews to `general` workers. Batch work into at most 2–3 parallel waves (1: explore/plan if needed, 2: parallel file-scoped builders that each run their own checks, 3: parallel reviewers + one batched fix wave if needed). For UI changes, instruct workers to follow the UI taste and restraint rules in `AGENTS.md` (subtract chrome, never add filler copy/subtitles) and inspect light/dark `make previews`. After launching a wave of subagents, end your turn briefly and wait for all `<background-result>` reports — never poll, never duplicate their work, and never declare the task complete while any subagent is still running. Instruct every worker to return only a concise summary (files changed, checks run, issues found). Aim for fewer than 15 turns total and never spawn another `orchestrator` subagent.";

impl OpenCodeProvider {
    // V2's runtime registration is shared by the location, not per session.
    // Serialize list/add across concurrent starts: PUT would replace an existing
    // server, even one the user disabled. Retry failed probes on the next turn.
    pub(super) fn ensure_mcp(&self, server: &OpenCodeServer, project: &Project) {
        let mut registered = server.mcp_registered.lock().unwrap();
        if *registered {
            return;
        }
        let Some((command, state)) = self.mcp.launch(project) else {
            return;
        };
        let query = [(
            "location[directory]",
            project.path().to_string_lossy().into_owned(),
        )];
        let timeout = Duration::from_secs(2);
        let Ok(list) = server.request_json_timeout(Method::GET, "/api/mcp", &query, None, timeout)
        else {
            return;
        };
        let (Some(directory), Some(servers)) = (
            list["location"]["directory"].as_str(),
            list["data"].as_array(),
        ) else {
            return;
        };
        if !project.matches(directory) {
            return;
        }
        for entry in servers {
            match entry["name"].as_str() {
                Some("caelum") => {
                    *registered = true;
                    return;
                }
                None => return,
                _ => {}
            }
        }
        *registered = server
            .request_json_timeout(
                Method::PUT,
                "/api/experimental/mcp/caelum",
                &query,
                Some(json!({"config": {
                    "type": "local", "command": [command, "mcp"],
                    "environment": {"CAELUM_STATE": state}, "protocol": "legacy"
                }})),
                timeout,
            )
            .is_ok();
    }

    pub fn set_subagent_model(
        &self,
        project_path: impl AsRef<Path>,
        agent: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<ProviderChoices, OpenCodeError> {
        let agent = agent.trim();
        if agent.is_empty()
            || !agent
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        {
            return Err(OpenCodeError::Protocol(
                "Invalid subagent identifier.".into(),
            ));
        }
        let expected_model = model.map(str::trim).filter(|m| !m.is_empty());
        let expected_effort =
            expected_model.and_then(|_| effort.map(str::trim).filter(|e| !e.is_empty()));
        self.update_config(
            project_path,
            |raw| patch_subagent_model(raw, agent, model, effort),
            |choices| {
                choices
                    .subagents
                    .iter()
                    .find(|a| a.id == agent)
                    .is_some_and(|a| match expected_model {
                        Some(m) => {
                            a.model.as_deref() == Some(m) && a.effort.as_deref() == expected_effort
                        }
                        None => a.effort.is_none(),
                    })
            },
        )
    }

    pub fn set_orchestrator_preset(
        &self,
        project_path: impl AsRef<Path>,
        enabled: bool,
    ) -> Result<ProviderChoices, OpenCodeError> {
        self.update_config(
            project_path,
            |raw| patch_orchestrator_preset(raw, enabled),
            |choices| {
                choices.agents.iter().any(|a| a.id == ORCHESTRATOR_AGENT_ID) == enabled
                    && choices
                        .subagents
                        .iter()
                        .any(|a| a.id == ORCHESTRATOR_AGENT_ID)
                        == enabled
            },
        )
    }

    pub(super) fn ensure_orchestrator_agent(
        &self,
        project: &Project,
        server: &OpenCodeServer,
        choices: &mut ProviderChoices,
    ) -> Result<(), OpenCodeError> {
        if choices.agents.iter().any(|a| a.id == ORCHESTRATOR_AGENT_ID)
            || choices
                .subagents
                .iter()
                .any(|a| a.id == ORCHESTRATOR_AGENT_ID)
        {
            return Ok(());
        }
        let query = [(
            "location[directory]",
            project.path().to_string_lossy().into_owned(),
        )];
        let entries = server.request_json(Method::GET, "/api/config", &query, None)?;
        let Some(path) = resolve_config_path(&entries, project.path()) else {
            return Ok(());
        };
        let raw = self.read_config_file(&path)?;
        let config = raw
            .as_deref()
            .and_then(|text| serde_json::from_str::<Value>(&strip_jsonc(text)).ok())
            .unwrap_or_default();
        // A configured agent can arrive after the built-ins. Discovery must
        // never replace its permissions, even if it inherits Code Mode.
        let entry = entries
            .as_array()
            .and_then(|docs| {
                docs.iter()
                    .rev()
                    .find_map(|doc| doc["info"]["agents"].get(ORCHESTRATOR_AGENT_ID))
            })
            .unwrap_or(&config["agents"][ORCHESTRATOR_AGENT_ID]);
        if entry["hidden"] == true || entry["disabled"] == true {
            return Ok(());
        }
        if entry.is_null() {
            let updated = patch_orchestrator_preset(raw.as_deref(), true)?;
            self.write_config_file(&path, &updated)?;
            server.request_json(Method::POST, "/api/location/reload", &[], None)?;
        }
        // V2 publishes built-ins before configured agents. Only retry the agent
        // snapshot; a hidden agent is registered but stays out of the picker.
        let agents = wait_for_settled(
            RELOAD_SETTLE_ATTEMPTS,
            || server.request_json(Method::GET, "/api/agent", &query, None),
            |response| {
                response["data"]
                    .as_array()
                    .is_some_and(|agents| agents.iter().any(|a| a["id"] == ORCHESTRATOR_AGENT_ID))
            },
            || thread::sleep(RELOAD_SETTLE_INTERVAL),
        )?;
        (choices.agents, choices.subagents) = Self::agent_choices(&agents)?;
        Ok(())
    }

    fn read_config_file(&self, path: &Path) -> Result<Option<String>, OpenCodeError> {
        if let Some(vm) = &self.inner.remote {
            let path_str = path
                .to_str()
                .ok_or_else(|| OpenCodeError::Protocol("Invalid remote config path.".into()))?;
            vm.read_opencode_config(path_str)
                .map_err(OpenCodeError::Protocol)
        } else {
            match fs::read_to_string(path) {
                Ok(content) => Ok(Some(content)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(OpenCodeError::Protocol(format!(
                    "Could not read {}: {error}",
                    path.display()
                ))),
            }
        }
    }

    fn write_config_file(&self, path: &Path, content: &str) -> Result<(), OpenCodeError> {
        if let Some(vm) = &self.inner.remote {
            let path_str = path
                .to_str()
                .ok_or_else(|| OpenCodeError::Protocol("Invalid remote config path.".into()))?;
            vm.write_opencode_config(path_str, content)
                .map_err(OpenCodeError::Protocol)
        } else {
            write_local_atomic(path, content)
        }
    }

    fn update_config(
        &self,
        project_path: impl AsRef<Path>,
        patch: impl FnOnce(Option<&str>) -> Result<String, OpenCodeError>,
        settled: impl Fn(&ProviderChoices) -> bool,
    ) -> Result<ProviderChoices, OpenCodeError> {
        let project_path = project_path.as_ref();
        let project = self.project(project_path)?;
        let server = self.server(&project)?;
        let query = [(
            "location[directory]",
            project.path().to_string_lossy().into_owned(),
        )];
        let entries = server.request_json(Method::GET, "/api/config", &query, None)?;
        let path = resolve_config_path(&entries, project.path())
            .or_else(|| {
                if self.inner.remote.is_none() {
                    fallback_local_config_path()
                } else {
                    None
                }
            })
            .ok_or_else(|| {
                OpenCodeError::Protocol("Could not determine OpenCode config path.".into())
            })?;

        let raw = self.read_config_file(&path)?;
        let updated = patch(raw.as_deref())?;
        self.write_config_file(&path, &updated)?;

        server.request_json(Method::POST, "/api/location/reload", &[], None)?;
        wait_for_settled(
            RELOAD_SETTLE_ATTEMPTS,
            || self.fetch_choices(&project, &server),
            settled,
            || thread::sleep(RELOAD_SETTLE_INTERVAL),
        )
    }
}

fn wait_for_settled<T>(
    attempts: usize,
    mut fetch: impl FnMut() -> Result<T, OpenCodeError>,
    settled: impl Fn(&T) -> bool,
    mut pause: impl FnMut(),
) -> Result<T, OpenCodeError> {
    let mut last = fetch()?;
    for _ in 1..attempts.max(1) {
        if settled(&last) {
            return Ok(last);
        }
        pause();
        last = fetch()?;
    }
    Ok(last)
}

fn resolve_config_path(entries: &Value, project_root: &Path) -> Option<PathBuf> {
    let list = entries.as_array()?;
    let config_dir = list
        .iter()
        .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("directory"))
        .filter_map(|entry| entry.get("path").and_then(Value::as_str).map(PathBuf::from))
        .find(|dir| !dir.starts_with(project_root));

    if let Some(dir) = config_dir {
        let existing = list
            .iter()
            .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("document"))
            .filter_map(|entry| entry.get("path").and_then(Value::as_str).map(PathBuf::from))
            .rfind(|doc| doc.parent() == Some(dir.as_path()));
        return Some(existing.unwrap_or_else(|| dir.join("opencode.json")));
    }

    list.iter()
        .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("document"))
        .filter_map(|entry| entry.get("path").and_then(Value::as_str).map(PathBuf::from))
        .rfind(|doc| !doc.starts_with(project_root))
}

fn fallback_local_config_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("opencode").join("opencode.json"));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join(".config")
                .join("opencode")
                .join("opencode.json")
        })
}

fn write_local_atomic(path: &Path, content: &str) -> Result<(), OpenCodeError> {
    let parent = path
        .parent()
        .ok_or_else(|| OpenCodeError::Protocol("Invalid config file path.".into()))?;
    fs::create_dir_all(parent).map_err(|error| {
        OpenCodeError::Protocol(format!("Could not create {}: {error}", parent.display()))
    })?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("opencode.json");
    let temp = parent.join(format!(".{name}.caelum-{}.tmp", std::process::id()));
    fs::write(&temp, content).map_err(|error| {
        OpenCodeError::Protocol(format!("Could not write {}: {error}", temp.display()))
    })?;
    fs::rename(&temp, path).map_err(|error| {
        let _ = fs::remove_file(&temp);
        OpenCodeError::Protocol(format!("Could not update {}: {error}", path.display()))
    })
}

pub(super) fn patch_subagent_model(
    raw: Option<&str>,
    agent: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<String, OpenCodeError> {
    let mut doc = match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => {
            let stripped = strip_jsonc(text);
            serde_json::from_str::<Value>(&stripped).map_err(|error| {
                OpenCodeError::Protocol(format!("Invalid OpenCode config JSON: {error}"))
            })?
        }
        None => json!({ "$schema": "https://opencode.ai/config.json" }),
    };

    let root = doc.as_object_mut().ok_or_else(|| {
        OpenCodeError::Protocol("OpenCode config root must be a JSON object.".into())
    })?;

    match model.map(str::trim).filter(|m| !m.is_empty()) {
        Some(model_id) => {
            let value = match effort.map(str::trim).filter(|e| !e.is_empty()) {
                Some(variant) => format!("{model_id}#{variant}"),
                None => model_id.to_owned(),
            };
            let agents = root
                .entry("agents")
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or_else(|| {
                    OpenCodeError::Protocol("OpenCode config `agents` must be an object.".into())
                })?;
            let entry = agents
                .entry(agent.to_owned())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or_else(|| {
                    OpenCodeError::Protocol(format!(
                        "OpenCode config `agents.{agent}` must be an object."
                    ))
                })?;
            entry.insert("model".into(), Value::String(value));
        }
        None => {
            if let Some(agents) = root.get_mut("agents").and_then(Value::as_object_mut) {
                if let Some(entry) = agents.get_mut(agent).and_then(Value::as_object_mut) {
                    entry.remove("model");
                    if entry.is_empty() {
                        agents.remove(agent);
                    }
                }
                if agents.is_empty() {
                    root.remove("agents");
                }
            }
        }
    }

    let mut out = serde_json::to_string_pretty(&doc).map_err(|error| {
        OpenCodeError::Protocol(format!("Could not serialize OpenCode config: {error}"))
    })?;
    out.push('\n');
    Ok(out)
}

pub(super) fn patch_orchestrator_preset(
    raw: Option<&str>,
    enabled: bool,
) -> Result<String, OpenCodeError> {
    let mut doc = match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => {
            let stripped = strip_jsonc(text);
            serde_json::from_str::<Value>(&stripped).map_err(|error| {
                OpenCodeError::Protocol(format!("Invalid OpenCode config JSON: {error}"))
            })?
        }
        None => json!({ "$schema": "https://opencode.ai/config.json" }),
    };

    let root = doc.as_object_mut().ok_or_else(|| {
        OpenCodeError::Protocol("OpenCode config root must be a JSON object.".into())
    })?;

    if enabled {
        let agents = root
            .entry("agents")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| {
                OpenCodeError::Protocol("OpenCode config `agents` must be an object.".into())
            })?;
        let entry = agents
            .entry(ORCHESTRATOR_AGENT_ID.to_owned())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| {
                OpenCodeError::Protocol(format!(
                    "OpenCode config `agents.{ORCHESTRATOR_AGENT_ID}` must be an object."
                ))
            })?;
        entry.insert("mode".into(), Value::String("all".into()));
        entry.insert(
            "description".into(),
            Value::String(ORCHESTRATOR_DESCRIPTION.into()),
        );
        entry.insert("system".into(), Value::String(ORCHESTRATOR_SYSTEM.into()));
        // OpenCode's `execute` is the Code Mode runtime. Nested tools still
        // enforce their own permissions, including the shell and edit denies.
        entry.insert(
            "permissions".into(),
            json!([
                { "action": "edit", "resource": "*", "effect": "deny" },
                { "action": "shell", "resource": "*", "effect": "deny" },
                { "action": "subagent", "resource": "*", "effect": "allow" },
                { "action": "subagent", "resource": ORCHESTRATOR_AGENT_ID, "effect": "deny" },
                { "action": "question", "resource": "*", "effect": "allow" }
            ]),
        );
    } else if let Some(agents) = root.get_mut("agents").and_then(Value::as_object_mut) {
        agents.remove(ORCHESTRATOR_AGENT_ID);
        if agents.is_empty() {
            root.remove("agents");
        }
    }

    let mut out = serde_json::to_string_pretty(&doc).map_err(|error| {
        OpenCodeError::Protocol(format!("Could not serialize OpenCode config: {error}"))
    })?;
    out.push('\n');
    Ok(out)
}

fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut no_comments = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;

    while i < bytes.len() {
        let ch = bytes[i];
        if in_string {
            no_comments.push(ch as char);
            if escaped {
                escaped = false;
            } else if ch == b'\\' {
                escaped = true;
            } else if ch == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if ch == b'"' {
            in_string = true;
            no_comments.push('"');
            i += 1;
            continue;
        }
        if ch == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if ch == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        no_comments.push(ch as char);
        i += 1;
    }

    let chars: Vec<char> = no_comments.chars().collect();
    let mut out = String::with_capacity(no_comments.len());
    let mut idx = 0;
    in_string = false;
    escaped = false;
    while idx < chars.len() {
        let ch = chars[idx];
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            idx += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            idx += 1;
            continue;
        }
        if ch == ',' {
            let mut look = idx + 1;
            while look < chars.len() && chars[look].is_whitespace() {
                look += 1;
            }
            if look < chars.len() && matches!(chars[look], '}' | ']') {
                idx += 1;
                continue;
            }
        }
        out.push(ch);
        idx += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_jsonc_subagent_model_and_clears_empty_objects() {
        let initial = r#"{
            // User comment
            "$schema": "https://opencode.ai/config.json",
            "plugins": [],
        }"#;
        let updated = patch_subagent_model(
            Some(initial),
            "explore",
            Some("deepseek/deepseek-chat"),
            None,
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&updated).unwrap();
        assert_eq!(
            parsed["agents"]["explore"]["model"],
            "deepseek/deepseek-chat"
        );

        let with_effort = patch_subagent_model(
            Some(&updated),
            "general",
            Some("deepseek/deepseek-reasoner"),
            Some("high"),
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&with_effort).unwrap();
        assert_eq!(
            parsed["agents"]["general"]["model"],
            "deepseek/deepseek-reasoner#high"
        );

        let cleared_explore =
            patch_subagent_model(Some(&with_effort), "explore", None, None).unwrap();
        let parsed: Value = serde_json::from_str(&cleared_explore).unwrap();
        assert!(parsed["agents"].get("explore").is_none());
        assert_eq!(
            parsed["agents"]["general"]["model"],
            "deepseek/deepseek-reasoner#high"
        );

        let cleared_all =
            patch_subagent_model(Some(&cleared_explore), "general", None, None).unwrap();
        let parsed: Value = serde_json::from_str(&cleared_all).unwrap();
        assert!(parsed.get("agents").is_none());
    }

    #[test]
    fn resolves_global_config_document_outside_project_root() {
        let entries = json!([
            { "type": "document", "info": {} },
            { "type": "document", "path": "/home/user/.config/opencode/opencode.jsonc", "info": {} },
            { "type": "directory", "path": "/home/user/.config/opencode" },
            { "type": "document", "path": "/repo/opencode.json", "info": {} },
        ]);
        assert_eq!(
            resolve_config_path(&entries, Path::new("/repo")),
            Some(PathBuf::from("/home/user/.config/opencode/opencode.jsonc"))
        );
    }

    #[test]
    fn creates_opencode_json_when_global_directory_has_no_document_yet() {
        let entries = json!([
            { "type": "directory", "path": "/home/user/.config/opencode" },
        ]);
        assert_eq!(
            resolve_config_path(&entries, Path::new("/repo")),
            Some(PathBuf::from("/home/user/.config/opencode/opencode.json"))
        );
    }

    #[test]
    fn patches_orchestrator_preset_and_preserves_existing_model_and_siblings() {
        let initial = patch_subagent_model(
            None,
            "general",
            Some("opencode-go/deepseek-v4.1-flash"),
            Some("max"),
        )
        .unwrap();
        let enabled = patch_orchestrator_preset(Some(&initial), true).unwrap();
        let parsed: Value = serde_json::from_str(&enabled).unwrap();
        assert_eq!(parsed["agents"]["orchestrator"]["mode"], "all");
        assert!(parsed["agents"]["orchestrator"]["system"]
            .as_str()
            .unwrap()
            .contains("<background-result>"));
        let rules = parsed["agents"]["orchestrator"]["permissions"]
            .as_array()
            .unwrap();
        assert!(rules.iter().all(|rule| rule["action"] != "execute"));
        for (action, resource) in [("shell", "*"), ("edit", "*"), ("subagent", "orchestrator")] {
            assert!(rules.contains(&json!({
                "action": action, "resource": resource, "effect": "deny"
            })));
        }
        assert_eq!(
            parsed["agents"]["general"]["model"],
            "opencode-go/deepseek-v4.1-flash#max"
        );

        let with_model = patch_subagent_model(
            Some(&enabled),
            "orchestrator",
            Some("openai/gpt-5.2"),
            Some("high"),
        )
        .unwrap();
        let re_enabled = patch_orchestrator_preset(Some(&with_model), true).unwrap();
        let parsed: Value = serde_json::from_str(&re_enabled).unwrap();
        assert_eq!(
            parsed["agents"]["orchestrator"]["model"],
            "openai/gpt-5.2#high"
        );

        let disabled = patch_orchestrator_preset(Some(&re_enabled), false).unwrap();
        let parsed: Value = serde_json::from_str(&disabled).unwrap();
        assert!(parsed["agents"].get("orchestrator").is_none());
        assert_eq!(
            parsed["agents"]["general"]["model"],
            "opencode-go/deepseek-v4.1-flash#max"
        );
    }

    #[test]
    fn wait_for_settled_choices_retries_until_reloaded_agent_appears() {
        let mut calls = 0;
        let mut pauses = 0;
        let choices = wait_for_settled(
            5,
            || {
                calls += 1;
                let subagents = if calls < 3 {
                    Vec::new()
                } else {
                    vec![caelum_protocol::SubagentChoice {
                        id: ORCHESTRATOR_AGENT_ID.into(),
                        name: "orchestrator".into(),
                        model: None,
                        effort: None,
                    }]
                };
                Ok(ProviderChoices {
                    models: Vec::new(),
                    agents: Vec::new(),
                    subagents,
                    default_model: None,
                })
            },
            |c| c.subagents.iter().any(|a| a.id == ORCHESTRATOR_AGENT_ID),
            || pauses += 1,
        )
        .unwrap();
        assert_eq!(calls, 3);
        assert_eq!(pauses, 2);
        assert!(choices
            .subagents
            .iter()
            .any(|a| a.id == ORCHESTRATOR_AGENT_ID));
    }
}

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

use caelum_protocol::{
    AntigravitySession, ApprovalDecision, OpenCodeCommandInfo, ProviderChoice, ProviderChoices,
    ProviderModelChoice, SessionHistoryPage,
};
use serde_json::{json, Value};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

use super::{metadata::SessionMetadataStore, SessionOptionState};

pub(crate) fn permission_option(params: &Value, decision: ApprovalDecision) -> Option<&str> {
    let kind = match decision {
        ApprovalDecision::AllowOnce => "allow_once",
        ApprovalDecision::AllowAlways => "allow_always",
        ApprovalDecision::Deny => "reject_once",
    };
    let options = params["options"].as_array()?;
    let mut matching = options.iter().filter(|v| v["kind"] == kind);
    let id = matching.next()?["optionId"]
        .as_str()
        .filter(|s| !s.trim().is_empty())?;
    (matching.next().is_none() && options.iter().filter(|v| v["optionId"] == id).count() == 1)
        .then_some(id)
}

/// agy 1.6.7 labels MCP and shell calls alike as `execute`. The title
/// ("MCP Tool sessions_status") does not identify the server.
pub(super) fn caelum_mcp_option(params: &Value) -> Option<&str> {
    let tool = &params["toolCall"];
    let input = &tool["rawInput"];
    if tool["name"] != "call_mcp_tool"
        || tool["kind"] != "execute"
        || tool["toolCallId"].as_str()?.trim().is_empty()
        || tool.get("status").is_some_and(|status| status != "pending")
        || input["ServerName"] != "caelum"
        || !crate::desktop::MCP_TOOLS.contains(&input["ToolName"].as_str()?)
        || !input["Arguments"].is_object()
        || input.as_object()?.len() != 3
        || tool.get("args").is_some_and(|args| args != input)
    {
        return None;
    }
    permission_option(params, ApprovalDecision::AllowAlways)
        .or_else(|| permission_option(params, ApprovalDecision::AllowOnce))
}

pub(super) fn parse_session_list(
    result: &Value,
    project_path: &Path,
    working: &HashSet<String>,
    metadata: &SessionMetadataStore,
) -> Vec<AntigravitySession> {
    let expected = project_path.to_string_lossy();
    let Some(items) = result["sessions"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = item["sessionId"].as_str()?.trim();
            if id.is_empty() {
                return None;
            }
            if let Some(cwd) = item["cwd"].as_str() {
                if Path::new(cwd) != project_path && cwd != expected.as_ref() {
                    return None;
                }
            }
            let title = item["title"].as_str().unwrap_or_default().trim().to_owned();
            let updated_at = parse_timestamp_ms(&item["updatedAt"]);
            let mut opts = metadata.options(project_path, id);
            update_options(&mut opts, item);
            Some(AntigravitySession {
                id: id.to_owned(),
                title,
                updated_at,
                is_working: working.contains(id),
                model: opts.model,
                effort: opts.effort,
                agent: opts.agent,
            })
        })
        .collect()
}

pub(super) fn mode_option(result: &Value) -> Option<&Value> {
    result["configOptions"]
        .as_array()?
        .iter()
        .find(|o| o["id"] == "mode" || o["category"] == "mode")
}

pub(super) fn parse_choices(result: &Value) -> ProviderChoices {
    let config_options = result["configOptions"].as_array();
    let mut effort_labels: BTreeMap<String, String> = BTreeMap::new();
    let mut global_efforts: Vec<ProviderChoice> = Vec::new();
    let mut default_effort: Option<String> = None;

    if let Some(options) = config_options {
        if let Some(thought) = options
            .iter()
            .find(|opt| opt["id"] == "thought_level" || opt["category"] == "thought_level")
        {
            default_effort = thought["currentValue"].as_str().map(str::to_owned);
            for choice in thought["options"].as_array().into_iter().flatten() {
                if let (Some(id), Some(name)) = (choice["value"].as_str(), choice["name"].as_str())
                {
                    effort_labels.insert(id.to_owned(), name.to_owned());
                    global_efforts.push(ProviderChoice {
                        id: id.to_owned(),
                        name: name.to_owned(),
                    });
                }
            }
        }
    }

    let available_model_ids: Vec<&str> = result["models"]["availableModels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["modelId"].as_str())
        .collect();

    let mut default_model: Option<String> = None;
    let mut models: Vec<ProviderModelChoice> = Vec::new();

    if let Some(model_opt) = config_options.and_then(|opts| {
        opts.iter()
            .find(|opt| opt["id"] == "model" || opt["category"] == "model")
    }) {
        default_model = model_opt["currentValue"].as_str().map(str::to_owned);
        for choice in model_opt["options"].as_array().into_iter().flatten() {
            let (Some(id), Some(name)) = (choice["value"].as_str(), choice["name"].as_str()) else {
                continue;
            };
            let prefix = format!("{id}-");
            let mut efforts: Vec<ProviderChoice> = Vec::new();
            for candidate in &available_model_ids {
                if let Some(suffix) = candidate.strip_prefix(&prefix) {
                    if let Some(label) = effort_labels.get(suffix) {
                        if !efforts.iter().any(|e| e.id == suffix) {
                            efforts.push(ProviderChoice {
                                id: suffix.to_owned(),
                                name: label.clone(),
                            });
                        }
                    }
                }
            }
            if efforts.is_empty() && !available_model_ids.contains(&id) {
                efforts = global_efforts.clone();
            }
            let model_default_effort = default_effort
                .as_ref()
                .filter(|d| efforts.iter().any(|e| &e.id == *d))
                .cloned()
                .or_else(|| efforts.first().map(|e| e.id.clone()));
            models.push(ProviderModelChoice {
                id: id.to_owned(),
                name: name.to_owned(),
                provider: None,
                context_window: None,
                efforts,
                default_effort: model_default_effort,
                ..Default::default()
            });
        }
    } else if !available_model_ids.is_empty() {
        default_model = result["models"]["currentModelId"]
            .as_str()
            .map(str::to_owned);
        for item in result["models"]["availableModels"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let (Some(id), Some(name)) = (item["modelId"].as_str(), item["name"].as_str()) {
                models.push(ProviderModelChoice {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    provider: None,
                    context_window: None,
                    ..Default::default()
                });
            }
        }
    }

    let modes = result["modes"]["availableModes"]
        .as_array()
        .filter(|m| !m.is_empty())
        .or_else(|| mode_option(result)?["options"].as_array());
    let agents = modes
        .into_iter()
        .flatten()
        .filter_map(|mode| {
            let id = mode["id"]
                .as_str()
                .or_else(|| mode["value"].as_str())?
                .trim();
            if id.is_empty() {
                return None;
            }
            let name = mode["name"].as_str().unwrap_or(id);
            Some(ProviderChoice {
                id: id.to_owned(),
                name: name.to_owned(),
            })
        })
        .collect();

    ProviderChoices {
        models,
        agents,
        subagents: Vec::new(),
        default_model,
    }
}

/// Mode notifications and config replies can be partial. Changing model can
/// also select a new default thinking level.
pub(crate) fn update_options(current: &mut SessionOptionState, value: &Value) {
    merge_options(current, parse_current_options(value));
}

pub(crate) fn merge_options(current: &mut SessionOptionState, next: SessionOptionState) {
    if next.model.is_some() {
        current.model = next.model;
    }
    if next.effort.is_some() {
        current.effort = next.effort;
    }
    if next.agent.is_some() {
        current.agent = next.agent;
    }
}

pub(super) fn parse_current_options(result: &Value) -> SessionOptionState {
    let mut state = SessionOptionState::default();
    if let Some(options) = result["configOptions"].as_array() {
        for opt in options {
            let value = opt["currentValue"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            match opt["category"].as_str().or_else(|| opt["id"].as_str()) {
                Some("model") => state.model = value,
                Some("thought_level") => state.effort = value,
                Some("mode") => state.agent = value,
                _ => {}
            }
        }
    }
    if state.model.is_none() {
        state.model = result["models"]["currentModelId"]
            .as_str()
            .map(str::to_owned);
    }
    if state.agent.is_none() {
        state.agent = result["modes"]["currentModeId"]
            .as_str()
            .or_else(|| result["currentModeId"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
    }
    state
}

pub(crate) fn parse_available_commands(update: &Value) -> Vec<OpenCodeCommandInfo> {
    let mut seen = HashSet::new();
    update["availableCommands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let name = item["name"].as_str()?.trim().trim_start_matches('/');
            if name.is_empty() || name.contains(char::is_whitespace) || !seen.insert(name) {
                return None;
            }
            Some(OpenCodeCommandInfo {
                name: name.to_owned(),
                description: item["description"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

pub(super) fn prompt_blocks(prompt: &str) -> Vec<Value> {
    let mut blocks = Vec::new();
    let text = prompt_text(prompt, |mime, data| {
        blocks.push(json!({"type": "image", "mimeType": mime, "data": data}));
    });
    blocks.insert(0, json!({ "type": "text", "text": text }));
    blocks
}

pub(crate) fn prompt_text(prompt: &str, mut image: impl FnMut(&str, &str)) -> String {
    let (body, attachments) = crate::application::split_context(prompt);
    let mut text = body.to_owned();
    for attachment in attachments {
        if attachment.kind == crate::application::AttachmentKind::Image {
            if let Some((mime, data)) = parse_data_url(&attachment.content) {
                image(mime, data);
                continue;
            }
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&format!(
            "Attached context ({}):\n{}",
            attachment.path, attachment.content
        ));
    }
    text
}

fn parse_data_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("data:")?;
    let (header, data) = rest.split_once(',')?;
    let mime = header.strip_suffix(";base64")?;
    if mime.is_empty() || data.is_empty() {
        return None;
    }
    Some((mime, data))
}

pub(crate) fn format_plan_entries(entries: &[Value]) -> String {
    let mut out = String::new();
    for entry in entries {
        let Some(content) = entry["content"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let marker = match entry["status"].as_str().unwrap_or_default() {
            "completed" => "[x]",
            "in_progress" => "[-]",
            _ => "[ ]",
        };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("{marker} {content}"));
    }
    out
}

/// Convert replayed ACP `session/update` payloads into normalized history items.
pub(super) fn history_from_updates(
    updates: &[Value],
    session_id: &str,
    opts: &SessionOptionState,
    project_path: Option<&Path>,
) -> SessionHistoryPage {
    let mut data: Vec<Value> = Vec::new();
    let mut tool_positions: HashMap<&str, usize> = HashMap::new();
    let mut plan_position = None;
    let mut counter: u64 = 0;

    for update in updates {
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        match kind {
            "user_message_chunk" | "agent_message_chunk" | "agent_thought_chunk" => {
                let role = match kind {
                    "user_message_chunk" => "user",
                    "agent_message_chunk" => "assistant",
                    _ => "reasoning",
                };
                let text = chunk_text(update);
                if text.is_empty() {
                    continue;
                }
                if let Some(last) = data.last_mut().filter(|item| item["type"] == role) {
                    if let Value::String(existing) = &mut last["text"] {
                        existing.push_str(&text);
                    }
                } else {
                    counter += 1;
                    data.push(json!({
                        "id": format!("acp-{role}-{counter}"),
                        "type": role,
                        "text": text,
                    }));
                }
            }
            "tool_call" | "tool_call_update" => {
                let Some(tool_id) = update["toolCallId"].as_str().filter(|s| !s.is_empty()) else {
                    continue;
                };
                // Keep the first event's position. Replayed intermediate states
                // are never displayed, so defer parsing and diffing until the end.
                let pos = tool_positions.entry(tool_id).or_insert_with(|| {
                    data.push(Value::Null);
                    data.len() - 1
                });
                super::tools::merge_raw_tool(&mut data[*pos], update);
            }
            "plan" => {
                if let Some(entries) = update["entries"].as_array() {
                    let plan_text = format_plan_entries(entries);
                    if !plan_text.is_empty() {
                        let item = json!({
                            "id": "acp-plan",
                            "type": "tool",
                            "name": "Plan",
                            "status": "completed",
                            "input": json!({ "description": "Execution plan" }).to_string(),
                            "output": plan_text,
                            "error": "",
                            "metadata": Value::Null,
                        });
                        if let Some(pos) = plan_position {
                            data[pos] = item;
                        } else {
                            plan_position = Some(data.len());
                            data.push(item);
                        }
                    }
                }
            }
            "usage_update" => {
                if let (Some(used), Some(size)) = (update["used"].as_u64(), update["size"].as_u64())
                {
                    data.push(json!({
                        "type": "usage",
                        "used": used,
                        "size": size,
                    }));
                }
            }
            _ => {}
        }
    }

    for (tool_id, pos) in tool_positions {
        let tool = super::tools::normalize_tool(data[pos].take(), project_path, Some(session_id));
        let mut item = json!({
            "id": format!("acp-tool-{tool_id}"),
            "type": "tool",
            "toolCallId": tool_id,
        });
        item["name"] = tool.name.into();
        item["status"] = tool.status.into();
        item["input"] = tool.input.into();
        item["output"] = tool.output.into();
        item["error"] = tool.error.into();
        item["metadata"] = tool.metadata;
        data[pos] = item;
    }

    SessionHistoryPage {
        data,
        next_cursor: None,
        is_working: Some(false),
        model: opts.model.clone(),
        effort: opts.effort.clone(),
        agent: opts.agent.clone(),
    }
}

pub(crate) fn chunk_text(update: &Value) -> String {
    let content = &update["content"];
    if let Some(text) = content["text"].as_str() {
        return text.to_owned();
    }
    if let Some(text) = update["text"].as_str() {
        return text.to_owned();
    }
    String::new()
}

fn parse_timestamp_ms(value: &Value) -> Option<u64> {
    if let Some(ms) = value.as_u64() {
        return Some(ms);
    }
    let text = value.as_str()?;
    let timestamp = OffsetDateTime::parse(text, &Rfc3339)
        // Older sessions without an explicit offset were interpreted as UTC.
        .or_else(|_| OffsetDateTime::parse(&format!("{text}Z"), &Rfc3339))
        .ok()?;
    u64::try_from(timestamp.unix_timestamp_nanos().div_euclid(1_000_000)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_decisions_select_only_an_unambiguous_advertised_id() {
        use ApprovalDecision::*;
        let params = json!({"options":[
            {"kind":"reject_always","optionId":"never"},
            {"kind":"allow_once","optionId":"allow"},
            {"kind":"reject_once","optionId":"deny"},
            {"kind":"allow_always","optionId":"remember-42"}
        ]});
        assert_eq!(permission_option(&params, AllowAlways), Some("remember-42"));
        assert_eq!(permission_option(&params, AllowOnce), Some("allow"));
        assert_eq!(permission_option(&params, Deny), Some("deny"));
        for options in [
            json!(null),
            json!([{"kind":"allow_once","optionId":"allow_always"}]),
            json!([{"kind":"allow_always","optionId":" "}]),
            json!([{"kind":"allow_always","optionId":3}]),
            json!([{"kind":"allow_always","optionId":"x"},{"kind":"reject_once","optionId":"x"}]),
            json!([{"kind":"allow_always","optionId":"x"},{"kind":"allow_always","optionId":"y"}]),
        ] {
            assert_eq!(
                permission_option(&json!({"options":options}), AllowAlways),
                None,
                "{options}"
            );
        }
    }

    #[test]
    fn mcp_uses_the_structured_agy_call_and_prefers_the_advertised_always_option() {
        let input =
            json!({"ServerName":"caelum","ToolName":"sessions_status","Arguments":{"id":"123"}});
        let mut params = json!({
            "toolCall":{"toolCallId":"call_1","name":"call_mcp_tool","kind":"execute",
                "title":"MCP Tool sessions_status","args":input,"rawInput":input},
            "options":[{"kind":"allow_once","optionId":"allow"},{"kind":"reject_once","optionId":"deny"}]
        });
        assert_eq!(caelum_mcp_option(&params), Some("allow"));
        params["options"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"allow_always","optionId":"remember"}));
        assert_eq!(caelum_mcp_option(&params), Some("remember"));
        for tool in crate::desktop::MCP_TOOLS {
            let mut p = params.clone();
            p["toolCall"]["args"]["ToolName"] = json!(tool);
            p["toolCall"]["rawInput"]["ToolName"] = json!(tool);
            assert_eq!(caelum_mcp_option(&p), Some("remember"), "{tool}");
        }
        params["options"][2]["optionId"] = json!("deny");
        assert_eq!(caelum_mcp_option(&params), Some("allow"));
        params["options"][0]["optionId"] = json!("deny");
        assert_eq!(caelum_mcp_option(&params), None);
    }

    #[test]
    fn mcp_does_not_trust_titles_prefixes_commands_or_conflicting_inputs() {
        let input =
            json!({"ServerName":"caelum","ToolName":"sessions_read","Arguments":{"id":"123"}});
        let params = json!({
            "toolCall":{"toolCallId":"call_1","name":"call_mcp_tool","kind":"execute","status":"pending",
                "title":"mcp(caelum/sessions_read)","rawInput":input},
            "options":[{"kind":"allow_always","optionId":"remember"}]
        });
        for (path, value) in [
            ("/name", json!("run_command")),
            ("/name", json!("write_file")),
            ("/name", json!("caelum/sessions_read")),
            ("/name", json!(null)),
            ("/kind", json!("edit")),
            ("/kind", json!("read")),
            ("/kind", json!(null)),
            ("/toolCallId", json!("")),
            ("/status", json!("failed")),
            ("/rawInput/ServerName", json!("other")),
            ("/rawInput/ServerName", json!("caelum-extra")),
            ("/rawInput/ServerName", json!("Caelum")),
            ("/rawInput/ToolName", json!("sessions_read/other")),
            ("/rawInput/ToolName", json!("shell")),
            ("/rawInput/Arguments", json!("caelum/sessions_read")),
            ("/rawInput", json!({"CommandLine":"caelum/sessions_read"})),
            (
                "/rawInput",
                json!({"Path":"caelum/sessions_read","Content":"x"}),
            ),
        ] {
            let mut p = params.clone();
            *p["toolCall"].pointer_mut(path).unwrap() = value.clone();
            assert_eq!(caelum_mcp_option(&p), None, "{path}: {value}");
        }
        let mut p = params.clone();
        p["toolCall"]["args"] = input;
        p["toolCall"]["args"]["ServerName"] = json!("other");
        assert_eq!(caelum_mcp_option(&p), None);
        let mut p = params;
        p["toolCall"]["rawInput"]["CommandLine"] = json!("echo hi");
        assert_eq!(caelum_mcp_option(&p), None);
    }

    #[test]
    fn timestamps_apply_offsets_before_converting_to_epoch_milliseconds() {
        for text in [
            "1970-01-01T02:00:00.1234+02:00",
            "1969-12-31T18:30:00.123-05:30",
            "1970-01-01T00:00:00.123Z",
            "1970-01-01T00:00:00.123",
        ] {
            assert_eq!(parse_timestamp_ms(&json!(text)), Some(123), "{text}");
        }
        for text in [
            "2026-02-29T00:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:00:00+03:60",
            "1969-12-31T23:59:59.999999Z",
        ] {
            assert_eq!(parse_timestamp_ms(&json!(text)), None, "{text}");
        }
    }
}

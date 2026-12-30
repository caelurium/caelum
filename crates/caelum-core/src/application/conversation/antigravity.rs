use std::path::Path;

use serde_json::{json, Value};

use super::{Conversation, Entry, EntryKind};

pub(super) fn history_entries(data: &[Value]) -> Vec<Entry> {
    data.iter()
        .filter_map(|item| {
            let id = item["id"].as_str()?.to_owned();
            match item["type"].as_str()? {
                "user" => {
                    let text = item["text"].as_str().unwrap_or_default().to_owned();
                    Some(Entry::new(id, EntryKind::User, text, true))
                }
                "assistant" => {
                    let text = item["text"].as_str().unwrap_or_default().to_owned();
                    Some(Entry::new(id, EntryKind::Assistant, text, true))
                }
                "reasoning" => {
                    let text = item["text"].as_str().unwrap_or_default().to_owned();
                    Some(Entry::new(id, EntryKind::Reasoning, text, true))
                }
                "tool" => {
                    let status = item["status"].as_str().unwrap_or("completed").to_owned();
                    let complete =
                        !matches!(status.as_str(), "pending" | "in_progress" | "running");
                    let mut entry = Entry::new(id, EntryKind::Tool, String::new(), complete);
                    entry.name = item["name"].as_str().unwrap_or("tool").to_owned();
                    if entry.name == "subagent" {
                        entry.set_background();
                    }
                    entry.input = item["input"].as_str().unwrap_or_default().to_owned();
                    entry.output = item["output"].as_str().unwrap_or_default().to_owned();
                    entry.error = item["error"].as_str().unwrap_or_default().to_owned();
                    entry.set_progress(complete, status);
                    if !item["metadata"].is_null() {
                        entry.metadata = item["metadata"].clone();
                    }
                    Some(entry)
                }
                _ => None,
            }
        })
        .collect()
}

pub(super) fn apply_history_usage(conversation: &mut Conversation, data: &[Value]) {
    if let Some(usage) = data.iter().rev().find(|item| item["type"] == "usage") {
        apply_usage_value(conversation, usage);
    }
}

fn apply_usage_value(conversation: &mut Conversation, data: &Value) {
    if let Some(used) = data["used"].as_u64() {
        conversation.set_usage(data, used, data["cachedWriteTokens"].as_u64());
    }
    if let Some(size) = data["size"].as_u64().filter(|n| *n > 0) {
        conversation.context_window = Some(size);
    }
}

pub(super) fn apply_event(conversation: &mut Conversation, method: &str, data: &Value) {
    match method {
        "antigravity/turnStarted" => {
            conversation.provider_started(data);
            conversation.set_working(true);
        }
        "antigravity/turnYielded" => {
            conversation.settle_streaming();
            conversation.set_working(true);
        }
        "antigravity/turnCompleted" => {
            // A cancelled/disconnected launch can be missing its last tool
            // update. Settling a pending entry alone would still look running.
            for entry in &mut conversation.entries {
                if entry.previous_thread.is_none() && entry.name == "subagent" && !entry.complete()
                {
                    entry.set_progress(true, "interrupted");
                }
            }
            if let Some(error) = data["error"].as_str().filter(|e| !e.is_empty()) {
                let id = format!("acp-error-{}", conversation.entries.len() + 1);
                let mut entry = Entry::new(id, EntryKind::Status, error.to_owned(), true);
                entry.error = error.to_owned();
                entry.set_progress(true, "failed");
                conversation.put(entry);
            }
            if let Some(ended_at) = data["_created"].as_u64() {
                conversation.settle_at(ended_at);
            } else {
                conversation.settle();
            }
        }
        "user_message_chunk" => {
            let mut text = crate::antigravity::protocol::chunk_text(data);
            if text.is_empty() {
                return;
            }
            // ACP echoes the serialized text block, not local attachment markup.
            // A separate context block may follow it, even in the same chunk.
            if let Some(pending) = conversation.entries.last_mut().filter(|e| e.optimistic()) {
                let echo = crate::antigravity::protocol::prompt_text(&pending.text, |_, _| {});
                pending.stream.push_str(&text);
                if echo.starts_with(&pending.stream) {
                    return;
                }
                text = std::mem::take(&mut pending.stream);
                if text.starts_with(&echo) {
                    text.drain(..echo.len());
                }
            }
            let id = active_stream_id(conversation, EntryKind::User, "acp-live-user");
            conversation.delta(id, EntryKind::User, &text, false);
        }
        "agent_message_chunk" => {
            let text = crate::antigravity::protocol::chunk_text(data);
            if text.is_empty() {
                return;
            }
            let id = active_stream_id(conversation, EntryKind::Assistant, "acp-live-assistant");
            conversation.delta(id, EntryKind::Assistant, &text, false);
        }
        "agent_thought_chunk" => {
            let text = crate::antigravity::protocol::chunk_text(data);
            if text.is_empty() {
                return;
            }
            let id = active_stream_id(conversation, EntryKind::Reasoning, "acp-live-reasoning");
            conversation.delta(id, EntryKind::Reasoning, &text, false);
        }
        "tool_call" | "tool_call_update" => {
            let Some(tool_id) = data["toolCallId"].as_str().filter(|s| !s.is_empty()) else {
                return;
            };
            let id = format!("acp-tool-{tool_id}");
            let mut raw = Value::Null;
            if let Some(entry) = conversation
                .entries
                .iter_mut()
                .rfind(|e| e.previous_thread.is_none() && e.id == id)
            {
                // put() replaces this row with the merged invocation below.
                if let Some(acp) = entry.metadata.get_mut("acp") {
                    raw = acp.take();
                }
                // A late output-only update must not resurrect an interrupted launch.
                if entry.complete() {
                    raw["status"] = entry.status().into();
                }
            }
            crate::antigravity::tools::merge_raw_tool(&mut raw, data);
            let project_path = data["_projectPath"].as_str().map(Path::new);
            let normalized = crate::antigravity::tools::normalize_tool(
                raw,
                project_path,
                data["sessionId"].as_str(),
            );
            let complete = !matches!(
                normalized.status.as_str(),
                "pending" | "in_progress" | "running"
            );
            let mut entry = Entry::new(id, EntryKind::Tool, String::new(), complete);
            entry.name = normalized.name;
            if entry.name == "subagent" {
                entry.set_background();
            }
            entry.input = normalized.input;
            entry.output = normalized.output;
            entry.error = normalized.error;
            entry.set_progress(complete, normalized.status);
            entry.metadata = normalized.metadata;
            if !complete {
                conversation.set_working(true);
            }
            conversation.put(entry);
        }
        "plan" => {
            if let Some(entries) = data["entries"].as_array() {
                let at = data["_created"]
                    .as_u64()
                    .unwrap_or_else(crate::application::presentation::now);
                conversation.apply_plan_value(&data["entries"], at);
                let plan_text = crate::antigravity::protocol::format_plan_entries(entries);
                if !plan_text.is_empty() {
                    let mut entry =
                        Entry::new("acp-plan".to_owned(), EntryKind::Tool, String::new(), true);
                    entry.name = "Plan".to_owned();
                    entry.input = json!({ "description": "Execution plan" }).to_string();
                    entry.output = plan_text;
                    entry.set_progress(true, "completed");
                    conversation.set_working(true);
                    conversation.put(entry);
                }
            }
        }
        "usage_update" => apply_usage_value(conversation, data),
        _ => {}
    }
}

fn active_stream_id(conversation: &Conversation, kind: EntryKind, prefix: &str) -> String {
    if let Some(last) = conversation.entries.last() {
        if last.kind() == kind && !last.complete() {
            return last.id.clone();
        }
    }
    format!("{prefix}-{}", conversation.entries.len() + 1)
}

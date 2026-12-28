//! Normalize Codex items identically for live events and restored turns.
use super::{agent_name, display, set_metadata, string, text_content, Entry, EntryKind};
use crate::application::presentation;
use serde_json::Value;

pub(super) fn item(item: &Value, complete: bool) -> Option<Entry> {
    let id = format!("codex-{}", item["id"].as_str()?);
    let kind = match string(&item["type"]) {
        "userMessage" => EntryKind::User,
        "agentMessage" => EntryKind::Assistant,
        "reasoning" => EntryKind::Reasoning,
        "contextCompaction" => EntryKind::Compaction,
        "enteredReviewMode" | "exitedReviewMode" => EntryKind::Status,
        _ => EntryKind::Tool,
    };
    let text = match kind {
        EntryKind::User => text_content(&item["content"]),
        EntryKind::Reasoning => {
            let summary = text_content(&item["summary"]);
            if summary.is_empty() {
                text_content(&item["content"])
            } else {
                summary
            }
        }
        EntryKind::Compaction => text_content(&item["summary"]),
        EntryKind::Status => review_status(item),
        _ => display(&item["text"]),
    };
    // History can contain finished commands while the turn is still running.
    let exit = item["exitCode"].as_i64();
    let status = item["status"].as_str();
    let finished = exit.is_some()
        || matches!(
            status,
            Some("completed" | "failed" | "cancelled" | "declined")
        );
    let complete = complete || (kind == EntryKind::Tool && finished);
    let mut entry = Entry::new(id, kind, text, complete);
    entry.media.extend(presentation::media(&item["content"]));
    let status = match exit {
        Some(code) if code != 0 => format!("failed (exit {code})"),
        _ => status
            .unwrap_or(if complete { "completed" } else { "running" })
            .into(),
    };
    entry.set_progress(complete, status);
    match kind {
        EntryKind::Assistant => {
            if let Some(agent) =
                agent_name(&item["agent"]).or_else(|| agent_name(&item["metadata"]["agent"]))
            {
                set_metadata(&mut entry, "agent", agent);
            }
        }
        EntryKind::Compaction => {
            entry.error = display(item["error"].get("message").unwrap_or(&item["error"]));
        }
        EntryKind::Tool => tool(&mut entry, item),
        _ => {}
    }
    Some(entry)
}

fn review_status(item: &Value) -> String {
    let label = if item["type"] == "enteredReviewMode" {
        "Entered review mode"
    } else {
        "Exited review mode"
    };
    match item["review"]
        .as_str()
        .or(item["text"].as_str())
        .map(str::trim)
    {
        None | Some("") => label.into(),
        Some(review) => format!("{label} · {review}"),
    }
}

fn tool(entry: &mut Entry, item: &Value) {
    let kind = string(&item["type"]);
    for key in ["cwd", "exitCode", "durationMs", "signal", "commandActions"] {
        if !item[key].is_null() {
            set_metadata(entry, key, item[key].clone());
        }
    }
    entry.error = display(&item["error"]);
    // Keep MCP tools namespaced: a server's "write" isn't a local file edit.
    entry.name = if kind == "mcpToolCall" {
        for key in ["server", "tool"] {
            if let Some(value) = item[key].as_str() {
                set_metadata(entry, key, value);
            }
        }
        kind
    } else if kind == "webSearch"
        && matches!(
            item["action"]["type"].as_str(),
            Some("openPage" | "open_page")
        )
    {
        "webFetch"
    } else {
        item["tool"].as_str().unwrap_or(kind)
    }
    .into();
    let fetch = presentation::is_web_fetch(&entry.name);
    entry.input = match kind {
        "imageView" => display(&item["path"]),
        "mcpToolCall" => display(&item["arguments"]),
        _ if fetch => {
            for key in ["statusCode", "httpStatus"] {
                if let Some(code) = item[key].as_u64() {
                    set_metadata(entry, key, code);
                }
            }
            [&item["action"], item]
                .into_iter()
                .find_map(|source| {
                    let url = presentation::fetch_url(source)?;
                    Some(serde_json::json!({"url":url, "format":source["format"]}).to_string())
                })
                .unwrap_or_else(|| display(item.get("arguments").unwrap_or(&item["input"])))
        }
        "webSearch" => [
            &item["query"],
            &item["action"]["query"],
            &item["action"]["url"],
        ]
        .into_iter()
        .filter_map(Value::as_str)
        .find(|s| !s.trim().is_empty())
        .unwrap_or_default()
        .into(),
        _ if !item["command"].is_null() => crate::codex::command_description(item.get("command")),
        _ => ["arguments", "changes", "query"]
            .iter()
            .find_map(|key| item.get(key).filter(|v| !v.is_null()))
            .map(display)
            .unwrap_or_default(),
    };
    let result = &item["result"];
    if fetch {
        if let Some(output) = ["contentItems", "content", "output"]
            .iter()
            .find_map(|key| item.get(key).filter(|v| !v.is_null()))
        {
            entry.output = text_content(output);
            return;
        }
    }
    if kind == "mcpToolCall"
        && result["structuredContent"].is_null()
        && result["content"].as_array().is_some_and(|parts| {
            !parts.is_empty()
                && parts
                    .iter()
                    .all(|part| part["type"] == "text" && part["text"].is_string())
        })
    {
        entry.output = text_content(&result["content"]);
        return;
    }
    entry.output = ["aggregatedOutput", "result", "content", "error"]
        .iter()
        .find_map(|key| item.get(key).filter(|v| !v.is_null()))
        .map(display)
        .unwrap_or_default();
}

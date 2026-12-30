//! Codex calls, lifecycle events and waits share a target. Only a launch
//! establishes ownership: a worker can also message its parent or a peer.
use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use super::{child_id, observed_at, set_report_time, Entry, EntryKind};
use crate::application::{presentation::excerpt, subagents::valid_id};

pub(in crate::application::conversation) fn is_item(item: &Value) -> bool {
    matches!(
        item["type"].as_str(),
        Some("collabAgentToolCall" | "subAgentActivity")
    )
}

fn is_launch(item: &Value) -> bool {
    match item["type"].as_str() {
        Some("subAgentActivity") => item["kind"] == "started",
        Some("collabAgentToolCall") => item["tool"] == "spawnAgent",
        _ => false,
    }
}

pub(in crate::application) fn has_activity(method: &str, data: &Value) -> bool {
    match method {
        "item/started" | "item/completed" => is_item(&data["item"]),
        "turn/completed" => data["turn"]["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(is_item)),
        _ => false,
    }
}

pub(in crate::application::conversation) fn is_task(entry: &Entry) -> bool {
    entry.id.starts_with("codex-") && entry.metadata["codexAction"].is_string()
}

/// An activity target is only a correlation key. `child_id` proves ownership.
pub(in crate::application) fn target_id(entry: &Entry) -> Option<&str> {
    child_id(entry).or_else(|| entry.metadata["codexTarget"].as_str())
}

pub(in crate::application::conversation) fn items(
    item: &Value,
    id: String,
    complete: bool,
) -> Vec<Entry> {
    if item["type"] == "subAgentActivity" {
        let target = item["agentThreadId"].as_str().filter(|id| valid_id(id));
        let action = item["kind"].as_str().unwrap_or_default();
        return vec![task(item, id, action, target, complete)];
    }

    let action = item["tool"].as_str().unwrap_or_default();
    let mut receivers: Vec<_> = item["receiverThreadIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if receivers.is_empty() {
        if let Some(states) = item["agentsStates"].as_object() {
            receivers.extend(states.keys().map(String::as_str));
        }
    }
    let mut seen = HashSet::new();
    receivers.retain(|&id| valid_id(id) && item["senderThreadId"] != id && seen.insert(id));
    if receivers.is_empty() && action == "spawnAgent" {
        // The started event precedes assignment of the receiver ID.
        return vec![task(item, id, action, None, complete)];
    }
    let multiple = receivers.len() > 1;
    receivers
        .into_iter()
        .filter_map(|target| {
            // A wait can time out or return a result for just one of its targets.
            if matches!(action, "wait" | "listAgents") && item["agentsStates"][target].is_null() {
                return None;
            }
            let key = if multiple {
                format!("{id}:{target}")
            } else {
                id.clone()
            };
            Some(task(item, key, action, Some(target), complete))
        })
        .collect()
}

fn task(item: &Value, id: String, action: &str, target: Option<&str>, complete: bool) -> Entry {
    let state = &item["agentsStates"][target.unwrap_or_default()];
    let call = item["status"].as_str().unwrap_or_default();
    let done = call == "completed" || (call.is_empty() && complete);
    // A completed spawn only acknowledges delivery. A linked worker can
    // outlive both that call and the parent turn.
    let status = match state["status"].as_str() {
        Some("completed") => "completed",
        Some("errored" | "failed" | "notFound") => "error",
        Some("shutdown" | "interrupted") => "cancelled",
        _ if matches!(action, "closeAgent" | "interruptAgent") && done => "cancelled",
        Some("pendingInit" | "running") => "running",
        _ if matches!(call, "failed" | "errored") || !item["error"].is_null() => "error",
        _ if call == "interrupted" || action == "interrupted" => "cancelled",
        _ if action == "completed" || (target.is_none() && done) => "completed",
        _ => "running",
    };
    let mut entry = Entry::new(id, EntryKind::Tool, String::new(), status != "running");
    entry.metadata = json!({"codexAction":action});
    if let Some(target) = target {
        if is_launch(item) {
            entry.metadata["sessionID"] = target.into();
            entry.set_background();
        } else {
            entry.metadata["codexTarget"] = target.into();
        }
    }
    set_status(&mut entry, status);
    let agent = item["agentPath"]
        .as_str()
        .and_then(|path| path.trim_end_matches('/').rsplit('/').next())
        .or(item["agent"].as_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("Subagent");
    let prompt = item["prompt"].as_str().unwrap_or_default();
    let description = item["description"]
        .as_str()
        .unwrap_or(prompt)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Delegated task");
    entry.input = json!({
        "agent":agent, "description":excerpt(description), "prompt":prompt, "model":item["model"]
    })
    .to_string();
    let message = state["message"].as_str().or(item["message"].as_str());
    if status == "error" {
        entry.error = item["error"]["message"]
            .as_str()
            .or(item["error"].as_str())
            .or(message)
            .unwrap_or_default()
            .into();
    } else if status != "running" {
        entry.output = message
            .or(item["output"].as_str())
            .unwrap_or_default()
            .into();
    }
    entry
}

fn followup(action: &str) -> bool {
    matches!(
        action,
        "sendInput" | "sendMessage" | "resumeAgent" | "followupTask" | "interacted"
    )
}

fn set_status(entry: &mut Entry, status: &str) {
    // Keep the reported worker state for a late launch, but a delivered message
    // by itself isn't a running background task in the sender's conversation.
    entry.metadata["status"] = status.into();
    let action = entry.metadata["codexAction"].as_str().unwrap_or_default();
    let unlinked = entry.metadata["codexTarget"].is_string();
    if unlinked && (status == "running" || followup(action)) {
        entry.name = "Agent activity".into();
    } else {
        entry.name = "subagent".into();
    }
    let progress = if unlinked && status == "running" {
        "completed"
    } else {
        status
    };
    entry.set_progress(progress != "running", progress.to_owned());
}

/// Preserve the launch ID (also the open detail tab's key) and its prompt.
/// Resolved names and models often only arrive with the lifecycle item.
pub(in crate::application::conversation) fn merge(task: &mut Entry, update: &mut Entry) {
    if let Some(child) = child_id(update) {
        if task.metadata["codexTarget"].is_string() {
            std::mem::swap(task, update);
            return merge(task, update);
        }
        task.metadata["sessionID"] = child.into();
        task.set_background();
    }
    task.started_at = task.started_at.or(update.started_at);
    if task.metadata["turnId"].is_null() {
        task.metadata["turnId"] = update.metadata["turnId"].clone();
    }
    let action = update.metadata["codexAction"].as_str().unwrap_or_default();
    merge_details(task, update, action);

    let status = update.metadata["status"]
        .as_str()
        .unwrap_or(update.status());
    let complete = status != "running";
    // A sparse spawn receipt must not finish a child linked by an earlier event.
    if child_id(task).is_some() && target_id(update).is_none() && status == "completed" {
        return;
    }
    let followup = followup(action);
    let at = observed_at(update).or_else(|| update.started_at.filter(|_| !complete));
    if observed_at(task)
        .zip(at)
        .is_some_and(|(known, at)| at < known)
    {
        return;
    }
    if task.metadata["status"] != "running" && !task.settled_by_parent() {
        // Closing a finished worker or replaying its launch is not a new result.
        if !complete {
            if !followup || observed_at(task).is_some_and(|end| at.is_none_or(|at| at <= end)) {
                return;
            }
            task.output = String::new();
            task.error = String::new();
        } else if matches!(action, "closeAgent" | "interruptAgent" | "interrupted")
            || (task.status() != status && (!task.output.is_empty() || !task.error.is_empty()))
            || (task.status() != "completed" && status == "completed")
        {
            return;
        }
    }
    if task.metadata["codexTarget"].is_string() {
        // Until the launch arrives, keep the action that produced this state
        // so a follow-up can supersede earlier results when pages are joined.
        task.metadata["codexAction"] = action.into();
    }
    set_status(task, status);
    if !update.error.is_empty() {
        task.error = std::mem::take(&mut update.error);
    }
    if !update.output.is_empty() {
        task.output = std::mem::take(&mut update.output);
    }
    super::sync_report_output(task);
    if complete {
        let end = update.metadata["ended"]
            .as_u64()
            .or(task.metadata["ended"].as_u64());
        set_report_time(task, end);
    } else if followup {
        set_report_time(task, at);
    }
}

fn merge_details(task: &mut Entry, update: &Entry, action: &str) {
    let mut input: Value = serde_json::from_str(&task.input).unwrap_or_default();
    let details: Value = serde_json::from_str(&update.input).unwrap_or_default();
    if input["agent"] == "Subagent" {
        input["agent"] = details["agent"].clone();
    }
    if input["model"].is_null() || (action == "started" && details["model"].is_string()) {
        input["model"] = details["model"].clone();
    }
    if (input["prompt"] == "" || action == "spawnAgent") && details["prompt"] != "" {
        input["prompt"] = details["prompt"].clone();
        input["description"] = details["description"].clone();
    }
    task.input = input.to_string();
}

pub(super) fn reconcile(entries: &mut Vec<Entry>) {
    let mut tasks = HashMap::new();
    let mut consumed = HashSet::new();
    for index in 0..entries.len() {
        let (before, rest) = entries.split_at_mut(index);
        let update = &mut rest[0];
        if update.previous_thread.is_some() || !is_task(update) {
            continue;
        }
        let Some(target) = target_id(update) else {
            continue;
        };
        let task = *tasks.entry(target.to_owned()).or_insert(index);
        if task != index {
            merge(&mut before[task], update);
            consumed.insert(index);
        }
    }
    let mut index = 0;
    entries.retain(|_| {
        let keep = !consumed.contains(&index);
        index += 1;
        keep
    });
}

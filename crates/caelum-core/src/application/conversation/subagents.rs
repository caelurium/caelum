//! Reconcile background launches with provider-tagged lifecycle reports.
use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use super::{set_metadata, Conversation, Entry, EntryKind};
use crate::application::subagents::{child_id, opencode_id};

pub(super) mod codex;
#[cfg(test)]
mod tests;

impl Conversation {
    /// The inbox and the live stream can deliver the same synthetic message.
    /// Once joined, it lives under the launch ID rather than its own message ID.
    pub(super) fn put_subagent_report(&mut self, report: Entry) {
        if report.complete()
            && self.entries.iter().rev().any(|entry| {
                entry.previous_thread.is_none()
                    && entry.complete()
                    && (entry.id == report.id || entry.metadata["subagentReport"] == report.id)
                    && child_id(entry) == child_id(&report)
                    && entry.status() == report.status()
                    && (entry.output == report.output || report.output.is_empty())
            })
        {
            return;
        }
        self.put(report);
    }

    /// The child can finish before the parent receives its report. Retire only
    /// launches covered by that execution. Codex may include the reply here.
    pub(in crate::application) fn finish_subagent(
        &mut self,
        child: &str,
        status: &'static str,
        at: u64,
        message: Option<&str>,
    ) {
        let mut changed = false;
        for entry in &mut self.entries {
            if entry.previous_thread.is_some()
                || child_id(entry) != Some(child)
                || entry
                    .started_at
                    .map_or(!codex::is_task(entry), |start| start > at)
                || observed_at(entry).is_some_and(|observed| observed > at)
            {
                continue;
            }
            if entry.complete()
                && !(codex::is_task(entry)
                    && (entry.status() == status || entry.status() == "completed")
                    && entry.output.is_empty()
                    && entry.error.is_empty()
                    && message.is_some())
            {
                continue;
            }
            clear_report(entry);
            entry.set_progress(true, status);
            entry.metadata["status"] = status.into();
            if let Some(message) = message {
                if status == "error" {
                    entry.error = message.into();
                } else {
                    entry.output = message.into();
                }
            }
            set_report_time(entry, Some(at));
            changed = true;
        }
        if changed {
            self.touch_rows();
        }
    }
}

pub(super) fn tool(entry: &mut Entry) {
    if entry.name != "subagent" {
        return;
    }
    if entry.metadata["sessionID"]
        .as_str()
        .is_some_and(|id| !opencode_id(id))
    {
        entry.metadata.as_object_mut().unwrap().remove("sessionID");
    }
    // A follow-up already names its child in the input. Its launch receipt
    // can be missing when the stream reconnects mid-call.
    if entry.metadata["sessionID"].is_null() && entry.input.trim_end().ends_with('}') {
        let input = serde_json::from_str::<Value>(&entry.input).unwrap_or_default();
        if let Some(id) = input["sessionID"].as_str().filter(|id| opencode_id(id)) {
            set_metadata(entry, "sessionID", id);
        }
    }
    let Some(child) = child_id(entry) else {
        return;
    };

    if matches!(entry.status(), "error" | "failed") {
        entry.metadata["status"] = entry.status().into();
    } else if entry.error.is_empty() && entry.metadata["status"] == "running" {
        entry.set_progress(false, "running");
        entry.set_background();
        entry.metadata.as_object_mut().unwrap().remove("ended");
        entry.output.clear();
    } else if entry.complete() {
        let attributes = format!("sessionID=\"{child}\" state=\"completed\"");
        entry.output = body(&entry.output, &attributes).into();
    }
}

pub(super) fn synthetic(data: &Value) -> Option<Entry> {
    report(data, None, None)
}

pub(super) fn report(data: &Value, inbox_id: Option<&str>, created: Option<u64>) -> Option<Entry> {
    if data["metadata"]["source"] != "subagent" {
        return None;
    }
    let child = data["metadata"]["childID"]
        .as_str()
        .filter(|id| opencode_id(id))?;
    let id = inbox_id
        .or(data["id"].as_str())
        .map(str::to_owned)
        .or_else(|| {
            data["_event_id"]
                .as_str()
                .map(|id| id.replacen("evt_", "msg_", 1))
        })?;
    let description = data["description"].as_str().unwrap_or("Delegated task");
    let state = data["metadata"]["state"].as_str().unwrap_or("completed");
    let attributes =
        format!("sessionID=\"{child}\" state=\"{state}\" description=\"{description}\"");
    let complete = state != "running";
    let mut entry = Entry::new(
        format!("opencode-{id}"),
        EntryKind::Tool,
        String::new(),
        complete,
    );
    entry.name = "subagent".into();
    entry.set_background();
    entry.set_progress(complete, state.to_owned());
    entry.input =
        json!({"agent": data["metadata"]["agent"], "description": description}).to_string();
    entry.output = body(data["text"].as_str().unwrap_or_default(), &attributes).into();
    entry.metadata = data["metadata"].clone();
    entry.metadata["sessionID"] = child.into();
    let at = created
        .or(data["_created"].as_u64())
        .or(data["time"]["created"].as_u64())
        .or_else(|| observed_at(&entry));
    set_report_time(&mut entry, at);
    Some(entry)
}

fn body<'a>(text: &'a str, attributes: &str) -> &'a str {
    let envelope = |tag: &str, kind: &str| {
        text.strip_prefix(&format!("<{tag} {kind}{attributes}>"))?
            .strip_suffix(&format!("</{tag}>"))
    };
    envelope("background-result", "kind=\"subagent\" ")
        .or_else(|| envelope("subagent", ""))
        .map(|body| {
            let body = body.strip_prefix('\n').unwrap_or(body);
            body.strip_suffix('\n').unwrap_or(body)
        })
        .unwrap_or(text)
}

fn observed_at(entry: &Entry) -> Option<u64> {
    entry.metadata["subagentObservedAt"]
        .as_u64()
        .or_else(|| entry.metadata["ended"].as_u64())
}

fn set_report_time(entry: &mut Entry, at: Option<u64>) {
    let (key, obsolete) = if entry.complete() {
        ("ended", "subagentObservedAt")
    } else {
        ("subagentObservedAt", "ended")
    };
    let metadata = entry.metadata.as_object_mut().unwrap();
    metadata.remove(obsolete);
    if let Some(at) = at {
        metadata.insert(key.into(), at.into());
    } else {
        metadata.remove(key);
    }
}

pub(super) fn report_order(entry: &Entry) -> (bool, Option<u64>) {
    (entry.complete(), observed_at(entry))
}

// Only the report travels to a new launch. Prompts, media and provider
// metadata belong to the original entry, even when a page changes the join.
struct Report {
    index: usize,
    call: Option<usize>,
    child: String,
    id: String,
    status: String,
    complete: bool,
    at: Option<u64>,
    output: String,
}

pub(super) fn reconcile(entries: &mut Vec<Entry>) {
    if entries
        .iter()
        .rev()
        .any(|entry| entry.previous_thread.is_none() && codex::is_task(entry))
    {
        return codex::reconcile(entries);
    }
    if !entries.iter().any(|entry| {
        entry.metadata["source"] == "subagent" || (child_id(entry).is_some() && !entry.complete())
    }) {
        return;
    }
    let mut calls: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.metadata["source"] != "subagent" {
            if let Some(child) = child_id(entry) {
                calls.entry(child.into()).or_default().push(index);
            }
        }
    }

    let mut reports: Vec<_> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            if entry.metadata["source"] != "subagent"
                && !entry.metadata["subagentReport"].is_string()
            {
                return None;
            }
            let child = child_id(entry)?;
            let mut at = observed_at(entry);
            let mut output = String::new();
            let call = calls.get(child).and_then(|calls| {
                // Delivery can replay an inbox result during the next run.
                // Its original completion time still determines which calls it covers.
                if let Some(&known) = calls
                    .iter()
                    .find(|&&i| entries[i].metadata["subagentReport"] == entry.id)
                {
                    if entries[known].complete() && entry.complete() {
                        at = observed_at(&entries[known]).or(at);
                        if entry.output.is_empty() {
                            output.clone_from(&entries[known].output);
                        }
                    }
                    if at.is_none() {
                        return Some(known);
                    }
                }
                calls
                    .iter()
                    .copied()
                    .filter(|&i| {
                        at.zip(entries[i].started_at)
                            .map_or(i <= index, |(at, start)| at >= start)
                    })
                    .max_by_key(|&i| (entries[i].started_at, i))
            });
            Some(Report {
                index,
                call,
                child: child.into(),
                id: entry.metadata["subagentReport"]
                    .as_str()
                    .unwrap_or(&entry.id)
                    .into(),
                status: entry.status().into(),
                complete: entry.complete(),
                at,
                output,
            })
        })
        .collect();
    // Resolve every replay against the original outputs before moving any of
    // them. Unmatched reports keep their output until the launch page arrives.
    let mut consumed = HashSet::new();
    for report in &mut reports {
        let Some(call) = report.call else { continue };
        let entry = &mut entries[report.index];
        if !entry.output.is_empty() {
            report.output = std::mem::take(&mut entry.output);
        }
        if entry.metadata["source"] == "subagent" {
            consumed.insert(report.index);
        }
        if entry.metadata["subagentReport"].is_string() && call != report.index {
            clear_report(entry);
        }
    }
    reports.sort_by_key(|report| (report.at, report.complete, report.index));
    let mut unmatched_progress = HashMap::new();
    for report in reports {
        let at = report.at;
        if let Some(previous) = unmatched_progress.remove(&report.child) {
            consumed.insert(previous);
        }
        let Some(call) = report.call else {
            if !report.complete {
                unmatched_progress.insert(report.child, report.index);
            }
            continue;
        };
        let task = &mut entries[call];
        let stale_progress = !report.complete && task.complete() && !task.settled_by_parent();
        let older_report = task.metadata["subagentReport"].is_string()
            && report_order(task) > (report.complete, at);
        if stale_progress || older_report {
            continue;
        }
        task.set_progress(report.complete, report.status.clone());
        if !report.complete {
            task.set_background();
        }
        task.output = report.output;
        sync_report_output(task);
        task.metadata["status"] = report.status.as_str().into();
        task.metadata["subagentReport"] = report.id.into();
        set_report_time(task, at);
        if !report.complete {
            continue;
        }
        for &earlier in &calls[&report.child] {
            if earlier == call {
                continue;
            }
            let task = &mut entries[earlier];
            if at
                .zip(task.started_at)
                .is_none_or(|(end, start)| end < start)
            {
                continue;
            }
            if task.complete() {
                let newer_join = task.background()
                    && task.error.is_empty()
                    && !task.metadata["subagentReport"].is_string()
                    && task.metadata["ended"]
                        .as_u64()
                        .zip(at)
                        .is_some_and(|(known, at)| known > at);
                if !newer_join {
                    continue;
                }
            }
            if !task.complete() && task.metadata["subagentReport"].is_string() {
                clear_report(task);
            }
            task.set_progress(true, report.status.clone());
            task.metadata["status"] = report.status.as_str().into();
            task.metadata["ended"] = at.into();
        }
    }
    let mut index = 0;
    entries.retain(|_| {
        let keep = !consumed.contains(&index);
        index += 1;
        keep
    });
}

fn sync_report_output(task: &mut Entry) {
    // Only unfinished tasks accept deltas that need a replay prefix.
    if task.complete() {
        task.history_output = String::new();
    } else {
        task.history_output.clone_from(&task.output);
    }
    task.stream_output = String::new();
}

pub(super) fn clear_report(task: &mut Entry) {
    task.output = String::new();
    task.history_output = String::new();
    task.stream_output = String::new();
    let metadata = task.metadata.as_object_mut().unwrap();
    metadata.remove("subagentObservedAt");
    metadata.remove("subagentReport");
}

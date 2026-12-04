//! Reconcile background launches with provider-tagged lifecycle reports.
use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use super::{Entry, EntryKind};
use crate::application::subagents::{child_id, valid_id};

pub(super) fn tool(entry: &mut Entry) {
    if entry.name != "subagent" || child_id(entry).is_none() {
        return;
    }

    if matches!(entry.status(), "error" | "failed") {
        entry.metadata["status"] = entry.status().into();
    } else if entry.error.is_empty() && entry.metadata["status"] == "running" {
        entry.set_progress(false, "running");
        entry.set_background();
        entry.metadata.as_object_mut().unwrap().remove("ended");
        entry.output.clear();
    } else if entry.complete() {
        let id = child_id(entry).unwrap();
        let header = format!("<subagent sessionID=\"{id}\" state=\"completed\">");
        entry.output = body(&entry.output, &header).into();
    }
}

pub(super) fn synthetic(data: &Value) -> Option<Entry> {
    if data["metadata"]["source"] != "subagent" {
        return None;
    }
    let child = data["metadata"]["childID"]
        .as_str()
        .filter(|id| valid_id(id))?;
    let id = data["id"].as_str().map(str::to_owned).or_else(|| {
        data["_event_id"]
            .as_str()
            .map(|id| id.replacen("evt_", "msg_", 1))
    })?;
    let description = data["description"].as_str().unwrap_or("Delegated task");
    let state = data["metadata"]["state"].as_str().unwrap_or("completed");
    let header =
        format!("<subagent sessionID=\"{child}\" state=\"{state}\" description=\"{description}\">");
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
    entry.output = body(data["text"].as_str().unwrap_or_default(), &header).into();
    entry.metadata = data["metadata"].clone();
    entry.metadata["sessionID"] = child.into();
    let at = data["_created"]
        .as_u64()
        .or(data["time"]["created"].as_u64())
        .or_else(|| observed_at(&entry));
    set_report_time(&mut entry, at);
    Some(entry)
}

fn body<'a>(text: &'a str, header: &str) -> &'a str {
    text.strip_prefix(header)
        .and_then(|body| body.strip_suffix("</subagent>"))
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

pub(super) fn reconcile(entries: &mut Vec<Entry>) {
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
            let at = observed_at(entry);
            let call = calls.get(child).and_then(|calls| {
                if at.is_none() {
                    if let Some(&known) = calls
                        .iter()
                        .find(|&&i| entries[i].metadata["subagentReport"] == entry.id)
                    {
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
            Some((index, entry.clone(), call))
        })
        .collect();
    for (index, entry, call) in &reports {
        if entry.metadata["subagentReport"].is_string() && call.is_some_and(|call| call != *index) {
            clear_report(&mut entries[*index]);
        }
    }
    reports.sort_by_key(|(index, entry, _)| (observed_at(entry), entry.complete(), *index));
    let mut consumed = HashSet::new();
    let mut unmatched_progress = HashMap::new();
    for (result, report, call) in reports {
        let child = child_id(&report).unwrap();
        let at = observed_at(&report);
        if let Some(previous) = unmatched_progress.remove(child) {
            consumed.insert(previous);
        }
        let Some(call) = call else {
            if !report.complete() {
                unmatched_progress.insert(child.to_owned(), result);
            }
            continue;
        };
        let task = &mut entries[call];
        if report.metadata["source"] == "subagent" {
            consumed.insert(result);
        }
        let stale_progress = !report.complete() && task.complete() && !task.settled_by_parent();
        let older_report = task.metadata["subagentReport"].is_string()
            && report_order(task) > report_order(&report);
        if stale_progress || older_report {
            continue;
        }
        let report_id = report.metadata["subagentReport"]
            .as_str()
            .unwrap_or(&report.id);
        task.set_progress(report.complete(), report.status().to_owned());
        if !report.complete() {
            task.set_background();
        }
        task.output.clone_from(&report.output);
        task.history_output.clone_from(&task.output);
        task.stream_output.clear();
        task.metadata["status"] = report.status().into();
        task.metadata["subagentReport"] = report_id.into();
        set_report_time(task, at);
        if !report.complete() {
            continue;
        }
        for &earlier in &calls[child] {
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
            task.set_progress(true, report.status().to_owned());
            task.metadata["status"] = report.status().into();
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

pub(super) fn clear_report(task: &mut Entry) {
    task.output.clear();
    task.history_output.clear();
    task.stream_output.clear();
    let metadata = task.metadata.as_object_mut().unwrap();
    metadata.remove("subagentObservedAt");
    metadata.remove("subagentReport");
}

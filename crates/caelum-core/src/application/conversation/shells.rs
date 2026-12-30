//! Native shell records and tool-launched background completion messages.
use serde_json::{json, Value};

use super::{display, Conversation, Entry, EntryKind};
use crate::application::presentation::{entry_outcome, Outcome};
use crate::opencode::ShellEnd;
use caelum_protocol::OpenCodeBackgroundShell as Shell;

impl Conversation {
    pub fn shell_result(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().rev().find(|entry| {
            entry.previous_thread.is_none()
                && entry.background()
                && entry.complete()
                && entry.id.strip_prefix("opencode-shell-") == Some(id)
        })
    }

    pub(in crate::application) fn finish_shell(
        &mut self,
        shell: &Shell,
        end: &ShellEnd,
        output: &str,
    ) {
        let id = format!("opencode-shell-{}", shell.id);
        if let Some(entry) =
            self.entries.iter_mut().rev().find(|e| {
                e.previous_thread.is_none() && e.id == id && e.background() && e.complete()
            })
        {
            // A transcript result is authoritative. A list-only launch can
            // still supply missing timing, command and the last observed tail.
            entry.started_at.get_or_insert(shell.started_at);
            if entry.input.is_empty() {
                entry.input.clone_from(&shell.command);
            }
            if entry.output.is_empty() {
                output.clone_into(&mut entry.output);
            }
        } else {
            let mut info = json!({
                "id": shell.id, "command": shell.command, "time": {"started": shell.started_at}
            });
            if let ShellEnd::Finished {
                status,
                exit,
                signal,
                completed,
            } = end
            {
                info["status"] = status.as_str().into();
                info["exit"] = json!(exit);
                info["signal"] = json!(signal);
                info["time"]["completed"] = json!(completed);
            }
            if let Some(entry) = entry_with_output(&info, output.into()) {
                self.put(entry);
            }
        }
        self.touch_rows();
    }

    pub(in crate::application) fn recover_shell_results(&mut self, messages: &[Value]) {
        for message in messages {
            // A recovery page can include large logs from unrelated jobs.
            // Check the handle before unpacking the envelope or copying output.
            let unresolved = |id: &str| {
                self.shell_result(id)
                    .is_some_and(|entry| entry_outcome(entry) == Outcome::Unknown)
            };
            let result = match message["type"].as_str() {
                Some("synthetic") if synthetic_id(message).is_some_and(unresolved) => {
                    synthetic(message)
                }
                Some("shell") if history_id(message).is_some_and(unresolved) => history(message),
                _ => None,
            };
            if let Some(result) = result.filter(Entry::complete) {
                self.put(result);
                self.touch_rows();
            }
        }
    }
}

fn synthetic_id(data: &Value) -> Option<&str> {
    if data["metadata"]["source"] != "shell" {
        return None;
    }
    ["shellID", "jobID"]
        .into_iter()
        .find_map(|key| data["metadata"][key].as_str().filter(|id| !id.is_empty()))
}

pub(in crate::application) fn completed_id<'a>(method: &str, data: &'a Value) -> Option<&'a str> {
    match method {
        "session.shell.ended" => data["shell"]["id"].as_str().filter(|id| !id.is_empty()),
        "session.synthetic" if data["metadata"]["state"] != "running" => synthetic_id(data),
        "session.inbox.enqueued" if data["item"]["type"] == "synthetic" => {
            completed_id("session.synthetic", &data["item"]["payload"])
        }
        _ => None,
    }
}

pub(super) fn synthetic(data: &Value) -> Option<Entry> {
    let id = synthetic_id(data)?;
    let command = data["description"].as_str().unwrap_or_default();
    let state = data["metadata"]["state"].as_str().unwrap_or("unknown");
    let text = data["text"].as_str().unwrap_or_default();

    // OpenCode interpolates the raw command, including quotes and newlines.
    // Verify the entire outer envelope; the output can itself contain markup.
    let job = data["metadata"]["jobID"].as_str().filter(|s| !s.is_empty());
    let envelope = |tag: &str, kind: &str, key: &str| {
        let header = format!("<{tag} {kind}id=\"{key}\" state=\"{state}\" command=\"{command}\">");
        text.strip_prefix(&header)?
            .strip_suffix(&format!("</{tag}>"))
    };
    let output = job
        .into_iter()
        .chain([id])
        .find_map(|key| envelope("background-result", "kind=\"shell\" ", key))
        .or_else(|| envelope("shell", "", id))
        .map(|body| {
            let body = body.strip_prefix('\n').unwrap_or(body);
            body.strip_suffix('\n').unwrap_or(body)
        })
        .unwrap_or(text);
    entry_with_output(
        &json!({
            "id": id, "command": command, "status": state,
            "exit": data["metadata"]["exit"], "metadata": data["metadata"],
            "time": {"completed": data["_created"].as_u64().or(data["time"]["created"].as_u64())}
        }),
        output.into(),
    )
}

fn history_id(message: &Value) -> Option<&str> {
    message["shellID"]
        .as_str()
        .or_else(|| message["id"].as_str())
}

pub(super) fn history(message: &Value) -> Option<Entry> {
    entry(
        &json!({
            "id": history_id(message)?,
            "command": message["command"], "status": message["status"],
            "exit": message["exit"], "signal": message["signal"], "metadata": message["metadata"],
            "time": {"started": message["time"]["created"], "completed": message["time"]["completed"]}
        }),
        &message["output"],
    )
}

pub(super) fn entry(shell: &Value, output: &Value) -> Option<Entry> {
    let output = if output.is_object() {
        &output["output"]
    } else {
        output
    };
    entry_with_output(shell, display(output))
}

fn entry_with_output(shell: &Value, output: String) -> Option<Entry> {
    let id = shell["id"].as_str()?;
    let mut entry = Entry::new(
        format!("opencode-shell-{id}"),
        EntryKind::Tool,
        String::new(),
        shell["status"] != "running",
    );
    entry.name = "Background shell".into();
    entry.set_background();
    entry.started_at = shell["time"]["started"]
        .as_u64()
        .or(shell["started"].as_u64())
        .or(shell["startedAt"].as_u64());
    entry.metadata = shell["metadata"]
        .as_object()
        .cloned()
        .unwrap_or_default()
        .into();
    for key in ["exit", "signal", "cwd", "timeout", "killed"] {
        if !shell[key].is_null() {
            entry.metadata[key] = shell[key].clone();
        }
    }
    if let Some(ended) = shell["time"]["completed"]
        .as_u64()
        .or(shell["ended"].as_u64())
    {
        entry.metadata["ended"] = ended.into();
    }
    entry.input = display(&shell["command"]);
    entry.output = output;
    let meta = &entry.metadata;
    let exit = meta["exit"].as_i64();
    let status = match shell["status"].as_str() {
        Some("running") => "running".into(),
        Some("timeout" | "timed_out") => "timed_out".into(),
        _ if meta["timeout"] == true || meta["timeout"].as_u64().is_some_and(|ms| ms > 0) => {
            "timed_out".into()
        }
        _ if exit.is_some_and(|code| code != 0) => format!("failed (exit {})", meta["exit"]),
        Some("error" | "failed") => "failed".into(),
        Some("killed" | "cancelled" | "canceled" | "interrupted") => "interrupted".into(),
        _ if meta["killed"] == true => "interrupted".into(),
        _ if meta["signal"].as_str().is_some_and(|s| !s.is_empty()) => "failed".into(),
        Some("success" | "succeeded") => "completed".into(),
        _ if exit == Some(0) => "completed".into(),
        // Job completion means the command returned, not necessarily exit 0.
        _ => "unknown".into(),
    };
    entry.set_progress(entry.complete(), status);
    Some(entry)
}

/// A late result can add output to a known exit, or resolve a released handle.
/// Never downgrade a failure to an unqualified completion.
pub(super) fn merge_result(snapshot: &mut Entry, current: &Entry) {
    if snapshot.input.is_empty() {
        snapshot.input.clone_from(&current.input);
    }
    let previous = entry_outcome(current);
    let next = entry_outcome(snapshot);
    if previous == Outcome::Failure || (current.complete() && next == Outcome::Unknown) {
        snapshot.set_progress(true, current.status().to_owned());
        for key in ["exit", "exitCode", "signal", "timeout", "killed", "error"] {
            if !current.metadata[key].is_null() {
                snapshot.metadata[key] = current.metadata[key].clone();
            }
        }
    }
}

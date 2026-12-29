//! Tool invocations are stable while output, errors and elapsed time change.
use super::entry::entry_result;
use super::patch::patch_text;
use super::{
    command_action, duration, entry_duration, is_web_fetch, tool_diagnostic, tool_hint, Entry,
    EntryKind, Fetch, Outcome,
};
use serde_json::Value;
use std::borrow::Cow;
use std::sync::LazyLock;

/// Complete, owned presentation for callers that also need the residual input.
pub struct Tool {
    pub name: String,
    pub summary: String,
    /// Full, sanitized command when the heading only shows a short invocation.
    pub command: Option<String>,
    pub fetch: Option<Fetch>,
    pub failed_exit: Option<i64>,
    pub paths: Vec<String>,
    pub patch: String,
    pub input: String,
    pub output: String,
    pub error: String,
    pub outcome: Outcome,
    pub details: Vec<String>,
    pub timing: String,
}

/// The input-dependent part of a transcript row. Only MCP arguments are
/// displayed verbatim; other tools expose their heading and structured details.
pub struct ToolCall {
    pub name: String,
    pub summary: String,
    pub command: Option<String>,
    pub fetch: Option<Fetch>,
    pub paths: Vec<String>,
    pub patch: String,
    pub arguments: String,
    pub details: Vec<String>,
}

pub struct ToolResult<'a> {
    pub failed_exit: Option<i64>,
    pub output: Cow<'a, str>,
    pub error: Cow<'a, str>,
    pub outcome: Outcome,
    pub elapsed_ms: Option<u64>,
}

impl Tool {
    pub fn from_entry(entry: &Entry, now: u64) -> Self {
        let call = ToolCall::parse(entry, true);
        let result = call.result(entry, now);
        Self {
            name: call.name,
            summary: call.summary,
            command: call.command,
            fetch: call.fetch,
            failed_exit: result.failed_exit,
            paths: call.paths,
            patch: call.patch,
            input: call.arguments,
            output: result.output.into_owned(),
            error: result.error.into_owned(),
            outcome: result.outcome,
            details: call.details,
            timing: result.elapsed_ms.map(duration).unwrap_or_default(),
        }
    }
}

pub(in crate::application) fn tool_label(entry: &Entry) -> &str {
    match entry.kind() {
        EntryKind::Reasoning if entry.complete() => "Thought",
        EntryKind::Reasoning => "Thinking",
        EntryKind::Compaction => "Context compaction",
        _ => match entry.name.as_str() {
            "commandExecution" => command_action(entry).unwrap_or("Run"),
            "shell" | "bash" | "exec_command" | "Background shell" => "Run",
            "execute" => "Code",
            "fileChange" | "apply_patch" | "edit" | "patch" | "write" => "Patch",
            "read" | "read_file" | "imageView" => "Read",
            "grep" | "glob" | "search" | "webSearch" | "websearch" => "Search",
            name if is_web_fetch(name) => "Fetch",
            "mcpToolCall" => "MCP",
            "plan" => "Plan",
            "" => "Tool",
            other => other,
        },
    }
}

impl ToolCall {
    pub fn from_entry(entry: &Entry) -> Self {
        Self::parse(entry, false)
    }

    fn parse(entry: &Entry, full_input: bool) -> Self {
        let name = tool_label(entry);
        let mut input = tool_input(entry, name, || serde_json::from_str(&entry.input).ok());
        let paths = paths(entry, name, &input);
        let details = tool_hint::details(entry, name, &input);
        let (summary, clipped) = tool_hint::summary(entry, name, &input, &paths);
        let patch = take_patch(name, &mut input);
        if full_input && matches!(name, "Read" | "Run" | "Code" | "Patch") {
            trim_input(
                &mut input,
                name,
                !patch.is_empty(),
                (!clipped).then_some(&summary),
            );
        }
        let (summary, command) = tool_hint::heading(entry, name, summary);
        let fetch = if name == "Fetch" {
            Fetch::from_input(&input)
        } else {
            None
        };
        let arguments = if name == "MCP" || (full_input && name != "Fetch") {
            match input {
                Value::Null => String::new(),
                Value::String(text) => text,
                value => serde_json::to_string_pretty(&value).unwrap_or_default(),
            }
        } else {
            String::new()
        };
        Self {
            name: name.into(),
            summary,
            command,
            fetch,
            paths,
            patch,
            arguments,
            details,
        }
    }

    /// Borrow provider output unless sanitizing it actually changes the text.
    pub fn result<'a>(&self, entry: &'a Entry, now: u64) -> ToolResult<'a> {
        let (outcome, failed_exit) = entry_result(entry);
        let visible = |text: &'a str| {
            if outcome == Outcome::Failure && tool_diagnostic(text) {
                Cow::Borrowed("")
            } else if self.name == "Run" {
                hide_shell_ids(text)
            } else {
                Cow::Borrowed(text)
            }
        };
        let output = visible(&entry.output);
        let error = if entry.error == entry.output {
            output.clone()
        } else {
            visible(&entry.error)
        };
        let elapsed = entry_duration(entry).or_else(|| {
            entry
                .started_at
                .filter(|_| !entry.complete())
                .map(|start| now.saturating_sub(start))
        });
        ToolResult {
            output,
            error,
            failed_exit,
            outcome,
            elapsed_ms: elapsed,
        }
    }
}

fn tool_input(entry: &Entry, name: &str, parse: impl FnOnce() -> Option<Value>) -> Value {
    let mut input = if entry.name == "commandExecution" && name != "Run" {
        Value::Null
    } else if entry.input.is_empty() || tool_hint::literal_input(entry) {
        Value::String(entry.input.clone())
    } else {
        parse().unwrap_or_else(|| Value::String(entry.input.clone()))
    };
    if name == "Run" {
        match &mut input {
            Value::Object(fields) => {
                fields.remove("id");
            }
            Value::String(text) => {
                if let Cow::Owned(clean) = hide_shell_ids(text) {
                    *text = clean;
                }
            }
            _ => {}
        }
    }
    input
}

fn take_patch(name: &str, input: &mut Value) -> String {
    match (name, input) {
        ("Patch", Value::String(raw)) => std::mem::take(raw),
        ("Patch", patch) => patch_text(patch),
        _ => String::new(),
    }
}

/// Some providers put paths inside arbitrary argument objects. Reuse the
/// summary's parsed input without building a row or touching tool output.
pub(super) fn edit_fallback(entry: &Entry, parsed: Option<Value>) -> (Vec<String>, String) {
    let name = tool_label(entry);
    let mut input = tool_input(entry, name, || parsed);
    let paths = paths(entry, name, &input);
    (paths, take_patch(name, &mut input))
}

pub(super) fn hide_shell_ids(text: &str) -> Cow<'_, str> {
    static SHELL_ID: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)(<shell\b[^>]*?)\s+id\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)"#)
            .expect("shell ID regex")
    });
    if text.contains('<') {
        SHELL_ID.replace_all(text, "$1")
    } else {
        Cow::Borrowed(text)
    }
}

fn trim_input(input: &mut Value, name: &str, has_patch: bool, summary: Option<&str>) {
    match input {
        Value::Object(fields) => {
            fields.retain(|key, value| match key.as_str() {
                "path" | "filePath" | "file_path" | "filename" | "cwd" | "workdir"
                | "background" => false,
                "offset" | "limit" if name == "Read" => !value.is_u64(),
                "patch" | "patchText" | "diff" | "oldString" | "old_string" | "newString"
                | "new_string" => !has_patch,
                "command" | "cmd" | "code" | "description" => {
                    !summary.is_some_and(|s| value.as_str() == Some(s))
                }
                _ => true,
            });
            if fields.is_empty() {
                *input = Value::Null;
            }
        }
        Value::Array(values) => {
            values.retain_mut(|value| {
                trim_input(value, name, has_patch, summary);
                !value.is_null()
            });
            if values.is_empty() {
                *input = Value::Null;
            }
        }
        Value::String(value) if has_patch || summary == Some(value.as_str()) => {
            *input = Value::Null
        }
        _ => {}
    }
}

fn paths(entry: &Entry, name: &str, input: &Value) -> Vec<String> {
    let mut paths = Vec::new();
    if entry.name == "commandExecution" && name == "Read" {
        collect_paths(&entry.metadata["commandActions"], &mut paths);
    } else if entry.name == "imageView" && !entry.input.is_empty() {
        paths.push(entry.input.clone());
    } else if name != "Fetch" {
        collect_paths(input, &mut paths);
    }
    paths.sort_unstable();
    paths.dedup();
    paths
}

fn collect_paths(input: &Value, out: &mut Vec<String>) {
    match input {
        Value::Object(map) => {
            for (key, value) in map {
                if matches!(key.as_str(), "path" | "filePath" | "file_path" | "filename") {
                    if let Some(path) = value.as_str() {
                        out.push(path.into());
                    }
                } else if value.is_array() || value.is_object() {
                    collect_paths(value, out);
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_paths(value, out);
            }
        }
        _ => {}
    }
}

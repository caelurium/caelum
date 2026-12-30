//! Interpret provider inputs before building a tool row or a turn summary.
use super::{tool_hint, tool_label, turn_summary::patch_text, Entry, Fetch, ToolHeading};
use caelum_protocol::LineChanges;
use serde_json::Value;
use std::borrow::Cow;

pub(super) struct Invocation<'a> {
    entry: &'a Entry,
    pub name: &'a str,
    input: Value,
    action: bool,
}

impl<'a> Invocation<'a> {
    pub fn parse(entry: &'a Entry) -> Self {
        Self::with_json(entry, || serde_json::from_str(&entry.input).ok())
    }

    // Turn summaries may have already parsed the JSON looking for recorded edits.
    pub fn with_json(entry: &'a Entry, json: impl FnOnce() -> Option<Value>) -> Self {
        let name = tool_label(entry);
        let action = entry.name == "commandExecution" && name != "Run";
        let mut input = if action {
            Value::Null
        } else {
            tool_hint::input(entry, json).unwrap_or_else(|| Value::String(entry.input.clone()))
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
        Self {
            entry,
            name,
            input,
            action,
        }
    }

    pub fn paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        if self.action && self.name == "Read" {
            collect_paths(&self.entry.metadata["commandActions"], &mut paths);
        } else if self.entry.name == "imageView" && !self.entry.input.is_empty() {
            paths.push(self.entry.input.clone());
        } else if self.name != "Fetch" {
            collect_paths(&self.input, &mut paths);
        }
        paths.sort();
        paths.dedup();
        paths
    }

    pub fn patch(&self, changes: Option<&mut LineChanges>) -> String {
        if self.name == "Patch" {
            patch_text(&self.input, changes)
        } else {
            String::new()
        }
    }

    pub fn details(&self) -> Vec<String> {
        tool_hint::details(self.entry, self.name, &self.input)
    }

    pub fn heading(&mut self, paths: &[String], displayed_patch: Option<&str>) -> ToolHeading {
        let (summary, command) = if self.action {
            tool_hint::action_heading(self.entry)
        } else {
            let summary = tool_hint::summary(self.entry, &self.input, paths);
            // Only full rows disclose arguments. Trim against the unshortened summary.
            if let Some(patch) =
                displayed_patch.filter(|_| matches!(self.name, "Read" | "Run" | "Code" | "Patch"))
            {
                trim_tool_input(&mut self.input, self.name, patch, &summary);
            }
            tool_hint::heading(self.name, summary)
        };
        ToolHeading {
            name: self.name.into(),
            summary,
            command,
        }
    }

    pub fn arguments(self) -> (String, Option<Fetch>) {
        if self.name == "Fetch" {
            return (String::new(), Fetch::from_input(&self.input));
        }
        let input = match self.input {
            Value::Null => String::new(),
            Value::String(text) => text,
            value => serde_json::to_string_pretty(&value).unwrap_or_default(),
        };
        (input, None)
    }
}

pub(super) fn hide_shell_ids(text: &str) -> Cow<'_, str> {
    static SHELL_ID: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    SHELL_ID
        .get_or_init(|| {
            regex::Regex::new(r#"(?i)(<shell\b[^>]*?)\s+id\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)"#)
                .expect("shell ID regex")
        })
        .replace_all(text, "$1")
}

fn trim_tool_input(input: &mut Value, name: &str, patch: &str, summary: &str) {
    match input {
        Value::Object(fields) => {
            fields.retain(|key, value| {
                if matches!(
                    key.as_str(),
                    "path"
                        | "filePath"
                        | "file_path"
                        | "filename"
                        | "cwd"
                        | "workdir"
                        | "background"
                ) {
                    return false;
                }
                if name == "Read" && matches!(key.as_str(), "offset" | "limit") && value.is_u64() {
                    return false;
                }
                if name == "Patch"
                    && !patch.is_empty()
                    && matches!(
                        key.as_str(),
                        "patch"
                            | "patchText"
                            | "diff"
                            | "oldString"
                            | "old_string"
                            | "newString"
                            | "new_string"
                    )
                {
                    return false;
                }
                !(matches!(key.as_str(), "command" | "cmd" | "code" | "description")
                    && value.as_str() == Some(summary)
                    && (matches!(name, "Run" | "Code") || summary.chars().count() <= 180))
            });
            if fields.is_empty() {
                *input = Value::Null;
            }
        }
        Value::Array(values) => {
            for value in values.iter_mut() {
                trim_tool_input(value, name, patch, summary);
            }
            values.retain(|v| !v.is_null());
            if values.is_empty() {
                *input = Value::Null;
            }
        }
        Value::String(value)
            if (name == "Patch" && !patch.is_empty())
                || (value == summary
                    && (matches!(name, "Run" | "Code") || summary.chars().count() <= 180)) =>
        {
            *input = Value::Null
        }
        _ => {}
    }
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

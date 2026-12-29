//! Provider-independent turn summary: recorded edits and completed check results.
use serde_json::Value;

use super::patch::{fragment_patch, scoped_patch};
use super::{entry_outcome, entry_visible, outcome, tool, Entry, EntryKind, Outcome};
use crate::remote::{Line, Speaker, ToolState};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnSummary {
    pub files: Vec<TurnFile>,
    pub checks: Vec<TurnCheck>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnFile {
    pub path: String,
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
    pub patch: String,
}

impl TurnFile {
    fn path_only(path: String) -> Self {
        Self {
            path,
            additions: None,
            deletions: None,
            patch: String::new(),
        }
    }

    fn patched(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            additions: Some(0),
            deletions: Some(0),
            patch: String::new(),
        }
    }

    fn push_line(&mut self, line: &str) {
        self.patch.push_str(line);
        self.patch.push('\n');
    }

    pub fn counts(&self) -> Option<(u64, u64)> {
        self.additions.zip(self.deletions)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnCheck {
    pub name: String,
    pub outcome: Outcome,
}

impl TurnSummary {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.checks.is_empty()
    }

    pub fn additions(&self) -> u64 {
        self.files.iter().filter_map(|file| file.additions).sum()
    }

    pub fn deletions(&self) -> u64 {
        self.files.iter().filter_map(|file| file.deletions).sum()
    }

    pub fn passed(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.outcome == Outcome::Success)
            .count()
    }

    pub fn failed(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| matches!(check.outcome, Outcome::Failure | Outcome::Interrupted))
            .count()
    }

    pub fn neutral(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.outcome == Outcome::Neutral)
            .count()
    }
}

/// Summarizes the turn ending at `position`.
///
/// Only the last visible assistant entry of a turn produces a summary, so a
/// response split into several messages never repeats the same footer. The
/// edit data comes from each tool's recorded patch/change input, never from
/// the live checkout or arbitrary command text.
pub fn turn_summary(entries: &[Entry], position: usize) -> Option<TurnSummary> {
    let assistant = entries.get(position)?;
    if assistant.kind() != EntryKind::Assistant
        || !assistant.complete()
        || !entry_visible(assistant)
    {
        return None;
    }
    let boundary = entries[position + 1..]
        .iter()
        .position(|entry| entry.kind() == EntryKind::User)
        .map_or(entries.len(), |offset| position + 1 + offset);
    if entries[position + 1..boundary]
        .iter()
        .any(|entry| entry.kind() == EntryKind::Assistant && entry_visible(entry))
    {
        return None;
    }
    let start = super::turn_start(entries, position).map_or(0, |index| index + 1);

    let turn = &entries[start..boundary];
    let files = turn_files(turn);
    let mut checks = Vec::new();
    for entry in turn {
        collect_checks(entry, &mut checks);
    }
    let summary = TurnSummary { files, checks };
    (!summary.is_empty()).then_some(summary)
}

/// Completed edits in a single turn, including work before the final reply.
pub fn turn_files(turn: &[Entry]) -> Vec<TurnFile> {
    let mut files = Vec::new();
    for entry in turn {
        collect_edits(entry, &mut files);
    }
    files
}

/// Managed VM tool records retain checkout-relative paths, but not patches.
pub fn managed_turn_files(turn: &[Line]) -> Vec<TurnFile> {
    let mut files = Vec::new();
    for line in turn {
        if line.speaker == Speaker::Tool(ToolState::Complete) && is_edit_name(&line.text) {
            if let Some(path) = &line.tool_detail {
                merge_file(&mut files, TurnFile::path_only(path.clone()));
            }
        }
    }
    files
}

fn is_edit_name(name: &str) -> bool {
    [
        "filechange",
        "file_change",
        "apply_patch",
        "edit",
        "edit_file",
        "multiedit",
        "multi_edit",
        "write",
        "write_file",
        "patch",
        "replace_file_content",
        "multi_replace_file_content",
    ]
    .iter()
    .any(|alias| name.eq_ignore_ascii_case(alias))
}

fn is_edit_entry(entry: &Entry) -> bool {
    entry.kind() == EntryKind::Tool
        && (is_edit_name(&entry.name)
            || ["changes", "files", "edits"]
                .iter()
                .any(|key| entry.metadata.get(key).is_some()))
}

fn collect_edits(entry: &Entry, files: &mut Vec<TurnFile>) {
    if !is_edit_entry(entry) || !entry.complete() {
        return;
    }
    if matches!(
        entry_outcome(entry),
        Outcome::Running | Outcome::Failure | Outcome::Interrupted
    ) {
        return;
    }

    let input = serde_json::from_str(&entry.input).ok();
    let (mut patches, mut paths) = edit_data(entry, input.as_ref());
    if patches.is_empty() && paths.is_empty() {
        let (fallback, patch) = tool::edit_fallback(entry, input);
        paths = fallback;
        if !patch.trim().is_empty() {
            patches.push(patch);
        }
    }
    patches.sort_unstable();
    patches.dedup();
    paths.sort_unstable();
    paths.dedup();

    if patches.is_empty() {
        for path in paths {
            merge_file(files, TurnFile::path_only(path));
        }
        return;
    }
    for patch in patches {
        for file in parse_patch(&patch, paths.first().map(String::as_str)) {
            merge_file(files, file);
        }
    }
}

fn edit_data(entry: &Entry, input: Option<&Value>) -> (Vec<String>, Vec<String>) {
    let mut patches = Vec::new();
    let mut paths = Vec::new();
    if let Some(input) = input {
        gather_edit_value(input, &mut patches, &mut paths);
    } else if looks_like_patch(&entry.input) {
        patches.push(entry.input.clone());
    }
    for key in ["changes", "files", "edits"] {
        if let Some(value) = entry.metadata.get(key) {
            gather_edit_value(value, &mut patches, &mut paths);
        }
    }
    (patches, paths)
}

/// Warnings require a successful write and an explicit path or patch header.
/// A tool's free-form output and generic file metadata can also describe reads.
pub(super) fn written_paths(entry: &Entry) -> Vec<String> {
    if entry.kind() != EntryKind::Tool
        || !is_edit_name(&entry.name)
        || entry_outcome(entry) != Outcome::Success
    {
        return Vec::new();
    }
    let input = serde_json::from_str(&entry.input).ok();
    let (patches, mut paths) = edit_data(entry, input.as_ref());
    if paths.is_empty() {
        for patch in patches {
            paths.extend(parse_patch(&patch, None).into_iter().map(|file| file.path));
        }
    }
    paths
}

fn gather_edit_value(value: &Value, patches: &mut Vec<String>, paths: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            let path = path_value(map);
            if let Some(path) = path {
                paths.push(path.to_owned());
            }
            let patch = ["diff", "patch", "patchText", "patch_text"]
                .iter()
                .find_map(|key| map.get(*key).and_then(Value::as_str));
            let old = map
                .get("oldString")
                .or_else(|| map.get("old_string"))
                .and_then(Value::as_str);
            let new = map
                .get("newString")
                .or_else(|| map.get("new_string"))
                .and_then(Value::as_str);
            if let Some(patch) = patch {
                patches.push(scoped_patch(path, patch));
            } else if old.is_some() || new.is_some() {
                patches.push(scoped_patch(
                    path,
                    &fragment_patch(old.unwrap_or_default(), new.unwrap_or_default()),
                ));
            }
            for key in ["changes", "files", "edits"] {
                if let Some(value) = map.get(key) {
                    gather_edit_value(value, patches, paths);
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                gather_edit_value(value, patches, paths);
            }
        }
        Value::String(text) if looks_like_patch(text) => patches.push(text.clone()),
        _ => {}
    }
}

fn path_value(map: &serde_json::Map<String, Value>) -> Option<&str> {
    ["path", "filePath", "file_path", "filename"]
        .iter()
        .find_map(|key| map.get(*key).and_then(Value::as_str))
        .filter(|path| !path.trim().is_empty())
}

fn looks_like_patch(text: &str) -> bool {
    text.contains("@@ -")
        || text.starts_with("*** Begin Patch")
        || (text.starts_with("--- ") && text.contains("+++ "))
        || text.lines().any(|line| {
            (line.starts_with('+') && !line.starts_with("+++"))
                || (line.starts_with('-') && !line.starts_with("---"))
        })
}

fn merge_file(files: &mut Vec<TurnFile>, file: TurnFile) {
    if file.path.trim().is_empty() {
        return;
    }
    let Some(existing) = files.iter_mut().find(|existing| existing.path == file.path) else {
        files.push(file);
        return;
    };
    existing.additions = merge_count(existing.additions, file.additions);
    existing.deletions = merge_count(existing.deletions, file.deletions);
    if !file.patch.trim().is_empty() {
        if !existing.patch.trim().is_empty() {
            existing.patch.push('\n');
        }
        existing.patch.push_str(&file.patch);
    }
}

fn merge_count(left: Option<u64>, right: Option<u64>) -> Option<u64> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.saturating_add(right)),
        _ => None,
    }
}

fn parse_patch(patch: &str, fallback: Option<&str>) -> Vec<TurnFile> {
    let mut files = Vec::new();
    let mut current: Option<TurnFile> = None;
    let mut hunk = false;
    let mut lines = patch.lines().peekable();

    while let Some(line) = lines.next() {
        if line.starts_with("*** Begin Patch") || line.starts_with("*** End Patch") {
            continue;
        }
        let marker = line
            .strip_prefix("*** Update File: ")
            .or_else(|| line.strip_prefix("*** Add File: "))
            .or_else(|| line.strip_prefix("*** Delete File: "));
        if let Some(path) = marker {
            // Only unified diff headers use the synthetic a/ and b/ prefixes.
            if let Some(file) = current.replace(TurnFile::patched(path.trim())) {
                merge_file(&mut files, file);
            }
            current.as_mut().unwrap().push_line(line);
            hunk = true;
            continue;
        }
        if let Some(old) = line.strip_prefix("--- ") {
            if let Some(header) = lines.next_if(|line| line.starts_with("+++ ")) {
                let old = clean_path(old);
                let new = clean_path(&header[4..]);
                let mut file = TurnFile::patched(if new.is_empty() { old } else { new });
                if !old.is_empty() {
                    file.patch.push_str("--- a/");
                    file.push_line(old);
                }
                file.push_line(header);
                if let Some(previous) = current.replace(file) {
                    merge_file(&mut files, previous);
                }
                hunk = false;
                continue;
            }
        }
        if line.starts_with("diff --git ") {
            continue;
        }
        if current.is_none() {
            let Some(path) = fallback.filter(|path| !path.trim().is_empty()) else {
                continue;
            };
            current = Some(TurnFile::patched(path));
        }
        let file = current.as_mut().unwrap();
        if line.starts_with("@@") {
            hunk = true;
        } else if hunk || file.patch.is_empty() {
            if line.starts_with('+') && !line.starts_with("+++") {
                file.additions = Some(file.additions.unwrap_or_default().saturating_add(1));
            } else if line.starts_with('-') && !line.starts_with("---") {
                file.deletions = Some(file.deletions.unwrap_or_default().saturating_add(1));
            }
        }
        if !line.starts_with("\\ No newline") {
            file.push_line(line);
        }
    }
    if let Some(file) = current {
        merge_file(&mut files, file);
    }
    files
}

fn clean_path(path: &str) -> &str {
    let path = path.split('\t').next().unwrap_or(path).trim();
    let path = path.trim_matches('"');
    let path = path
        .strip_prefix("a/")
        .or_else(|| path.strip_prefix("b/"))
        .unwrap_or(path);
    if path == "/dev/null" {
        ""
    } else {
        path
    }
}

fn collect_checks(entry: &Entry, checks: &mut Vec<TurnCheck>) {
    let mut found = false;
    for key in [
        "checks",
        "check",
        "checkRuns",
        "check_runs",
        "checkRun",
        "check_run",
        "statusChecks",
        "status_checks",
        "statusCheckRollup",
        "status_check_rollup",
    ] {
        if let Some(value) = entry.metadata.get(key) {
            collect_check_value(value, checks);
            found = true;
        }
    }
    if !found && matches!(entry.name.as_str(), "check" | "checkRun" | "check_run") {
        collect_check_value(&entry.metadata, checks);
    }
}

fn collect_check_value(value: &Value, checks: &mut Vec<TurnCheck>) {
    match value {
        Value::Array(values) => {
            for value in values {
                collect_check_value(value, checks);
            }
        }
        Value::Object(map) => {
            if let Some(check) = check_from_value(value) {
                if let Some(existing) = checks
                    .iter_mut()
                    .find(|existing| existing.name == check.name)
                {
                    *existing = check;
                } else {
                    checks.push(check);
                }
            } else {
                for key in ["checks", "checkRuns", "check_runs"] {
                    if let Some(value) = map.get(key) {
                        collect_check_value(value, checks);
                    }
                }
            }
        }
        _ => {}
    }
}

fn check_from_value(value: &Value) -> Option<TurnCheck> {
    let name = ["name", "context", "title", "check_name"]
        .iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .filter(|name| !name.trim().is_empty())?;
    let typename = value
        .get("__typename")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let state = value.get("state").and_then(Value::as_str);
    let status = value
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let conclusion = ["conclusion", "result", "outcome"]
        .iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .filter(|value| !value.trim().is_empty());

    let label = if typename == "StatusContext" || (state.is_some() && conclusion.is_none()) {
        state.filter(|s| final_check_state(s))?
    } else {
        let final_status = final_check_state(status);
        if !status.is_empty()
            && !final_status
            && !["completed", "complete", "finished", "succeeded"]
                .iter()
                .any(|label| status.eq_ignore_ascii_case(label))
        {
            return None;
        }
        conclusion.or(state).or(final_status.then_some(status))?
    };
    let result = outcome(label, true);
    matches!(
        result,
        Outcome::Success | Outcome::Failure | Outcome::Interrupted | Outcome::Neutral
    )
    .then(|| TurnCheck {
        name: name.to_owned(),
        outcome: result,
    })
}

fn final_check_state(state: &str) -> bool {
    [
        "success",
        "failure",
        "failed",
        "error",
        "cancelled",
        "canceled",
        "neutral",
        "skipped",
    ]
    .iter()
    .any(|label| state.eq_ignore_ascii_case(label))
}

#[cfg(test)]
#[path = "turn_summary_tests.rs"]
mod tests;

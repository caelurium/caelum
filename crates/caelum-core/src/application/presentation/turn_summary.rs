//! Provider-independent turn summary: recorded edits and completed check results.
use caelum_protocol::LineChanges;
use serde_json::Value;

use super::{entry_outcome, entry_visible, outcome, Entry, EntryKind, Invocation, Outcome};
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
    fn recorded(path: String) -> Self {
        Self {
            path,
            additions: Some(0),
            deletions: Some(0),
            patch: String::new(),
        }
    }

    fn path_only(path: String) -> Self {
        Self {
            path,
            additions: None,
            deletions: None,
            patch: String::new(),
        }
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
    matches!(
        name.to_ascii_lowercase().as_str(),
        "filechange"
            | "file_change"
            | "apply_patch"
            | "edit"
            | "edit_file"
            | "multiedit"
            | "multi_edit"
            | "write"
            | "write_file"
            | "patch"
            | "replace_file_content"
            | "multi_replace_file_content"
    )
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

    let parsed = serde_json::from_str(&entry.input).ok();
    let (mut patches, mut paths) = edit_data(entry, parsed.as_ref());
    if patches.is_empty() && paths.is_empty() {
        let call = Invocation::with_json(entry, || parsed);
        paths = call.paths();
        let patch = call.patch(None);
        if !patch.trim().is_empty() {
            patches.push(patch);
        }
    }
    patches.sort();
    patches.dedup();
    paths.sort();
    paths.dedup();

    if patches.is_empty() {
        for path in paths {
            merge_file(files, TurnFile::path_only(path));
        }
        return;
    }
    for patch in patches {
        let parsed = parse_patch(&patch, paths.first().map(String::as_str));
        if parsed.is_empty() {
            continue;
        }
        for file in parsed {
            merge_file(files, file);
        }
    }
}

fn edit_data(entry: &Entry, input: Option<&Value>) -> (Vec<String>, Vec<String>) {
    let mut patches = Vec::new();
    let mut paths = Vec::new();
    if let Some(input) = input {
        gather_edit_value(input, None, &mut patches, &mut paths);
    } else if looks_like_patch(&entry.input) {
        patches.push(entry.input.clone());
    }
    for key in ["changes", "files", "edits"] {
        if let Some(value) = entry.metadata.get(key) {
            gather_edit_value(value, None, &mut patches, &mut paths);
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
    let parsed = serde_json::from_str(&entry.input).ok();
    let (patches, mut paths) = edit_data(entry, parsed.as_ref());
    if paths.is_empty() {
        for patch in patches {
            paths.extend(parse_patch(&patch, None).into_iter().map(|file| file.path));
        }
    }
    paths
}

fn gather_edit_value(
    value: &Value,
    parent_path: Option<&str>,
    patches: &mut Vec<String>,
    paths: &mut Vec<String>,
) {
    match value {
        Value::Object(map) => {
            let path = path_value(map);
            if let Some(path) = &path {
                paths.push(path.clone());
            }
            let path = path.as_deref().or(parent_path);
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
                let fragment = fragment_patch(old.unwrap_or_default(), new.unwrap_or_default());
                // These lines are always content, even a leading ---/+++ pair.
                patches.push(match path {
                    Some(path) => format!("--- a/{path}\n+++ b/{path}\n{fragment}"),
                    None => fragment,
                });
            }
            for key in ["changes", "files", "edits"] {
                if let Some(value) = map.get(key) {
                    gather_edit_value(value, path, patches, paths);
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                gather_edit_value(value, parent_path, patches, paths);
            }
        }
        Value::String(text) if looks_like_patch(text) => patches.push(text.clone()),
        _ => {}
    }
}

fn path_value(map: &serde_json::Map<String, Value>) -> Option<String> {
    ["path", "filePath", "file_path", "filename"]
        .iter()
        .find_map(|key| map.get(*key).and_then(Value::as_str))
        .filter(|path| !path.trim().is_empty())
        .map(str::to_owned)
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

pub(super) fn patch_text(input: &Value, mut changes: Option<&mut LineChanges>) -> String {
    if let Some(text) = input
        .as_str()
        .or_else(|| input["patch"].as_str())
        .or_else(|| input["patchText"].as_str())
    {
        if let Some(changes) = changes {
            count_patch(text, changes);
        }
        return text.into();
    }
    if let Some(diff) = input["diff"].as_str().filter(|s| !s.trim().is_empty()) {
        let patch = scoped_patch(input["path"].as_str(), diff);
        if let Some(changes) = changes {
            count_patch(&patch, changes);
        }
        return patch;
    }
    if let Some(old) = input["oldString"].as_str().or(input["old_string"].as_str()) {
        let new = input["newString"]
            .as_str()
            .or(input["new_string"].as_str())
            .unwrap_or_default();
        // An unscoped old/new pair can look exactly like a file header.
        if let Some(changes) = changes {
            changes.deletions += old.lines().count() as u64;
            changes.additions += new.lines().count() as u64;
        }
        return fragment_patch(old, new);
    }
    if let Some(values) = input.as_array().or(input["changes"].as_array()) {
        return values
            .iter()
            .map(|value| patch_text(value, changes.as_deref_mut()))
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
    }
    String::new()
}

fn fragment_patch(old: &str, new: &str) -> String {
    old.lines()
        .map(|line| format!("-{line}\n"))
        .chain(new.lines().map(|line| format!("+{line}\n")))
        .collect()
}

fn scoped_patch(path: Option<&str>, patch: &str) -> String {
    let Some(path) = path.filter(|path| !path.trim().is_empty()) else {
        return patch.to_owned();
    };
    // Inspect the preamble, not the changed text: either can contain `*** `.
    let mut lines = patch
        .lines()
        .take_while(|line| !line.starts_with("@@"))
        .peekable();
    while let Some(line) = lines.next() {
        if line.starts_with("*** ")
            || (line.starts_with("--- ") && lines.peek().is_some_and(|l| l.starts_with("+++ ")))
        {
            return patch.to_owned();
        }
        if line.starts_with(['-', '+']) {
            break;
        }
    }
    format!("--- a/{path}\n+++ b/{path}\n{patch}")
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

enum PatchSection {
    Preamble,
    BetweenHunks,
    Native,
    Body,
    Unified { old: usize, new: usize },
}

impl PatchSection {
    fn hunk(line: &str) -> Option<Self> {
        fn count(range: &str) -> Option<usize> {
            let (start, count) = range.split_once(',').unwrap_or((range, "1"));
            start.parse::<usize>().ok()?;
            count.parse().ok()
        }
        let mut ranges = line.strip_prefix("@@ -")?.split_whitespace();
        let old = count(ranges.next()?)?;
        let new = count(ranges.next()?.strip_prefix('+')?)?;
        (ranges.next()? == "@@").then_some(Self::Unified { old, new })
    }

    fn advance(&mut self, line: &str) {
        if matches!(self, Self::Native) {
            return;
        }
        if line.starts_with("@@") {
            *self = Self::hunk(line).unwrap_or(Self::Body);
        } else if let Self::Unified { old, new } = self {
            // Git's --suppress-blank-empty omits the context prefix on empty lines.
            if line.is_empty() || line.starts_with(['-', ' ']) {
                *old = old.saturating_sub(1);
            }
            if line.is_empty() || line.starts_with(['+', ' ']) {
                *new = new.saturating_sub(1);
            }
        } else if line.starts_with(['-', '+']) {
            *self = Self::Body;
        }
        if matches!(self, Self::Unified { old: 0, new: 0 }) {
            *self = Self::BetweenHunks;
        }
    }
}

enum PatchLine<'a> {
    Native(&'a str),
    Git,
    Header { next: &'a str, between: bool },
    Content,
}

fn patch_lines(patch: &str) -> impl Iterator<Item = (&str, PatchLine<'_>)> {
    let mut section = PatchSection::Preamble;
    let mut lines = patch.lines().peekable();
    std::iter::from_fn(move || {
        let line = lines.next()?;
        let marker = line
            .strip_prefix("*** Update File: ")
            .or_else(|| line.strip_prefix("*** Add File: "))
            .or_else(|| line.strip_prefix("*** Delete File: "));
        if let Some(path) = marker {
            section = PatchSection::Native;
            return Some((line, PatchLine::Native(path.trim())));
        }
        if line.starts_with("diff --git ") {
            section = PatchSection::Preamble;
            return Some((line, PatchLine::Git));
        }
        if matches!(section, PatchSection::Preamble | PatchSection::BetweenHunks)
            && line.starts_with("--- ")
        {
            if let Some(next) = lines.next_if(|next| next.starts_with("+++ ")) {
                let between = matches!(section, PatchSection::BetweenHunks);
                section = PatchSection::Body;
                return Some((line, PatchLine::Header { next, between }));
            }
        }
        section.advance(line);
        Some((line, PatchLine::Content))
    })
}

pub(crate) fn count_patch(patch: &str, total: &mut LineChanges) {
    for (line, kind) in patch_lines(patch) {
        if matches!(kind, PatchLine::Content) {
            if line.starts_with('+') {
                total.additions += 1;
            } else if line.starts_with('-') {
                total.deletions += 1;
            }
        }
    }
}

fn parse_patch(patch: &str, fallback: Option<&str>) -> Vec<TurnFile> {
    let mut files = Vec::new();
    let mut current = None;
    for (line, kind) in patch_lines(patch) {
        match kind {
            PatchLine::Native(path) => {
                flush(&mut files, &mut current);
                current = Some(TurnFile::recorded(path.to_owned()));
            }
            PatchLine::Git => flush(&mut files, &mut current),
            PatchLine::Header { next, between } => {
                if between {
                    flush(&mut files, &mut current);
                }
                let new_path = clean_path(&next[4..]);
                let file = current.get_or_insert_with(|| TurnFile::recorded(String::new()));
                file.path = if new_path.is_empty() {
                    clean_path(&line[4..])
                } else {
                    new_path
                };
                push_line(file, line);
                push_line(file, next);
                continue;
            }
            PatchLine::Content
                if line.starts_with("*** Begin Patch") || line.starts_with("*** End Patch") =>
            {
                continue
            }
            PatchLine::Content => {}
        }
        let file = current
            .get_or_insert_with(|| TurnFile::recorded(fallback.unwrap_or_default().to_owned()));
        if line.starts_with('+') {
            file.additions = Some(file.additions.unwrap_or_default().saturating_add(1));
        } else if line.starts_with('-') {
            file.deletions = Some(file.deletions.unwrap_or_default().saturating_add(1));
        }
        if !line.starts_with("\\ No newline") {
            push_line(file, line);
        }
    }
    flush(&mut files, &mut current);
    files
}

fn clean_path(path: &str) -> String {
    let path = path.split('\t').next().unwrap_or(path).trim();
    let path = path.trim_matches('"');
    let path = path
        .strip_prefix("a/")
        .or_else(|| path.strip_prefix("b/"))
        .unwrap_or(path);
    if path == "/dev/null" {
        String::new()
    } else {
        path.to_owned()
    }
}

fn push_line(file: &mut TurnFile, line: &str) {
    file.patch.push_str(line);
    file.patch.push('\n');
}

fn flush(files: &mut Vec<TurnFile>, current: &mut Option<TurnFile>) {
    if let Some(file) = current.take() {
        if !file.path.trim().is_empty() {
            merge_file(files, file);
        }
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
        .filter(|name| !name.trim().is_empty())?
        .to_owned();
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
        let state = state?;
        if final_check_state(state) {
            state
        } else {
            return None;
        }
    } else {
        let completed = status.is_empty()
            || matches!(
                status.to_ascii_lowercase().as_str(),
                "completed"
                    | "complete"
                    | "finished"
                    | "success"
                    | "succeeded"
                    | "failure"
                    | "failed"
                    | "error"
                    | "cancelled"
                    | "canceled"
                    | "neutral"
                    | "skipped"
            );
        if !completed {
            return None;
        }
        conclusion
            .or(state)
            .or_else(|| final_check_state(status).then_some(status))?
    };
    let result = outcome(label, true);
    matches!(
        result,
        Outcome::Success | Outcome::Failure | Outcome::Interrupted | Outcome::Neutral
    )
    .then_some(TurnCheck {
        name,
        outcome: result,
    })
}

fn final_check_state(state: &str) -> bool {
    matches!(
        state.to_ascii_lowercase().as_str(),
        "success"
            | "failure"
            | "failed"
            | "error"
            | "cancelled"
            | "canceled"
            | "neutral"
            | "skipped"
    )
}

#[cfg(test)]
#[path = "turn_summary_tests.rs"]
mod tests;

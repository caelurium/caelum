//! Renderer-independent labels, outcomes and summaries for both live and restored work.
use super::{Entry, EntryKind};
use caelum_protocol::{GitHubPullRequestDetails, GitHubStatusCheck};
use serde_json::Value;

mod activity;
#[cfg(test)]
mod codex_tests;
mod entry;
mod excerpt;
mod overlap;
mod progress;
#[cfg(test)]
mod progress_tests;
mod tool_hint;
mod turn_context;
mod turn_summary;

pub use activity::{activity, Activity, ActivityKind};
pub use entry::{entry_duration, entry_outcome};
pub(in crate::application) use excerpt::message_head;
pub use excerpt::{excerpt, latest_assistant_message, latest_message};
pub use overlap::{EditOverlap, EditOverlaps};
pub use progress::TurnPreview;
pub use tool_hint::{command_action, running_step, tool_action};
pub(crate) use tool_hint::{tool_detail, tool_diagnostic};
pub use turn_context::{completed_at, relative, steering, turn_prompt, turn_start};
pub use turn_summary::{
    managed_turn_files, turn_files, turn_summary, TurnCheck, TurnFile, TurnSummary,
};

#[derive(Clone, Debug)]
pub struct Media {
    pub name: String,
    pub source: String,
}

fn markdown_images() -> &'static regex::Regex {
    static REGEX: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    REGEX.get_or_init(|| regex::Regex::new(r"!\[([^\]]*)\]\(([^\s)]+)\)").expect("image regex"))
}

pub fn visible_text(text: &str) -> String {
    markdown_parts(text, false).0
}

pub fn markdown_media(text: &str) -> Vec<Media> {
    markdown_parts(text, true).1
}

/// The same presentation is used for transcript, navigation, selection and copying.
/// Provider records remain intact; incomplete markup is withheld until it is unambiguous.
pub fn entry_text(entry: &Entry) -> String {
    let text = if entry.kind() == EntryKind::User {
        super::split_context(&entry.text).0
    } else {
        &entry.text
    };
    markdown_parts(text, !entry.complete()).0
}

pub fn entry_visible(entry: &Entry) -> bool {
    matches!(entry.kind(), EntryKind::Tool | EntryKind::Compaction)
        || (entry.kind() == EntryKind::Reasoning && !entry.complete())
        || (!entry.text.contains("<system-reminder>")
            && !entry.text.contains("![")
            && (entry.complete() || !entry.text.contains('<'))
            && (entry.kind() != EntryKind::User || !entry.text.contains("\n\n<caelum-"))
            && !entry.text.trim().is_empty())
        || !entry_text(entry).trim().is_empty()
        || !entry.media.is_empty()
        || (entry.kind() == EntryKind::User && !super::split_context(&entry.text).1.is_empty())
}

pub fn entry_visible_in_mode(entry: &Entry, peaceful: bool) -> bool {
    if peaceful
        && matches!(entry.kind(), EntryKind::Tool | EntryKind::Reasoning)
        && !matches!(
            entry_outcome(entry),
            Outcome::Failure | Outcome::Interrupted
        )
    {
        return false;
    }
    entry_visible(entry)
}

/// Byte ranges on the original text, including case-folded Unicode matches.
pub fn search_ranges(text: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    search_pattern(query)
        .map(|re| re.find_iter(text).map(|m| m.range()).collect())
        .unwrap_or_default()
}

/// Compile a literal, case-insensitive query once for filtering and highlighting a list.
pub fn search_pattern(query: &str) -> Option<regex::Regex> {
    if query.trim().is_empty() {
        return None;
    }
    regex::RegexBuilder::new(&regex::escape(query))
        .case_insensitive(true)
        .build()
        .ok()
}

fn markdown_parts(text: &str, streaming: bool) -> (String, Vec<Media>) {
    let has_streaming_prefix = streaming
        && text
            .rsplit('\n')
            .next()
            .and_then(|tail| tail.rfind('<').map(|pos| &tail[pos..]))
            .is_some_and(|suffix| !suffix.is_empty() && "<system-reminder>".starts_with(suffix));
    if !has_streaming_prefix && !text.contains("<system-reminder>") && !text.contains("![") {
        return (text.to_owned(), Vec::new());
    }
    let mut fence: Option<(char, usize)> = None;
    let mut reminder = false;
    let mut output = String::with_capacity(text.len());
    let mut media = Vec::new();
    for line in text.split_inclusive('\n') {
        if !reminder && (line.starts_with("    ") || line.starts_with('\t')) {
            output.push_str(line);
            continue;
        }
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'));
        let length = marker.map_or(0, |c| trimmed.chars().take_while(|v| *v == c).count());
        if !reminder && length >= 3 {
            if let Some((c, n)) = fence {
                if marker == Some(c) && length >= n && trimmed[length..].trim().is_empty() {
                    fence = None;
                }
            } else {
                fence = marker.map(|c| (c, length));
            }
            output.push_str(line);
            continue;
        }
        if fence.is_some() {
            output.push_str(line);
            continue;
        }
        let mut rest = line;
        while !rest.is_empty() {
            if reminder {
                if let Some(end) = rest.find("</system-reminder>") {
                    rest = &rest[end + 18..];
                    reminder = false;
                } else {
                    break;
                }
                continue;
            }
            if rest.starts_with("<system-reminder>") {
                reminder = true;
                rest = &rest[17..];
                continue;
            }
            if streaming && !line.ends_with('\n') && "<system-reminder>".starts_with(rest) {
                break;
            }
            if rest.starts_with('`') {
                let n = rest.bytes().take_while(|b| *b == b'`').count();
                if let Some(end) = rest[n..].find(&rest[..n]) {
                    output.push_str(&rest[..end + 2 * n]);
                    rest = &rest[end + 2 * n..];
                    continue;
                }
            }
            if let Some(m) = rest
                .starts_with("![")
                .then(|| markdown_images().captures(rest))
                .flatten()
                .filter(|m| m.get(0).is_some_and(|m| m.start() == 0))
            {
                output.push_str(&m[1]);
                media.push(Media {
                    name: m[1].into(),
                    source: m[2].trim_matches(['<', '>']).into(),
                });
                rest = &rest[m.get(0).unwrap().end()..];
                continue;
            }
            let c = rest.chars().next().unwrap();
            let next = rest[c.len_utf8()..]
                .find(['<', '`', '!'])
                .map_or(rest.len(), |offset| c.len_utf8() + offset);
            output.push_str(&rest[..next]);
            rest = &rest[next..];
        }
    }
    (output, media)
}

pub fn media(value: &Value) -> Vec<Media> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| {
            let mime = part["mime"]
                .as_str()
                .or(part["mimeType"].as_str())
                .unwrap_or_default();
            if !mime.starts_with("image/")
                && !part["uri"]
                    .as_str()
                    .is_some_and(|uri| uri.starts_with("data:image/"))
                && !matches!(
                    part["type"].as_str(),
                    Some("image" | "localImage" | "input_image")
                )
            {
                return None;
            }
            let source = part["uri"]
                .as_str()
                .or(part["url"].as_str())
                .or(part["path"].as_str())
                .map(str::to_owned)
                .or_else(|| {
                    part["hash"]
                        .as_str()
                        .map(|hash| format!("opencode-media:{hash}"))
                })
                .or_else(|| {
                    part["data"]
                        .as_str()
                        .map(|data| format!("data:{mime};base64,{data}"))
                })?;
            Some(Media {
                source,
                name: part["name"].as_str().unwrap_or("Image").into(),
            })
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Running,
    Success,
    Failure,
    Interrupted,
    Neutral,
    Unknown,
}

pub fn outcome(status: &str, complete: bool) -> Outcome {
    match status.to_ascii_lowercase().as_str() {
        "success" | "succeeded" | "completed" => {
            if complete {
                Outcome::Success
            } else {
                Outcome::Running
            }
        }
        s if s.contains("fail")
            || matches!(
                s,
                "error" | "timed_out" | "action_required" | "startup_failure"
            ) =>
        {
            Outcome::Failure
        }
        "cancelled" | "canceled" | "interrupted" => Outcome::Interrupted,
        "neutral" | "skipped" => Outcome::Neutral,
        "running" | "inprogress" | "in_progress" | "queued" | "pending" | "requested"
        | "waiting" => Outcome::Running,
        _ if !complete => Outcome::Running,
        _ => Outcome::Unknown,
    }
}

pub fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!("{}h {}m", seconds / 3600, seconds % 3600 / 60)
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{:.1}s", ms as f64 / 1000.0)
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub struct Tool {
    pub name: String,
    pub summary: String,
    /// Full, sanitized command when the heading only shows a short invocation.
    pub command: Option<String>,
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

pub(super) fn tool_label(entry: &Entry) -> &str {
    match entry.kind() {
        EntryKind::Reasoning => {
            if entry.complete() {
                "Thought"
            } else {
                "Thinking"
            }
        }
        EntryKind::Compaction => "Context compaction",
        _ => match entry.name.as_str() {
            "commandExecution" => command_action(entry).unwrap_or("Run"),
            "shell" | "bash" | "exec_command" | "Background shell" => "Run",
            "execute" => "Code",
            "fileChange" | "apply_patch" | "edit" | "patch" | "write" => "Patch",
            "read" | "read_file" | "imageView" => "Read",
            "grep" | "glob" | "search" | "webSearch" | "websearch" => "Search",
            "mcpToolCall" => "MCP",
            "plan" => "Plan",
            "" => "Tool",
            other => other,
        },
    }
}

impl Tool {
    pub fn from_entry(entry: &Entry, now: u64) -> Self {
        let name = tool_label(entry).to_owned();
        let action = entry.name == "commandExecution" && name != "Run";
        let mut input = if action {
            Value::Null
        } else {
            tool_hint::input(entry).unwrap_or_else(|| Value::String(entry.input.clone()))
        };
        if name == "Run" {
            match &mut input {
                Value::Object(fields) => {
                    fields.remove("id");
                }
                Value::String(text) => *text = hide_shell_ids(text),
                _ => {}
            }
        }
        let mut paths = Vec::new();
        if action && name == "Read" {
            collect_paths(&entry.metadata["commandActions"], &mut paths);
        } else if entry.name == "imageView" && !entry.input.is_empty() {
            paths.push(entry.input.clone());
        } else {
            collect_paths(&input, &mut paths);
        }
        paths.sort();
        paths.dedup();
        let mut details = Vec::new();
        if let Some(cwd) = input["cwd"]
            .as_str()
            .or(entry.metadata["cwd"].as_str())
            .or(input["workdir"].as_str())
        {
            details.push(cwd.into());
        }
        if entry.background() || input["background"] == true || entry.metadata["background"] == true
        {
            details.push("Background".into());
        }
        if let Some(signal) = entry.metadata["signal"].as_str() {
            details.push(signal.into());
        }
        let elapsed = entry_duration(entry).or_else(|| {
            entry
                .started_at
                .filter(|_| !entry.complete())
                .map(|start| now.saturating_sub(start))
        });
        let timing = elapsed.map(duration).unwrap_or_default();
        let patch = if name == "Patch" {
            patch_text(&input)
        } else {
            String::new()
        };
        if name == "Read" {
            for (key, label) in [("offset", "From"), ("limit", "Limit")] {
                if let Some(n) = input[key].as_u64() {
                    details.push(format!("{label} {n}"));
                }
            }
        }
        let (summary, command) = if action {
            tool_hint::action_heading(entry)
        } else {
            let summary = tool_hint::summary(entry, &input, &paths);
            if matches!(name.as_str(), "Read" | "Run" | "Code" | "Patch") {
                trim_tool_input(&mut input, &name, &patch, &summary);
            }
            tool_hint::heading(&name, summary)
        };
        let input = match input {
            Value::Null => String::new(),
            Value::String(text) => text,
            value => serde_json::to_string_pretty(&value).unwrap_or_default(),
        };
        let state = entry_outcome(entry);
        let visible = |text: &str| {
            if state == Outcome::Failure && tool_diagnostic(text) {
                String::new()
            } else if name == "Run" {
                hide_shell_ids(text)
            } else {
                text.to_owned()
            }
        };
        let output = visible(&entry.output);
        let error = visible(&entry.error);
        Self {
            name,
            summary,
            command,
            failed_exit: entry::failed_exit(entry),
            paths,
            patch,
            input,
            output,
            error,
            outcome: state,
            details,
            timing,
        }
    }
}

fn hide_shell_ids(text: &str) -> String {
    static SHELL_ID: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    SHELL_ID
        .get_or_init(|| {
            regex::Regex::new(r#"(?i)(<shell\b[^>]*?)\s+id\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)"#)
                .expect("shell ID regex")
        })
        .replace_all(text, "$1")
        .into_owned()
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

fn patch_text(input: &Value) -> String {
    if let Some(text) = input.as_str() {
        return text.into();
    }
    for key in ["patch", "patchText"] {
        if let Some(text) = input[key].as_str() {
            return text.into();
        }
    }
    if let Some(diff) = input["diff"].as_str().filter(|s| !s.trim().is_empty()) {
        return turn_summary::scoped_patch(input["path"].as_str(), diff);
    }
    if let Some(old) = input["oldString"].as_str().or(input["old_string"].as_str()) {
        let new = input["newString"]
            .as_str()
            .or(input["new_string"].as_str())
            .unwrap_or_default();
        return old
            .lines()
            .map(|l| format!("-{l}\n"))
            .chain(new.lines().map(|l| format!("+{l}\n")))
            .collect();
    }
    if let Some(values) = input.as_array().or(input["changes"].as_array()) {
        return values
            .iter()
            .map(patch_text)
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
    }
    String::new()
}

pub struct Check<'a> {
    pub name: &'a str,
    pub label: &'a str,
    pub url: Option<&'a str>,
    pub outcome: Outcome,
    pub timing: String,
}
impl<'a> Check<'a> {
    pub fn new(check: &'a GitHubStatusCheck, now: u64) -> Self {
        let (name, label, outcome) = check_result(check);
        let (url, timing) = match check {
            GitHubStatusCheck::CheckRun {
                details_url,
                started_at,
                completed_at,
                ..
            } => {
                let start = started_at.as_deref().and_then(timestamp);
                let end = completed_at
                    .as_deref()
                    .and_then(timestamp)
                    .or((outcome == Outcome::Running).then_some(now));
                let elapsed = start
                    .zip(end)
                    .and_then(|(start, end)| end.checked_sub(start));
                (details_url, elapsed.map(duration))
            }
            GitHubStatusCheck::StatusContext { target_url, .. } => (target_url, None),
        };
        Self {
            name,
            label,
            url: url.as_deref(),
            outcome,
            timing: timing.unwrap_or_else(|| "—".into()),
        }
    }
}

// Collapsed summaries don't need to parse or format every job's timestamps.
fn check_result(check: &GitHubStatusCheck) -> (&str, &str, Outcome) {
    match check {
        GitHubStatusCheck::CheckRun {
            name,
            status,
            conclusion,
            ..
        } => {
            let label = conclusion
                .as_deref()
                .filter(|c| !c.is_empty())
                .unwrap_or(status);
            let result = if label.eq_ignore_ascii_case("completed") {
                Outcome::Unknown
            } else {
                outcome(label, status.eq_ignore_ascii_case("completed"))
            };
            (name, label, result)
        }
        GitHubStatusCheck::StatusContext { context, state, .. } => {
            (context, state, outcome(state, true))
        }
    }
}

pub struct CheckSummary<'a> {
    pub finished: usize,
    pub failed: usize,
    pub title: &'static str,
    pub detail: String,
    pub outcome: Outcome,
    pub first_failure: Option<&'a str>,
}

impl<'a> CheckSummary<'a> {
    pub fn new(checks: Option<&'a [GitHubStatusCheck]>) -> Self {
        let Some(checks) = checks else {
            return Self {
                title: "Waiting for checks",
                finished: 0,
                failed: 0,
                detail: "GitHub hasn't reported check results yet.".into(),
                outcome: Outcome::Running,
                first_failure: None,
            };
        };
        let (mut passed, mut failed, mut running) = (0, 0, 0);
        let (mut cancelled, mut skipped, mut neutral, mut unknown) = (0, 0, 0, 0);
        let mut first_failure = None;
        for (name, label, result) in checks.iter().map(check_result) {
            match result {
                Outcome::Success => passed += 1,
                Outcome::Failure => {
                    first_failure.get_or_insert(name);
                    failed += 1;
                }
                Outcome::Interrupted => cancelled += 1,
                Outcome::Running => running += 1,
                Outcome::Neutral if label.eq_ignore_ascii_case("neutral") => neutral += 1,
                Outcome::Neutral => skipped += 1,
                Outcome::Unknown => unknown += 1,
            }
        }
        let mut results = [
            (failed, "failed", Outcome::Failure),
            (running, "running", Outcome::Running),
            (cancelled, "cancelled", Outcome::Interrupted),
            (unknown, "unknown", Outcome::Unknown),
            (skipped, "skipped", Outcome::Neutral),
            (neutral, "neutral", Outcome::Neutral),
            (passed, "passed", Outcome::Success),
        ]
        .into_iter()
        .filter(|(n, _, _)| *n > 0)
        .peekable();
        let Some(&(_, _, outcome)) = results.peek() else {
            return Self {
                title: "No checks reported",
                finished: 0,
                failed: 0,
                detail: "This repository hasn't reported any checks.".into(),
                outcome: Outcome::Neutral,
                first_failure: None,
            };
        };
        Self {
            title: "Checks",
            finished: passed + failed + cancelled + skipped + neutral,
            failed,
            detail: results
                .map(|(n, label, _)| format!("{n} {label}"))
                .collect::<Vec<_>>()
                .join(" · "),
            outcome,
            first_failure,
        }
    }
}

pub struct MergeReadiness {
    pub title: &'static str,
    pub detail: &'static str,
    pub outcome: Outcome,
    pub can_merge: bool,
    pub behind: bool,
}

impl MergeReadiness {
    pub fn new(details: &GitHubPullRequestDetails) -> Self {
        let (title, detail, outcome, can_merge) = if details.state == "MERGED" {
            (
                "Pull request merged",
                "The changes have been merged into the base branch.",
                Outcome::Success,
                false,
            )
        } else if details.state == "CLOSED" {
            (
                "Pull request closed",
                "This pull request is no longer open for merging.",
                Outcome::Neutral,
                false,
            )
        } else if details.pull_request.is_draft {
            (
                "This pull request is a draft",
                "Mark it ready for review on GitHub to enable merging.",
                Outcome::Neutral,
                false,
            )
        } else if details.mergeable == "CONFLICTING" || details.merge_state_status == "DIRTY" {
            (
                "Merge conflicts",
                "Resolve the conflicts before merging into the base branch.",
                Outcome::Failure,
                false,
            )
        } else if details.mergeable != "MERGEABLE" {
            (
                "Checking mergeability",
                "GitHub is calculating whether this branch can be merged.",
                Outcome::Running,
                false,
            )
        } else {
            match details.merge_state_status.as_str() {
                "CLEAN" | "HAS_HOOKS" => (
                    "Ready to merge",
                    "This branch can be merged automatically.",
                    Outcome::Success,
                    true,
                ),
                "BEHIND" => (
                    "Branch out of date",
                    "Update it with the latest changes from the base branch.",
                    Outcome::Interrupted,
                    true,
                ),
                "BLOCKED" => (
                    "Merge blocked",
                    "Required reviews or repository rules are not yet satisfied.",
                    Outcome::Interrupted,
                    false,
                ),
                "UNSTABLE" => (
                    "Merge available",
                    "Review the check results before merging this branch.",
                    Outcome::Interrupted,
                    true,
                ),
                _ => (
                    "Checking mergeability",
                    "GitHub hasn't reported a merge decision yet.",
                    Outcome::Running,
                    false,
                ),
            }
        };
        Self {
            title,
            detail,
            outcome,
            can_merge: can_merge && details.state == "OPEN",
            behind: details.state == "OPEN" && details.merge_state_status == "BEHIND",
        }
    }
}

/// RFC 3339 service timestamp, in milliseconds on the application clock.
pub fn timestamp(value: &str) -> Option<u64> {
    let at =
        time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339).ok()?;
    u64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaceful_mode_hides_tools_and_reasoning_but_keeps_conversation() {
        let user = Entry::new("u".into(), EntryKind::User, "Hello".into(), true);
        let assistant = Entry::new("a".into(), EntryKind::Assistant, "Result".into(), true);
        let tool = Entry::new("t".into(), EntryKind::Tool, "cargo test".into(), true);
        let reasoning = Entry::new("r".into(), EntryKind::Reasoning, "Thinking".into(), true);
        let compaction = Entry::new("c".into(), EntryKind::Compaction, String::new(), true);
        let status = Entry::new("s".into(), EntryKind::Status, "Connected".into(), true);

        for entry in [&user, &assistant, &tool, &reasoning, &compaction, &status] {
            assert!(entry_visible_in_mode(entry, false));
        }

        assert!(entry_visible_in_mode(&user, true));
        assert!(entry_visible_in_mode(&assistant, true));
        assert!(!entry_visible_in_mode(&tool, true));
        assert!(!entry_visible_in_mode(&reasoning, true));
        assert!(entry_visible_in_mode(&compaction, true));
        assert!(entry_visible_in_mode(&status, true));
    }

    #[test]
    fn completion_time_requires_a_recorded_end_not_a_synthetic_now() {
        let mut entry = Entry::new("a".into(), EntryKind::Assistant, "Done".into(), true);
        entry.started_at = Some(1_000);
        assert_eq!(completed_at(&entry), None);
        entry.metadata = serde_json::json!({"ended": 12_000});
        assert_eq!(completed_at(&entry), Some(12_000));
        entry.metadata = serde_json::json!({"outputEndedAt": 15_000});
        assert_eq!(completed_at(&entry), Some(15_000));
        entry.metadata = serde_json::json!({"ended": 0});
        assert_eq!(completed_at(&entry), None);
    }

    #[test]
    fn relative_time_stays_quiet_and_never_reports_a_future_clock() {
        assert_eq!(relative(10_000, 9_000), "now");
        assert_eq!(relative(0, 30_000), "now");
        assert_eq!(relative(0, 120_000), "2m ago");
        assert_eq!(relative(0, 7_200_000), "2h ago");
        assert_eq!(relative(0, 172_800_000), "2d ago");
        assert_eq!(relative(0, 1_209_600_000), "2w ago");
    }

    #[test]
    fn steering_requires_matching_recorded_turn_windows() {
        let mut first = Entry::new("first".into(), EntryKind::Assistant, "Work".into(), true);
        first.metadata = serde_json::json!({"outputStartedAt": 1_000, "outputEndedAt": 119_000});
        let mut answer = Entry::new("answer".into(), EntryKind::Assistant, "Done".into(), true);
        answer.metadata = serde_json::json!({"outputStartedAt": 1_000, "outputEndedAt": 130_000});
        let mut follow_up = Entry::new("steer".into(), EntryKind::User, "Also lint".into(), true);
        follow_up.started_at = Some(119_500);
        let entries = vec![
            Entry::new("u1".into(), EntryKind::User, "Build".into(), true),
            first.clone(),
            follow_up.clone(),
            answer,
        ];
        assert!(steering(&entries, 2));
        assert_eq!(turn_start(&entries, 3), Some(0));

        // A normal next turn starts after the previous response window closed.
        follow_up.started_at = Some(140_000);
        let mut next = Entry::new("next".into(), EntryKind::Assistant, "Next".into(), true);
        next.metadata = serde_json::json!({"outputStartedAt": 140_000, "outputEndedAt": 160_000});
        let entries = vec![
            Entry::new("u1".into(), EntryKind::User, "Build".into(), true),
            first,
            follow_up,
            next,
        ];
        assert!(!steering(&entries, 2));
        assert_eq!(turn_start(&entries, 3), Some(2));

        // Old histories without the repeated timing stay unlabelled.
        let mut old = Entry::new("old".into(), EntryKind::User, "Next".into(), true);
        old.started_at = Some(140_000);
        let entries = vec![
            Entry::new("u1".into(), EntryKind::User, "Build".into(), true),
            Entry::new("a2".into(), EntryKind::Assistant, "Done".into(), true),
            old,
        ];
        assert!(!steering(&entries, 2));
    }

    #[test]
    fn peaceful_mode_keeps_failed_exit_only_and_interrupted_tools_visible() {
        let mut exit_only = Entry::new("exit".into(), EntryKind::Tool, String::new(), true);
        exit_only.name = "bash".into();
        exit_only.metadata = serde_json::json!({"exit": 1});
        assert_eq!(entry_outcome(&exit_only), Outcome::Failure);
        assert!(entry_visible_in_mode(&exit_only, false));
        assert!(entry_visible_in_mode(&exit_only, true));

        let mut failed_reasoning =
            Entry::new("think".into(), EntryKind::Reasoning, "Check".into(), true);
        failed_reasoning.error = "The provider stopped mid-thought".into();
        assert!(entry_visible_in_mode(&failed_reasoning, true));

        let mut conversation = crate::application::Conversation::default();
        conversation.history(
            crate::application::Provider::Codex,
            &[serde_json::json!({"status":"completed","items":[
                {"id":"run","type":"commandExecution","command":"cargo test","status":"cancelled"}
            ]})],
            false,
        );
        let interrupted = conversation
            .entries
            .iter()
            .find(|entry| entry.kind() == EntryKind::Tool)
            .unwrap();
        assert_eq!(entry_outcome(interrupted), Outcome::Interrupted);
        assert!(entry_visible_in_mode(interrupted, true));
    }
}

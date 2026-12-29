use serde_json::Value;
use std::borrow::Cow;

use super::{markdown::entry_body, tool::hide_shell_ids, Entry, EntryKind};

pub fn is_web_fetch(name: &str) -> bool {
    [
        "fetch",
        "webfetch",
        "web_fetch",
        "web-fetch",
        "fetch_url",
        "fetch-url",
        "fetchurl",
        "read_url",
        "read_url_content",
        "readurl",
        "readurlcontent",
    ]
    .iter()
    .any(|alias| name.eq_ignore_ascii_case(alias))
}

/// The original target belongs in the open disclosure, not the saved activity hint.
pub struct Fetch {
    pub url: String,
    pub markdown: bool,
}

impl Fetch {
    pub(crate) fn from_input(input: &Value) -> Option<Self> {
        Some(Self {
            url: fetch_url(input)?.to_owned(),
            markdown: input["format"]
                .as_str()
                .is_some_and(|format| format.eq_ignore_ascii_case("markdown")),
        })
    }
}

fn is_http_url(url: &str) -> bool {
    url.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
    })
}

pub(crate) fn fetch_url(input: &Value) -> Option<&str> {
    ["url", "uri", "href", "Url", "URL"]
        .into_iter()
        .filter_map(|key| input[key].as_str())
        .map(str::trim)
        .find(|url| !url.is_empty())
        // Codex can supply a bare URL. Don't expose partial streaming JSON as a target.
        .or_else(|| input.as_str().map(str::trim).filter(|url| is_http_url(url)))
}

fn fetch_target(input: &Value) -> Option<String> {
    let url = fetch_url(input)?;
    // These hints also appear in saved VM transcripts. Keep credentials, query
    // parameters and fragments out of them, without re-encoding the path.
    let url = url.split(['?', '#']).next()?;
    let target = url
        .split_once("://")
        .filter(|(scheme, _)| !scheme.contains('/'))
        .map_or(url, |(_, rest)| rest)
        .trim_matches('/');
    let authority = target.split('/').next()?;
    let start = authority.rfind('@').map_or(0, |at| at + 1);
    let target = &target[start..];
    if authority.len() == start || target.chars().any(char::is_control) {
        return None;
    }
    Some(match target.char_indices().nth(80) {
        Some((end, _)) => format!("{}…", &target[..end]),
        None => target.to_owned(),
    })
}

/// Only treat a whole invocation as exploration when every action is known.
/// In particular, a read followed by an unknown command is still a Run.
pub fn command_action(entry: &Entry) -> Option<&'static str> {
    if entry.name != "commandExecution" {
        return None;
    }
    let actions = entry.metadata["commandActions"].as_array()?;
    let mut label = "Read";
    for action in actions {
        match action["type"].as_str()? {
            "read" => {}
            "search" | "listFiles" => label = "Search",
            _ => return None,
        }
    }
    (!actions.is_empty()).then_some(label)
}

pub(super) fn literal_input(entry: &Entry) -> bool {
    // Don't interpret a numeric query or an MCP argument named "command"
    // as a different kind of invocation.
    matches!(
        entry.name.as_str(),
        "commandExecution" | "mcpToolCall" | "webSearch" | "imageView"
    ) || (is_web_fetch(&entry.name) && is_http_url(entry.input.trim()))
}

pub(super) fn preview_input(entry: &Entry) -> Option<Value> {
    if entry.input.len() > 8192 || matches!(entry.name.as_str(), "commandExecution" | "mcpToolCall")
    {
        None
    } else if literal_input(entry) {
        Some(Value::String(entry.input.clone()))
    } else {
        serde_json::from_str(&entry.input).ok()
    }
}

fn mcp_target(entry: &Entry) -> String {
    let field = |key: &str| entry.metadata[key].as_str().unwrap_or_default().trim();
    match (field("server"), field("tool")) {
        ("", name) | (name, "") => name.into(),
        (server, tool) => format!("{server}/{tool}"),
    }
}

fn action_targets(entry: &Entry, root: Option<&str>) -> String {
    let targets = entry.metadata["commandActions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|action| {
            let field = |key: &str| action[key].as_str().filter(|s| !s.trim().is_empty());
            if action["type"] == "search" {
                if let Some(query) = field("query") {
                    return Some(query);
                }
            }
            let path = field("path").or_else(|| field("name")).unwrap_or(".");
            match root {
                Some(root) => relative_path(path, Some(root)),
                None => relative_path(path, entry.metadata["cwd"].as_str()).or(Some(path)),
            }
        })
        .enumerate()
        .flat_map(|(i, target)| {
            let separator = if i == 0 { "" } else { ", " };
            separator.chars().chain(target.chars())
        });
    super::excerpt::snippet(targets, 64)
}

pub(super) fn heading(entry: &Entry, name: &str, summary: String) -> (String, Option<String>) {
    if matches!(name, "Run" | "Code") {
        return command_heading(name, summary);
    }
    let command = (entry.name == "commandExecution" && !entry.input.is_empty()).then(|| {
        let inner = shell_body(&entry.input).unwrap_or(Cow::Borrowed(&entry.input));
        match hide_shell_ids(&inner) {
            Cow::Owned(clean) => clean,
            Cow::Borrowed(_) => inner.into_owned(),
        }
    });
    (summary, command)
}

/// Keep the full text of clipped descriptions in the residual input. Commands
/// have their own disclosure, and action targets are already bounded excerpts.
pub(super) fn summary(
    entry: &Entry,
    name: &str,
    input: &Value,
    paths: &[String],
) -> (String, bool) {
    if entry.name == "commandExecution" && name != "Run" {
        return (action_targets(entry, None), false);
    }
    let text = summary_text(entry, input, paths);
    if !matches!(name, "Run" | "Code") {
        if let Some((end, _)) = text.char_indices().nth(180) {
            return (text[..end].to_owned(), true);
        }
    }
    (text.into_owned(), false)
}

fn summary_text<'a>(entry: &Entry, input: &'a Value, paths: &[String]) -> Cow<'a, str> {
    if matches!(entry.kind(), EntryKind::Reasoning | EntryKind::Compaction) || entry.name == "plan"
    {
        let body = entry_body(entry);
        let heading = body
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or_default()
            .trim_start_matches('#')
            .trim()
            .trim_matches('*');
        return Cow::Owned(heading.into());
    }
    if entry.name == "mcpToolCall" {
        return Cow::Owned(mcp_target(entry));
    }
    if is_web_fetch(&entry.name) {
        return Cow::Owned(fetch_target(input).unwrap_or_default());
    }
    invocation(&entry.name, input)
        .or_else(|| {
            [
                "description",
                "path",
                "filePath",
                "file_path",
                "pattern",
                "query",
            ]
            .iter()
            .find_map(|key| input[*key].as_str())
        })
        .or_else(|| input.as_str())
        .map(Cow::Borrowed)
        .unwrap_or_else(|| Cow::Owned(paths.join(", ")))
}

pub(super) fn details(entry: &Entry, name: &str, input: &Value) -> Vec<String> {
    let mut details = Vec::new();
    if let Some(cwd) = input["cwd"]
        .as_str()
        .or(entry.metadata["cwd"].as_str())
        .or(input["workdir"].as_str())
    {
        details.push(cwd.into());
    }
    if entry.background() || input["background"] == true || entry.metadata["background"] == true {
        details.push("Background".into());
    }
    if let Some(signal) = entry.metadata["signal"].as_str() {
        details.push(signal.into());
    }
    if name == "Read" {
        for (key, label) in [("offset", "From"), ("limit", "Limit")] {
            if let Some(n) = input[key].as_u64() {
                details.push(format!("{label} {n}"));
            }
        }
    }
    if name == "Fetch" {
        if let Some(code) = ["statusCode", "httpStatus", "status"]
            .iter()
            .find_map(|key| entry.metadata[*key].as_u64())
            .filter(|code| (100..600).contains(code))
        {
            details.push(format!("HTTP {code}"));
        }
    }
    details
}

fn invocation<'a>(name: &str, input: &'a Value) -> Option<&'a str> {
    input["command"]
        .as_str()
        .or_else(|| input["cmd"].as_str())
        .or_else(|| match name {
            "execute" => input["code"].as_str(),
            _ => None,
        })
}

fn script_argument(command: &str) -> Option<&str> {
    let (shell, rest) = command.trim_start().split_once(char::is_whitespace)?;
    if !matches!(shell.rsplit('/').next()?, "sh" | "bash" | "zsh") {
        return None;
    }
    let (flag, body) = rest.trim_start().split_once(char::is_whitespace)?;
    let body = body.trim();
    (matches!(flag, "-c" | "-lc") && !body.is_empty()).then_some(body)
}

/// Codex sends both shell-quoted command strings and joined argv. Only
/// decode the outer script argument; quoting inside the script is meaningful.
fn shell_body(command: &str) -> Option<Cow<'_, str>> {
    let body = script_argument(command)?;
    if body.starts_with(['\'', '"']) {
        let mut args = shell_words::split(body).ok()?;
        if args.len() != 1 {
            return None;
        }
        return args.pop().filter(|s| !s.trim().is_empty()).map(Cow::Owned);
    }
    Some(Cow::Borrowed(body))
}

/// Failed calls can carry the model's diagnostic in the error, output or both.
/// Read only the envelope: a command's output may be a large JSON document.
pub(crate) fn tool_diagnostic(text: &str) -> bool {
    #[derive(serde::Deserialize)]
    struct Envelope<'a> {
        #[serde(rename = "type")]
        kind: &'a str,
    }
    text.trim_start().starts_with('{')
        && serde_json::from_str::<Envelope>(text).is_ok_and(|e| e.kind.starts_with("tool."))
}

/// Keep the interpreter and its flags in the heading and the intact script
/// for disclosure and copying. Bound the preview even for one very long word.
fn command_heading(name: &str, mut summary: String) -> (String, Option<String>) {
    if name == "Run" {
        if let Some(inner) = shell_body(&summary) {
            summary = inner.into_owned();
        }
    }
    if summary.chars().nth(180).is_none() && !summary.contains(['\n', '\r']) {
        return (summary, None);
    }
    let start = summary.trim_start();
    let first = start[..start.floor_char_boundary(80.min(start.len()))]
        .split(['\r', '\n'])
        .next()
        .unwrap_or_default();
    let mut head = String::with_capacity(first.len() + " …".len());
    for word in first.split_whitespace() {
        if !head.is_empty() && word.starts_with(['\'', '"', '`']) {
            break;
        }
        if !head.is_empty() {
            head.push(' ');
        }
        head.push_str(word);
        if matches!(word, "-c" | "-e" | "-lc" | "--eval") {
            break;
        }
    }
    head.push_str(" …");
    (head, Some(summary))
}

pub(super) fn executable(command: &str) -> Option<String> {
    // A live preview needs only the first word, even for a large quoted script.
    let inner;
    let command = if command.len() > 1024 {
        let prefix = &command[..command.floor_char_boundary(1024)];
        script_argument(prefix)
            .map(|body| body.trim_start_matches(['\'', '"']))
            .unwrap_or(prefix)
    } else {
        inner = shell_body(command);
        inner.as_deref().unwrap_or(command)
    };
    let word = command.split_whitespace().next()?;
    if !word
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-+".contains(&b))
    {
        return None;
    }
    let program = word.rsplit('/').next()?;
    (!program.is_empty() && program.len() <= 40).then(|| program.to_owned())
}

fn relative_path<'a>(path: &'a str, root: Option<&str>) -> Option<&'a str> {
    let path = if path.starts_with('/') {
        path.strip_prefix(root?.trim_end_matches('/'))?
            .strip_prefix('/')?
    } else {
        path.trim_start_matches("./")
    };
    (!path.is_empty()
        && !path.starts_with(['~', '/'])
        && path.len() <= 160
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|p| p == ".."))
    .then_some(path)
}

/// A compact tool target suitable for a conversation preview.
pub(crate) fn tool_detail(name: &str, input: &Value, root: Option<&str>) -> Option<String> {
    if is_command(name) || name.eq_ignore_ascii_case("execute") {
        executable(
            input
                .get("command")
                .or_else(|| input.get("cmd"))?
                .as_str()?,
        )
    } else if name.eq_ignore_ascii_case("websearch") {
        input["query"]
            .as_str()
            .or_else(|| input.as_str())
            .map(super::excerpt)
            .filter(|s| !s.is_empty())
    } else if is_web_fetch(name) {
        fetch_target(input)
    } else if is_read(name)
        || ["edit", "write", "grep", "glob", "filechange"]
            .iter()
            .any(|alias| name.eq_ignore_ascii_case(alias))
    {
        let input = input
            .as_array()
            .and_then(|changes| changes.first())
            .unwrap_or(input);
        let path = ["filePath", "file_path", "path"]
            .iter()
            .find_map(|p| input.get(p)?.as_str())
            .or_else(|| input.as_str())?;
        relative_path(path, root).map(str::to_owned)
    } else {
        None
    }
}

fn is_command(name: &str) -> bool {
    ["bash", "shell", "exec_command", "commandexecution"]
        .iter()
        .any(|alias| name.eq_ignore_ascii_case(alias))
}

fn is_read(name: &str) -> bool {
    ["read", "read_file", "imageview"]
        .iter()
        .any(|alias| name.eq_ignore_ascii_case(alias))
}

pub fn tool_action(name: &str, detail: Option<&str>) -> String {
    let is = |aliases: &[&str]| aliases.iter().any(|alias| name.eq_ignore_ascii_case(alias));
    let (verb, fallback) = if is_read(name) {
        ("Reading", "Reading a file")
    } else if is(&["edit", "filechange", "apply_patch", "patch"]) {
        ("Editing", "Editing files")
    } else if name.eq_ignore_ascii_case("write") {
        ("Writing", "Writing a file")
    } else if is(&["grep", "glob", "search", "websearch"]) {
        ("Searching", "Searching")
    } else if is_command(name) || name.eq_ignore_ascii_case("background shell") {
        ("Running", "Running a command")
    } else if name.eq_ignore_ascii_case("execute") {
        ("Running", "Running code")
    } else if name.eq_ignore_ascii_case("mcptoolcall") {
        ("Calling", "Calling an MCP tool")
    } else if name.eq_ignore_ascii_case("plan") {
        ("Planning", "Planning")
    } else if is_web_fetch(name) {
        ("Fetching", "Fetching a page")
    } else {
        return format!("Using {}", super::excerpt(name));
    };
    detail.map_or_else(|| fallback.into(), |detail| format!("{verb} {detail}"))
}

pub(super) fn entry_action(entry: &Entry, input: Option<&Value>, root: &str) -> String {
    if let Some(label) = command_action(entry) {
        let targets = action_targets(entry, Some(root));
        return tool_action(label, (!targets.is_empty()).then_some(&targets));
    }
    let detail = match entry.name.as_str() {
        "mcpToolCall" => Some(mcp_target(entry)).filter(|s| !s.is_empty()),
        "commandExecution" | "Background shell" => executable(&entry.input),
        _ => input.and_then(|v| tool_detail(&entry.name, v, Some(root))),
    };
    tool_action(&entry.name, detail.as_deref())
}

/// The short invocation shown inside the transcript. Don't build a full
/// `Tool` (including its patch and potentially large output) for a folded row.
pub fn running_step(entry: &Entry, root: &str) -> String {
    if entry.kind() == EntryKind::Reasoning {
        return "Thinking".into();
    }
    let input = preview_input(entry);
    let label = super::tool_label(entry);
    if matches!(label, "Run" | "Code") {
        let command = match input.as_ref() {
            Some(Value::String(s)) => Some(s.as_str()),
            Some(v) => invocation(&entry.name, v),
            None if entry.name == "commandExecution" => Some(entry.input.as_str()),
            None => None,
        };
        if let Some(command) = command.filter(|c| !c.trim().is_empty()) {
            if label == "Run" && command.len() > 1024 {
                return tool_action(&entry.name, executable(command).as_deref());
            }
            let command =
                hide_shell_ids(&command[..command.floor_char_boundary(command.len().min(1024))]);
            return tool_action(
                &entry.name,
                Some(&command_heading(label, command.into_owned()).0),
            );
        }
    }
    entry_action(entry, input.as_ref(), root)
}

use serde_json::Value;

use super::{Entry, EntryKind};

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

pub(super) fn input(entry: &Entry, json: impl FnOnce() -> Option<Value>) -> Option<Value> {
    // Don't interpret a numeric query or an MCP argument named "command"
    // as a different kind of invocation.
    match entry.name.as_str() {
        "commandExecution" | "mcpToolCall" => None,
        "webSearch" | "imageView" => Some(Value::String(entry.input.clone())),
        name if is_web_fetch(name) && is_http_url(entry.input.trim()) => {
            Some(Value::String(entry.input.clone()))
        }
        _ => json(),
    }
}

pub(super) fn preview_input(entry: &Entry) -> Option<Value> {
    (entry.input.len() <= 8192)
        .then(|| input(entry, || serde_json::from_str(&entry.input).ok()))
        .flatten()
}

fn mcp_target(entry: &Entry) -> String {
    ["server", "tool"]
        .iter()
        .filter_map(|key| entry.metadata[*key].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/")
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
        .collect::<Vec<_>>();
    super::excerpt(&targets.join(", "))
}

pub(super) fn action_heading(entry: &Entry) -> (String, Option<String>) {
    let command = (!entry.input.is_empty()).then(|| {
        let inner = shell_body(&entry.input);
        super::hide_shell_ids(inner.as_deref().unwrap_or(&entry.input)).into_owned()
    });
    (action_targets(entry, None), command)
}

pub(super) fn summary(entry: &Entry, input: &Value, paths: &[String]) -> String {
    if matches!(entry.kind(), EntryKind::Reasoning | EntryKind::Compaction) || entry.name == "plan"
    {
        return super::entry_text(entry)
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or_default()
            .trim_start_matches('#')
            .trim()
            .trim_matches('*')
            .into();
    }
    if entry.name == "mcpToolCall" {
        return mcp_target(entry);
    }
    if is_web_fetch(&entry.name) {
        return fetch_target(input).unwrap_or_default();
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
        .map(str::to_owned)
        .unwrap_or_else(|| paths.join(", "))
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
fn shell_body(command: &str) -> Option<String> {
    let body = script_argument(command)?;
    if body.starts_with(['\'', '"']) {
        let mut args = shell_words::split(body).ok()?;
        if args.len() != 1 {
            return None;
        }
        return args.pop().filter(|s| !s.trim().is_empty());
    }
    Some(body.to_owned())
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
pub(super) fn heading(name: &str, mut summary: String) -> (String, Option<String>) {
    if name == "Run" {
        if let Some(inner) = shell_body(&summary) {
            summary = inner;
        }
    }
    let cutoff = summary.char_indices().nth(180).map(|(i, _)| i);
    if !matches!(name, "Run" | "Code") || (cutoff.is_none() && !summary.contains(['\n', '\r'])) {
        if let Some(end) = cutoff {
            summary.truncate(end);
        }
        return (summary, None);
    }
    let start = summary.trim_start();
    let first = start[..start.floor_char_boundary(80.min(start.len()))]
        .split(['\r', '\n'])
        .next()
        .unwrap_or_default();
    let mut head = String::new();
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
    (format!("{head} …"), Some(summary))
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
    match name.to_ascii_lowercase().as_str() {
        "bash" | "shell" | "exec_command" | "commandexecution" | "execute" => executable(
            input
                .get("command")
                .or_else(|| input.get("cmd"))?
                .as_str()?,
        ),
        "websearch" => input["query"]
            .as_str()
            .or_else(|| input.as_str())
            .map(super::excerpt)
            .filter(|s| !s.is_empty()),
        name if is_web_fetch(name) => fetch_target(input),
        "read" | "read_file" | "imageview" | "edit" | "write" | "grep" | "glob" | "filechange" => {
            let input = input
                .as_array()
                .and_then(|changes| changes.first())
                .unwrap_or(input);
            let path = ["filePath", "file_path", "path"]
                .iter()
                .find_map(|p| input.get(p)?.as_str())
                .or_else(|| input.as_str())?;
            relative_path(path, root).map(str::to_owned)
        }
        _ => None,
    }
}

pub fn tool_action(name: &str, detail: Option<&str>) -> String {
    let (verb, fallback) = match name.to_ascii_lowercase().as_str() {
        "read" | "read_file" | "imageview" => ("Reading", "Reading a file"),
        "edit" | "filechange" | "apply_patch" | "patch" => ("Editing", "Editing files"),
        "write" => ("Writing", "Writing a file"),
        "grep" | "glob" | "search" | "websearch" => ("Searching", "Searching"),
        name if is_web_fetch(name) => ("Fetching", "Fetching a page"),
        "bash" | "shell" | "exec_command" | "commandexecution" | "background shell" => {
            ("Running", "Running a command")
        }
        "execute" => ("Running", "Running code"),
        "mcptoolcall" => ("Calling", "Calling an MCP tool"),
        "plan" => ("Planning", "Planning"),
        _ => return format!("Using {}", super::excerpt(name)),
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
            let command = super::hide_shell_ids(
                &command[..command.floor_char_boundary(command.len().min(1024))],
            );
            return tool_action(&entry.name, Some(&heading(label, command.into_owned()).0));
        }
    }
    entry_action(entry, input.as_ref(), root)
}

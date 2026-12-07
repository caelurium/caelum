//! Headless Antigravity execution with its OS terminal sandbox and explicit
//! session-scoped permissions.

use super::super::super::remote::native::{automation_diagnostic, AutomationSession};
use super::super::Policy;
use super::install;
use super::quote;
use serde_json::{json, Value};
use std::time::Duration;

pub(super) struct Turn {
    pub message: String,
    pub session_id: String,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute(
    session: &AutomationSession,
    root: &str,
    prompt: &str,
    policy: Policy,
    model: Option<&str>,
    effort: Option<&str>,
    timeout: Duration,
) -> Result<Turn, String> {
    let installed = install::antigravity(session)?;
    check_cli(session, &installed.binary)?;
    check_version(session, &installed.binary)?;
    check_global_customizations(session)?;
    reject_symlinks(session, root)?;
    let settings = settings(root, policy).to_string();
    let mode = match policy {
        Policy::ReadOnly => "plan",
        Policy::WorktreeWrite => "accept-edits",
    };
    let prompt_path = format!("/tmp/caelum-antigravity-{}.jsonl", uuid::Uuid::new_v4());
    let message = json!({ "event": "user", "message": { "content": prompt } });
    let mut line = serde_json::to_vec(&message)
        .map_err(|error| format!("Encode the Antigravity prompt: {error}"))?;
    line.push(b'\n');
    session.write(&prompt_path, &line)?;
    let script = command_script(
        root,
        &installed.binary,
        installed.path_prefix.as_deref(),
        &prompt_path,
        &settings,
        mode,
        model,
        effort,
        timeout,
    );
    let output = session.exec(&script, timeout + Duration::from_secs(30), 4 * 1024 * 1024);
    session.remove(&prompt_path);
    let output = output?;
    let parsed = parse(&output.stdout)?;
    if output.code != 0 || parsed.status != "SUCCESS" {
        let detail = parsed
            .error
            .filter(|error| !error.trim().is_empty())
            .unwrap_or_else(|| automation_diagnostic(&output.stderr));
        return Err(if detail.is_empty() {
            format!("Antigravity automation exited with status {}.", output.code)
        } else {
            format!("Antigravity automation failed: {detail}")
        });
    }
    let session_id = parsed
        .session_id
        .filter(|id| !id.is_empty())
        .ok_or("Antigravity completed without returning a conversation ID.")?;
    Ok(Turn {
        message: parsed
            .message
            .filter(|message| !message.trim().is_empty())
            .unwrap_or_else(|| "Antigravity completed the automation turn.".into()),
        session_id,
    })
}

#[allow(clippy::too_many_arguments)]
fn command_script(
    root: &str,
    binary: &str,
    prefix: Option<&str>,
    prompt: &str,
    settings: &str,
    mode: &str,
    model: Option<&str>,
    effort: Option<&str>,
    timeout: Duration,
) -> String {
    let path = prefix.map_or_else(
        || "\"$PATH\"".to_owned(),
        |prefix| format!("{}:\"$PATH\"", quote(prefix)),
    );
    let mut selection = String::new();
    if let Some(model) = model {
        selection.push_str(&format!(" --model {}", quote(model)));
    }
    if let Some(effort) = effort {
        selection.push_str(&format!(" --effort {}", quote(effort)));
    }
    format!(
        "set -eu\ncd -P {root}\ntest \"$PWD\" = {root}\nunset ANTIGRAVITY_APP_DATA_DIR ANTIGRAVITY_CONFIG_REL_DIR ANTIGRAVITY_GEMINI_DIR\nPATH={path}\nexport PATH\n{binary} --input-format stream-json --sandbox --mode {mode} --output-format stream-json --print-timeout {seconds}s --disable-slash-commands{selection} --settings {settings} < {prompt}\n",
        root = quote(root),
        binary = quote(binary),
        prompt = quote(prompt),
        seconds = timeout.as_secs().max(60),
        settings = quote(settings),
    )
}

fn check_cli(session: &AutomationSession, binary: &str) -> Result<(), String> {
    let output = session.exec(
        &format!("{} --help", quote(binary)),
        Duration::from_secs(30),
        64 * 1024,
    )?;
    if output.code != 0 {
        return Err("Could not inspect the Antigravity CLI on the automation VM.".into());
    }
    let help = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let missing = [
        "--sandbox",
        "--settings",
        "--output-format",
        "--print-timeout",
        "--mode",
        "--model",
        "--effort",
        "--disable-slash-commands",
    ]
    .into_iter()
    .filter(|flag| !help.contains(flag))
    .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Antigravity CLI is missing required hardened flags: {}.",
            missing.join(", ")
        ))
    }
}

const MINIMUM_VERSION: semver::Version = semver::Version::new(1, 5, 24);

fn check_version(session: &AutomationSession, binary: &str) -> Result<(), String> {
    let output = session.exec(
        &format!("{} --version", quote(binary)),
        Duration::from_secs(30),
        8 * 1024,
    )?;
    if output.code != 0 {
        return Err("Could not read the Antigravity version on the automation VM.".into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.split_whitespace().find_map(|token| {
        let token = token.trim_start_matches('v');
        token
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_digit())
            .then(|| semver::Version::parse(token).ok())
            .flatten()
    });
    match version {
        Some(version) if version >= MINIMUM_VERSION => Ok(()),
        Some(version) => Err(format!(
            "Antigravity {version} is not supported for unattended VM automations; {MINIMUM_VERSION} or newer is required."
        )),
        None => Err("Antigravity did not report a version on the automation VM.".into()),
    }
}

fn check_global_customizations(session: &AutomationSession) -> Result<(), String> {
    let script = r#"set -eu
cfg="$HOME/.gemini/config"
for f in hooks.json mcp_config.json plugins.json; do
  if [ -f "$cfg/$f" ]; then printf '%s\n' "$cfg/$f"; exit 0; fi
done
if [ -d "$cfg/plugins" ] && [ -n "$(ls -A "$cfg/plugins" 2>/dev/null)" ]; then
  printf '%s\n' "$cfg/plugins"; exit 0
fi
for file in "$cfg/config.json" "$HOME/.gemini/antigravity-cli/settings.json"; do
  if [ -f "$file" ] && grep -Eq '"(hooks|mcpServers|plugins)"[[:space:]]*:' "$file"; then
    printf '%s\n' "$file"; exit 0
  fi
done
"#;
    let output = session.exec(script, Duration::from_secs(20), 8 * 1024)?;
    if output.code != 0 {
        return Err(
            "Could not check global Antigravity customizations on the automation VM.".into(),
        );
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Antigravity automation refuses to load executable global customization `{path}` on the automation VM."
        ))
    }
}

fn reject_symlinks(session: &AutomationSession, root: &str) -> Result<(), String> {
    let script = format!(
        "set -eu\ncd -P {root}\ntest \"$PWD\" = {root}\ngit -c core.hooksPath=/dev/null ls-files --stage -z\n",
        root = quote(root)
    );
    let output = session.exec(&script, Duration::from_secs(60), 8 * 1024 * 1024)?;
    if output.code != 0 {
        return Err("Could not inspect the automation checkout for symlinks.".into());
    }
    if let Some(entry) = output
        .stdout
        .split(|byte| *byte == 0)
        .find(|entry| entry.starts_with(b"120000 "))
    {
        let path = entry
            .splitn(2, |byte| *byte == b'\t')
            .nth(1)
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .unwrap_or_else(|| "unknown".to_owned());
        return Err(format!(
            "The automation checkout contains symlink `{path}`; refusing to follow it."
        ));
    }
    Ok(())
}

pub(super) fn settings(root: &str, policy: Policy) -> Value {
    let mut deny = vec![
        "command(*)".to_owned(),
        "mcp(*)".to_owned(),
        "mcp_tool_use(*)".to_owned(),
        "list_mcp_resources(*)".to_owned(),
        "read_mcp_resource(*)".to_owned(),
        "read_url(*)".to_owned(),
        "read_url_content(*)".to_owned(),
        "execute_url(*)".to_owned(),
        "download_url(*)".to_owned(),
        "web_search(*)".to_owned(),
        "search_web(*)".to_owned(),
        "google_search(*)".to_owned(),
        "browser(*)".to_owned(),
        "browser_subagent(*)".to_owned(),
        "open_browser_url(*)".to_owned(),
        "computer(*)".to_owned(),
        "desktop(*)".to_owned(),
        "focus_app(*)".to_owned(),
        "unsandboxed(*)".to_owned(),
        "ask_question(*)".to_owned(),
    ];
    let (agent_mode, tool_permission, allow) = match policy {
        Policy::ReadOnly => {
            deny.push("delete_file(*)".into());
            deny.push("edit_file(*)".into());
            deny.push("move_file(*)".into());
            deny.push("write_file(*)".into());
            ("plan", "always-proceed", Vec::new())
        }
        Policy::WorktreeWrite => (
            "",
            "proceed-in-sandbox",
            vec![format!("edit_file({root})"), format!("write_file({root})")],
        ),
    };
    for action in ["delete_file", "edit_file", "read_file", "write_file"] {
        for path in [format!("{root}/.git"), format!("{root}/.git/*")] {
            deny.push(format!("{action}({path})"));
        }
    }
    json!({
        "agentMode": agent_mode,
        "toolPermission": tool_permission,
        "enableTerminalSandbox": true,
        "allowNonWorkspaceAccess": false,
        "permissions": {
            "allow": allow,
            "ask": [],
            "deny": deny,
        },
    })
}

struct Parsed {
    status: String,
    message: Option<String>,
    error: Option<String>,
    session_id: Option<String>,
}

fn parse(bytes: &[u8]) -> Result<Parsed, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Antigravity returned invalid UTF-8.")?;
    let value = text
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .find_map(|value| {
            if value.get("event").and_then(Value::as_str) == Some("result") {
                value.get("result").cloned()
            } else if value.get("status").is_some() {
                Some(value)
            } else {
                None
            }
        })
        .ok_or("Antigravity returned no JSON result.")?;
    Ok(Parsed {
        status: value
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("ERROR")
            .to_owned(),
        message: value
            .get("response")
            .and_then(Value::as_str)
            .map(str::to_owned),
        error: value
            .get("error")
            .and_then(Value::as_str)
            .map(str::to_owned),
        session_id: value
            .get("conversation_id")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_denies_every_write_command_and_network_surface() {
        let value = settings("/workspace/repo", Policy::ReadOnly);
        assert_eq!(value["enableTerminalSandbox"], true);
        assert_eq!(value["toolPermission"], "always-proceed");
        let deny = value
            .pointer("/permissions/deny")
            .unwrap()
            .as_array()
            .unwrap();
        for rule in [
            "write_file(*)",
            "edit_file(*)",
            "delete_file(*)",
            "command(*)",
            "read_url(*)",
            "mcp(*)",
            "mcp_tool_use(*)",
            "web_search(*)",
            "browser(*)",
            "browser_subagent(*)",
            "computer(*)",
            "ask_question(*)",
            "unsandboxed(*)",
        ] {
            assert!(deny.iter().any(|item| item == rule), "{rule}");
        }
        assert!(deny
            .iter()
            .any(|item| item.as_str().is_some_and(|rule| rule.contains("/.git"))));
    }

    #[test]
    fn worktree_write_denies_commands_and_network_tools() {
        let value = settings("/workspace/repo", Policy::WorktreeWrite);
        assert_eq!(value["enableTerminalSandbox"], true);
        assert_eq!(value["toolPermission"], "proceed-in-sandbox");
        let deny = value
            .pointer("/permissions/deny")
            .unwrap()
            .as_array()
            .unwrap();
        assert!(deny.iter().any(|item| item == "command(*)"));
        assert!(!deny.iter().any(|item| item == "write_file(*)"));
        for rule in ["read_url(*)", "mcp(*)", "unsandboxed(*)"] {
            assert!(deny.iter().any(|item| item == rule), "{rule}");
        }
    }

    #[test]
    fn headless_command_is_sandboxed_and_never_interactive() {
        let script = command_script(
            "/workspace/repo",
            "/usr/bin/agy",
            None,
            "/tmp/prompt.jsonl",
            "{}",
            "plan",
            None,
            None,
            Duration::from_secs(1800),
        );
        assert!(script.contains("--input-format stream-json"));
        assert!(script.contains("--sandbox"));
        assert!(script.contains("--print-timeout 1800s"));
        assert!(!script.contains("--dangerously-skip-permissions"));
        assert!(!script.contains("--prompt-interactive"));
    }

    #[test]
    fn model_and_effort_are_passed_to_the_vm_command() {
        let script = command_script(
            "/workspace/repo",
            "/usr/bin/agy",
            None,
            "/tmp/prompt.jsonl",
            "{}",
            "plan",
            Some("gemini-4-neon"),
            Some("high"),
            Duration::from_secs(1800),
        );
        assert!(script.contains("--model 'gemini-4-neon'"));
        assert!(script.contains("--effort 'high'"));
    }

    #[test]
    fn parses_stream_and_envelope_results() {
        let streamed = parse(
            br#"{"event":"init","conversation_id":"c1"}
{"event":"result","result":{"conversation_id":"c1","status":"SUCCESS","response":"done"}}
"#,
        )
        .unwrap();
        assert_eq!(streamed.status, "SUCCESS");
        assert_eq!(streamed.session_id.as_deref(), Some("c1"));
        assert_eq!(streamed.message.as_deref(), Some("done"));
        let envelope = parse(
            br#"{"conversation_id":"c2","status":"SUCCESS","response":"ok"}
"#,
        )
        .unwrap();
        assert_eq!(envelope.status, "SUCCESS");
        assert_eq!(envelope.session_id.as_deref(), Some("c2"));
    }
}

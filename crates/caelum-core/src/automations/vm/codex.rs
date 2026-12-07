//! Headless Codex execution with Codex's OS sandbox and no approvals.
use super::quote;

use super::super::super::remote::native::{automation_diagnostic, AutomationSession};
use super::super::Policy;
use super::install;
use serde_json::Value;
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
    let installed = install::codex(session)?;
    if let Some(prefix) = installed.path_prefix.as_deref() {
        check_bwrap(session, prefix)?;
    }
    reject_symlinks(session, root)?;
    let prompt_path = format!("/tmp/caelum-codex-{}.prompt", uuid::Uuid::new_v4());
    session.write(&prompt_path, prompt.as_bytes())?;
    let script = command_script(
        root,
        &installed.binary,
        installed.path_prefix.as_deref(),
        &prompt_path,
        policy,
        model,
        effort,
    );
    let output = session.exec(&script, timeout, 16 * 1024 * 1024);
    session.remove(&prompt_path);
    let output = output?;
    let parsed = parse(&output.stdout)?;
    if output.code != 0 || parsed.turn_error.is_some() || !parsed.completed {
        let detail = parsed
            .turn_error
            .clone()
            .filter(|error| !error.trim().is_empty())
            .unwrap_or_else(|| automation_diagnostic(&output.stderr));
        return Err(if detail.is_empty() {
            format!("Codex automation exited with status {}.", output.code)
        } else {
            format!("Codex automation failed: {detail}")
        });
    }
    let session_id = parsed
        .session_id
        .ok_or("Codex completed without returning a session ID.")?;
    let message = parsed
        .message
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| "Codex completed the automation turn.".into());
    Ok(Turn {
        message,
        session_id,
    })
}

fn check_bwrap(session: &AutomationSession, prefix: &str) -> Result<(), String> {
    let output = session.exec(
        &format!(
            "PATH={}:\"$PATH\" bwrap --unshare-user --unshare-pid true",
            quote(prefix)
        ),
        Duration::from_secs(20),
        4 * 1024,
    )?;
    if output.code == 0 {
        Ok(())
    } else {
        Err(
            "Codex cannot start its Linux sandbox on this VM: bwrap could not create an unprivileged namespace. The run was stopped before Codex started."
                .into(),
        )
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

fn command_script(
    root: &str,
    binary: &str,
    prefix: Option<&str>,
    prompt: &str,
    policy: Policy,
    model: Option<&str>,
    effort: Option<&str>,
) -> String {
    let path = prefix.map_or_else(
        || "\"$PATH\"".to_owned(),
        |prefix| format!("{}:\"$PATH\"", quote(prefix)),
    );
    let sandbox = match policy {
        Policy::ReadOnly => "read-only",
        Policy::WorktreeWrite => "workspace-write",
    };
    let mut selection = String::new();
    if let Some(model) = model {
        selection.push_str(&format!(" --model {}", quote(model)));
    }
    if let Some(effort) = effort {
        selection.push_str(&format!(
            " -c {}",
            quote(&format!("model_reasoning_effort=\"{effort}\""))
        ));
    }
    format!(
        "set -eu\ncd -P {root}\ntest \"$PWD\" = {root}\nPATH={path}\nexport PATH\n{binary} exec --json --color never --ignore-user-config --ignore-rules --strict-config --cd {root}{selection} --sandbox {sandbox} -c 'approval_policy=\"never\"' -c 'features.apps=false' -c 'features.hooks=false' -c 'features.plugins=false' -c 'marketplaces={{}}' -c 'mcp_servers={{}}' -c 'plugins={{}}' -c 'sandbox_workspace_write.network_access=false' -c 'web_search=\"disabled\"' -- - < {prompt}\n",
        root = quote(root),
        binary = quote(binary),
        prompt = quote(prompt),
    )
}

struct Parsed {
    session_id: Option<String>,
    message: Option<String>,
    turn_error: Option<String>,
    completed: bool,
}

fn parse(bytes: &[u8]) -> Result<Parsed, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Codex returned invalid UTF-8.")?;
    let mut parsed = Parsed {
        session_id: None,
        message: None,
        turn_error: None,
        completed: false,
    };
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match value.get("type").and_then(Value::as_str) {
            Some("thread.started") => {
                parsed.session_id = value
                    .get("thread_id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned);
            }
            Some("item.completed")
                if value.pointer("/item/type").and_then(Value::as_str) == Some("agent_message") =>
            {
                parsed.message = value
                    .pointer("/item/text")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
            Some("turn.failed") => {
                parsed.turn_error = value
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| Some("Codex reported a failed turn.".into()));
            }
            Some("turn.completed") => parsed.completed = true,
            Some("error") => {
                parsed.turn_error = value
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| Some("Codex reported an error.".into()));
            }
            _ => {}
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_uses_the_codex_sandbox_without_network_or_approvals() {
        let script = command_script(
            "/workspace/repo",
            "/usr/bin/codex",
            None,
            "/tmp/prompt",
            Policy::ReadOnly,
            None,
            None,
        );
        assert!(script.contains("--sandbox read-only"));
        assert!(script.contains("approval_policy=\"never\""));
        assert!(script.contains("sandbox_workspace_write.network_access=false"));
        assert!(script.contains("web_search=\"disabled\""));
        assert!(script.contains("mcp_servers={}"));
        assert!(!script.contains("dangerously"));
        assert!(!script.contains("--full-auto"));
    }

    #[test]
    fn worktree_write_uses_the_workspace_sandbox_instead_of_full_access() {
        let script = command_script(
            "/workspace/repo",
            "/usr/bin/codex",
            Some("/opt/codex"),
            "/tmp/prompt",
            Policy::WorktreeWrite,
            None,
            None,
        );
        assert!(script.contains("--sandbox workspace-write"));
        assert!(script.contains("PATH='/opt/codex':\"$PATH\""));
        assert!(!script.contains("danger-full-access"));
        assert!(!script.contains("dangerously"));
    }

    #[test]
    fn model_and_effort_are_passed_to_codex_exec() {
        let script = command_script(
            "/workspace/repo",
            "/usr/bin/codex",
            None,
            "/tmp/prompt",
            Policy::ReadOnly,
            Some("gpt-6.1-sol"),
            Some("high"),
        );
        assert!(script.contains("--model 'gpt-6.1-sol'"));
        assert!(script.contains("model_reasoning_effort=\"high\""));
    }

    #[test]
    fn parses_thread_and_final_message() {
        let parsed = parse(
            br#"{"type":"thread.started","thread_id":"t1"}
{"type":"item.completed","item":{"type":"command_execution"}}
{"type":"item.completed","item":{"type":"agent_message","text":"hello"}}
{"type":"turn.completed"}
"#,
        )
        .unwrap();
        assert_eq!(parsed.session_id.as_deref(), Some("t1"));
        assert_eq!(parsed.message.as_deref(), Some("hello"));
        assert!(parsed.completed);
        assert!(parsed.turn_error.is_none());
    }

    #[test]
    fn captures_failed_turns_and_ignores_noise() {
        let parsed =
            parse(b"not json\n{\"type\":\"turn.failed\",\"error\":{\"message\":\"bad\"}}\n")
                .unwrap();
        assert_eq!(parsed.turn_error.as_deref(), Some("bad"));
        assert!(!parsed.completed);
    }
}

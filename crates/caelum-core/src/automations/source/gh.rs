use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use serde::de::DeserializeOwned;
use serde_json::Value;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
const READER_GRACE: Duration = Duration::from_secs(2);
const MAX_ERROR_CHARS: usize = 512;

/// Runs the GitHub CLI with bounded output, no prompts and no repository override.
pub(super) struct Client {
    program: PathBuf,
}

impl Client {
    pub(super) fn new(program: PathBuf) -> Self {
        Self { program }
    }

    pub(super) fn api(&self, project: &Path, arguments: &[String]) -> Result<Vec<u8>, String> {
        let mut command = Command::new(&self.program);
        command
            .args(["api", "--hostname", "github.com"])
            .args(arguments)
            .current_dir(project)
            .stdin(Stdio::null())
            .env_remove("GH_REPO")
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_PAGER", "cat")
            .env("GH_SPINNER_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1");
        checked_output(command, TIMEOUT)
    }

    pub(super) fn get_json<T: DeserializeOwned>(
        &self,
        project: &Path,
        endpoint: &str,
        filter: &str,
    ) -> Result<T, String> {
        let bytes = self.api(
            project,
            &[
                "--method".into(),
                "GET".into(),
                endpoint.into(),
                "--jq".into(),
                filter.into(),
            ],
        )?;
        serde_json::from_slice(&bytes)
            .map_err(|error| format!("GitHub returned invalid automation data: {error}"))
    }
}

fn checked_output(mut command: Command, timeout: Duration) -> Result<Vec<u8>, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start the GitHub CLI: {error}"))?;
    let process_group = child.id() as i32;
    let Some(stdout) = child.stdout.take() else {
        terminate(&mut child, process_group);
        return Err("GitHub stdout was not piped.".into());
    };
    let Some(stderr) = child.stderr.take() else {
        terminate(&mut child, process_group);
        return Err("GitHub stderr was not piped.".into());
    };
    let (stdout_sender, stdout_receiver) = mpsc::channel();
    let stdout_reader = thread::Builder::new()
        .name("caelum-automation-gh-stdout".into())
        .spawn(move || {
            let _ = stdout_sender.send(read_bounded(stdout));
        });
    let stdout_reader = match stdout_reader {
        Ok(reader) => reader,
        Err(error) => {
            terminate(&mut child, process_group);
            return Err(format!("Could not read GitHub output: {error}"));
        }
    };
    let (stderr_sender, stderr_receiver) = mpsc::channel();
    let stderr_reader = thread::Builder::new()
        .name("caelum-automation-gh-stderr".into())
        .spawn(move || {
            let _ = stderr_sender.send(read_bounded(stderr));
        });
    let stderr_reader = match stderr_reader {
        Ok(reader) => reader,
        Err(error) => {
            drop(stdout_reader);
            terminate(&mut child, process_group);
            return Err(format!("Could not read GitHub errors: {error}"));
        }
    };
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(20)),
            Ok(None) => break Err("GitHub request timed out".to_owned()),
            Err(error) => break Err(format!("Could not wait for the GitHub CLI: {error}")),
        }
    };
    let status = match status {
        Ok(status) => status,
        Err(error) => {
            terminate(&mut child, process_group);
            return Err(error);
        }
    };
    let stdout = match stdout_receiver.recv_timeout(READER_GRACE) {
        Ok(result) => result.map_err(|error| error.to_string())?,
        Err(_) => {
            terminate(&mut child, process_group);
            return Err("GitHub did not close its output streams.".into());
        }
    };
    let stderr = match stderr_receiver.recv_timeout(READER_GRACE) {
        Ok(result) => result.map_err(|error| error.to_string())?,
        Err(_) => {
            terminate(&mut child, process_group);
            return Err("GitHub did not close its error stream.".into());
        }
    };
    drop(stdout_reader);
    drop(stderr_reader);
    if !status.success() {
        let message = text(&String::from_utf8_lossy(&stderr), MAX_ERROR_CHARS);
        if message.is_empty() {
            return Err(format!(
                "GitHub request failed with {}",
                status.code().unwrap_or(1)
            ));
        }
        return Err(format!("GitHub request failed: {message}"));
    }
    Ok(stdout)
}

fn terminate(child: &mut Child, process_group: i32) {
    #[cfg(unix)]
    if let Some(pid) = rustix::process::Pid::from_raw(process_group) {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
    #[cfg(not(unix))]
    let _ = process_group;
    let _ = child.kill();
    let _ = child.wait();
}

fn read_bounded(pipe: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.take((MAX_RESPONSE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "GitHub response is too large",
        ));
    }
    Ok(bytes)
}

pub(super) fn value<'a>(value: &'a Value, field: &str) -> Result<&'a Value, String> {
    value
        .get(field)
        .filter(|value| !value.is_null())
        .ok_or_else(|| format!("GitHub returned incomplete {field} data"))
}

pub(super) fn positive_id(value: &Value, field: &str) -> Result<u64, String> {
    let id = value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|id| u64::try_from(id).ok()))
        .or_else(|| value.as_str().and_then(|id| id.parse::<u64>().ok()))
        .filter(|id| *id > 0);
    id.ok_or_else(|| format!("GitHub returned an invalid {field}"))
}

pub(super) fn oid(value: &Value) -> Option<String> {
    let oid = value.as_str()?;
    (matches!(oid.len(), 40 | 64) && oid.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| oid.to_owned())
}

pub(super) fn timestamp_ms(value: &Value, field: &str) -> Result<i64, String> {
    let timestamp = value
        .as_str()
        .ok_or_else(|| format!("GitHub returned an invalid {field}"))?;
    let timestamp = OffsetDateTime::parse(timestamp, &Rfc3339)
        .map_err(|_| format!("GitHub returned an invalid {field}"))?;
    i64::try_from(timestamp.unix_timestamp_nanos() / 1_000_000)
        .map_err(|_| format!("GitHub returned an out-of-range {field}"))
}

/// Collapses control characters and whitespace so remote text cannot inject
/// additional lines or escape sequences into a prompt or history entry.
pub(super) fn text(value: &str, max_chars: usize) -> String {
    let mut output = String::new();
    let mut count = 0;
    for character in value.chars() {
        let character = if character.is_control() {
            ' '
        } else {
            character
        };
        if character.is_whitespace() && output.ends_with(' ') {
            continue;
        }
        if count == max_chars {
            break;
        }
        output.push(character);
        count += 1;
    }
    output.trim().to_owned()
}

pub(super) fn graphql_errors(response: &Value) -> Result<(), String> {
    let errors = response
        .get("errors")
        .and_then(Value::as_array)
        .filter(|errors| !errors.is_empty());
    let Some(errors) = errors else {
        return Ok(());
    };
    let message = errors
        .iter()
        .find_map(|error| error.get("message").and_then(Value::as_str))
        .map(|message| text(message, MAX_ERROR_CHARS))
        .filter(|message| !message.is_empty())
        .unwrap_or_else(|| "unknown error".into());
    Err(format!("GitHub returned an error: {message}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_require_exact_rfc3339_and_fit_milliseconds() {
        let value = serde_json::json!("2026-12-04T20:09:47Z");
        assert_eq!(timestamp_ms(&value, "time").unwrap(), 1_796_414_987_000);
        for invalid in [
            serde_json::json!(null),
            serde_json::json!("2026-12-04"),
            serde_json::json!("not a timestamp"),
            serde_json::json!(1),
        ] {
            assert!(timestamp_ms(&invalid, "time").is_err());
        }
    }

    #[test]
    fn oids_accept_only_full_hex_commit_hashes() {
        let sha = "a".repeat(40);
        assert_eq!(oid(&serde_json::json!(sha)), Some("a".repeat(40)));
        assert_eq!(
            oid(&serde_json::json!("b".repeat(64))),
            Some("b".repeat(64))
        );
        for invalid in [
            serde_json::json!(""),
            serde_json::json!("HEAD"),
            serde_json::json!("a".repeat(39)),
            serde_json::json!("z".repeat(40)),
            serde_json::json!(null),
        ] {
            assert_eq!(oid(&invalid), None);
        }
    }

    #[test]
    fn remote_text_is_single_line_and_bounded() {
        let cleaned = text("name\nwith\tcontrol\u{1b}[31m and spaces   ", 16);
        assert!(!cleaned.contains('\n'));
        assert!(!cleaned.contains('\t'));
        assert!(!cleaned.contains('\u{1b}'));
        assert!(cleaned.chars().count() <= 16);
        assert_eq!(text("", 16), "");
    }
}

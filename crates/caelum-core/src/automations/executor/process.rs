use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[cfg(unix)]
use std::os::unix::process::CommandExt;

use serde_json::Value;

use crate::runner::RingBuffer;

const MAX_JSON_LINE: usize = 256 * 1024;
const READER_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub(super) enum ReadError {
    Timeout,
    Closed(String),
}

pub(super) struct ProtocolProcess {
    child: Option<Child>,
    process_group: i32,
    stdin: Option<ChildStdin>,
    messages: mpsc::Receiver<Result<Value, String>>,
    stderr: mpsc::Receiver<String>,
}

impl ProtocolProcess {
    pub(super) fn spawn(command: &mut Command) -> Result<Self, String> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .spawn()
            .map_err(|error| format!("Could not start Codex: {error}"))?;
        let process_group = child.id() as i32;
        let stdin = child.stdin.take().expect("piped Codex stdin");
        let stdout = child.stdout.take().expect("piped Codex stdout");
        let stderr = child.stderr.take().expect("piped Codex stderr");
        let (message_sender, messages) = mpsc::channel();
        let stdout_reader = thread::Builder::new()
            .name("caelum-automation-codex-stdout".into())
            .spawn(move || read_messages(stdout, message_sender));
        let stdout_reader = match stdout_reader {
            Ok(reader) => reader,
            Err(error) => {
                kill_process_group(process_group);
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Could not read Codex output: {error}"));
            }
        };
        let (stderr_sender, stderr_receiver) = mpsc::channel();
        let stderr_reader = thread::Builder::new()
            .name("caelum-automation-codex-stderr".into())
            .spawn(move || {
                let _ = stderr_sender.send(read_stderr(stderr));
            });
        let stderr_reader = match stderr_reader {
            Ok(reader) => reader,
            Err(error) => {
                drop(stdout_reader);
                kill_process_group(process_group);
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Could not read Codex errors: {error}"));
            }
        };
        let process = Self {
            child: Some(child),
            process_group,
            stdin: Some(stdin),
            messages,
            stderr: stderr_receiver,
        };
        // Reader threads end with the pipes; detached handles are bounded by the process kill.
        drop(stdout_reader);
        drop(stderr_reader);
        Ok(process)
    }

    pub(super) fn send(&mut self, message: &Value) -> Result<(), String> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| "Codex app-server is no longer accepting input.".to_string())?;
        serde_json::to_writer(&mut *stdin, message)
            .map_err(|error| format!("Could not encode a Codex request: {error}"))?;
        stdin
            .write_all(b"\n")
            .and_then(|()| stdin.flush())
            .map_err(|error| format!("Could not send a Codex request: {error}"))
    }

    pub(super) fn receive(&self, deadline: Instant) -> Result<Value, ReadError> {
        loop {
            if crate::automations::cancellation::requested() {
                return Err(ReadError::Closed("Cancelled".into()));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            return match self
                .messages
                .recv_timeout(remaining.min(std::time::Duration::from_millis(100)))
            {
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => continue,
                Ok(Ok(message)) => Ok(message),
                Ok(Err(error)) => Err(ReadError::Closed(error)),
                Err(mpsc::RecvTimeoutError::Timeout) => Err(ReadError::Timeout),
                Err(mpsc::RecvTimeoutError::Disconnected) => Err(ReadError::Closed(
                    "Codex app-server closed its output.".into(),
                )),
            };
        }
    }

    pub(super) fn finish(mut self) -> String {
        self.terminate();
        self.stderr.recv_timeout(READER_GRACE).unwrap_or_default()
    }

    fn terminate(&mut self) {
        self.stdin.take();
        kill_process_group(self.process_group);
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ProtocolProcess {
    fn drop(&mut self) {
        self.terminate();
    }
}

pub(in crate::automations) fn configure_capture(command: &mut Command) {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
}

pub(in crate::automations) fn terminate(child: &mut Child, process_group: i32) {
    kill_process_group(process_group);
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
pub(in crate::automations) fn kill_process_group(process_group: i32) {
    if let Some(pid) = rustix::process::Pid::from_raw(process_group) {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
}

#[cfg(not(unix))]
pub(in crate::automations) fn kill_process_group(_process_group: i32) {}

fn read_messages(mut stdout: impl Read, sender: mpsc::Sender<Result<Value, String>>) {
    let mut reader = BufReader::new(&mut stdout);
    let mut line = Vec::new();
    loop {
        match read_bounded_line(&mut reader, &mut line) {
            Ok(Some(overflow)) => {
                if overflow {
                    let _ = sender.send(Err(
                        "Codex app-server emitted an oversized protocol message.".into(),
                    ));
                    return;
                }
                let message = serde_json::from_slice(&line)
                    .map_err(|error| format!("Codex app-server emitted invalid JSON: {error}"));
                if sender.send(message).is_err() {
                    return;
                }
            }
            Ok(None) => {
                let _ = sender.send(Err("Codex app-server closed its output.".into()));
                return;
            }
            Err(error) => {
                let _ = sender.send(Err(format!(
                    "Could not read Codex app-server output: {error}"
                )));
                return;
            }
        }
    }
}

fn read_bounded_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<Option<bool>> {
    line.clear();
    let mut overflow = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok((!line.is_empty() || overflow).then_some(overflow));
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let content = newline.unwrap_or(available.len());
        let room = MAX_JSON_LINE.saturating_sub(line.len());
        if content > room {
            overflow = true;
        }
        line.extend_from_slice(&available[..content.min(room)]);
        if let Some(newline) = newline {
            reader.consume(newline + 1);
            return Ok(Some(overflow));
        }
        let consumed = available.len();
        reader.consume(consumed);
    }
}

fn read_stderr(mut stderr: impl Read) -> String {
    let mut tail = RingBuffer::default();
    let mut buffer = [0; 4096];
    loop {
        match stderr.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => tail.push(&buffer[..count]),
        }
    }
    tail.text()
}

pub(super) fn prepare_codex_home(home: &Path) -> Result<PathBuf, String> {
    reject_system_codex_config()?;
    let codex_home = home.join("codex-home");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&codex_home)
        .map_err(|error| format!("Could not prepare an isolated Codex home: {error}"))?;
    let source = env::var_os("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|value| PathBuf::from(value).join(".codex"))
        });
    if let Some(source) = source {
        link_codex_state(&source, &codex_home)?;
    }
    Ok(codex_home)
}

fn link_codex_state(source: &Path, target: &Path) -> Result<(), String> {
    let entries = match fs::read_dir(source) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(format!(
                "Could not inspect the installed Codex home: {error}"
            ))
        }
    };
    for entry in entries {
        let entry = entry.map_err(|error| format!("Could not inspect Codex state: {error}"))?;
        let name = entry.file_name();
        if !shared_codex_entry(&name) {
            continue;
        }
        let destination = target.join(&name);
        #[cfg(unix)]
        {
            if let Err(error) = std::os::unix::fs::symlink(entry.path(), &destination) {
                return Err(format!(
                    "Could not isolate Codex state for the automation: {error}"
                ));
            }
        }
        #[cfg(not(unix))]
        let _ = (&entry, &destination);
    }
    Ok(())
}

fn shared_codex_entry(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    matches!(
        name,
        "auth.json"
            | "sessions"
            | "archived_sessions"
            | "history.jsonl"
            | "version.json"
            | "session_index.jsonl"
            | "thread-writer-locks"
    ) || name.ends_with(".sqlite")
        || name.ends_with(".sqlite3")
        || name.contains(".sqlite-")
}

fn reject_system_codex_config() -> Result<(), String> {
    for path in [
        "/etc/codex/config.toml",
        "/etc/codex/managed_config.toml",
        "/etc/codex/requirements.toml",
    ] {
        if Path::new(path).is_file() {
            return Err(format!(
                "Codex automation refuses to load system or managed configuration at {path}. Remove it or use another provider or execution target."
            ));
        }
    }
    #[cfg(target_os = "macos")]
    for key in ["config_toml_base64", "requirements_toml_base64"] {
        let output = Command::new("defaults")
            .args(["read", "com.openai.codex", key])
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("Could not inspect Codex managed preferences: {error}"))?;
        if output.status.success() && !output.stdout.iter().all(u8::is_ascii_whitespace) {
            return Err(format!(
                "Codex automation refuses to load managed preference com.openai.codex:{key}. Remove it or use another provider or execution target."
            ));
        }
    }
    Ok(())
}

pub(super) fn sanitize_environment(
    command: &mut Command,
    executable: &Path,
    cwd: &Path,
    home: &Path,
    tmp: &Path,
    codex_home: &Path,
) {
    let path = sanitized_path(Some(crate::executable::path(executable)), cwd);
    let empty_config = home.join("empty.gitconfig");
    let _ = fs::write(&empty_config, b"");
    command.env_clear();
    for (key, value) in env::vars_os() {
        if keep_environment(&key) {
            command.env(key, value);
        }
    }
    command
        .env("PATH", path)
        .env("HOME", home)
        .env("TMPDIR", tmp)
        .env("TMP", tmp)
        .env("TEMP", tmp)
        .env("SHELL", "/bin/sh")
        .env("LANG", "C")
        .env("LC_ALL", "C")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", &empty_config)
        .env("GIT_CONFIG_SYSTEM", &empty_config)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("CODEX_HOME", codex_home);
}

pub(crate) fn sanitized_path(path: Option<OsString>, cwd: &Path) -> OsString {
    let mut paths: Vec<_> = path
        .as_deref()
        .map(env::split_paths)
        .into_iter()
        .flatten()
        .filter(|path| {
            !path.as_os_str().is_empty()
                && path.is_absolute()
                && !path
                    .canonicalize()
                    .unwrap_or_else(|_| path.clone())
                    .starts_with(cwd)
        })
        .collect();
    if paths.is_empty() {
        paths = ["/usr/bin", "/bin"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
    }
    env::join_paths(paths).unwrap_or_else(|_| OsString::from("/usr/bin:/bin"))
}

fn keep_environment(key: &OsStr) -> bool {
    let Some(key) = key.to_str() else {
        return false;
    };
    matches!(
        key,
        "HOME"
            | "USER"
            | "LOGNAME"
            | "LANG"
            | "LC_ALL"
            | "LC_CTYPE"
            | "TERM"
            | "COLORTERM"
            | "NO_COLOR"
            | "FORCE_COLOR"
            | "CODEX_API_KEY"
            | "CODEX_ACCESS_TOKEN"
            | "CODEX_BASE_URL"
            | "CODEX_CA_CERTIFICATE"
            | "CODEX_AUTHAPI_BASE_URL"
            | "OPENAI_API_KEY"
            | "OPENAI_BASE_URL"
            | "OPENAI_API_HOST"
            | "OPENAI_ORGANIZATION"
            | "OPENAI_PROJECT"
            | "SSL_CERT_FILE"
            | "SSL_CERT_DIR"
            | "NIX_SSL_CERT_FILE"
            | "REQUESTS_CA_BUNDLE"
            | "CURL_CA_BUNDLE"
    ) || key.eq_ignore_ascii_case("http_proxy")
        || key.eq_ignore_ascii_case("https_proxy")
        || key.eq_ignore_ascii_case("all_proxy")
        || key.eq_ignore_ascii_case("no_proxy")
}

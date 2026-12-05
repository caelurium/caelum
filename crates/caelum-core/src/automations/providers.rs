//! Unattended execution for providers that are safe without an interactive
//! approval client. Codex runs stay on the shared executor path.

use std::{
    env,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use super::{
    executor::{prepare_checkout, Outcome},
    AutomationProvider, Policy,
};

mod antigravity;
mod opencode;
#[cfg(all(test, unix))]
mod tests;

pub(super) const PROVIDER_TIMEOUT: Duration = Duration::from_secs(20 * 60);
const PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(10);
const READER_GRACE: Duration = Duration::from_secs(2);
const STDOUT_LIMIT: usize = 16 * 1024 * 1024;
const STDERR_LIMIT: usize = 256 * 1024;

#[allow(clippy::too_many_arguments)]
pub(super) fn execute(
    project: &Path,
    run_id: &str,
    prompt: &str,
    policy: Policy,
    base_oid: Option<&str>,
    repository: Option<&str>,
    pull_request: Option<u64>,
    provider: AutomationProvider,
    model: Option<&str>,
    effort: Option<&str>,
) -> Outcome {
    match provider {
        AutomationProvider::OpenCode => opencode::execute(
            project,
            run_id,
            prompt,
            policy,
            base_oid,
            repository,
            pull_request,
            model,
            effort,
        ),
        AutomationProvider::Antigravity => antigravity::execute(
            project,
            run_id,
            prompt,
            policy,
            base_oid,
            repository,
            pull_request,
            model,
            effort,
        ),
        AutomationProvider::Codex => super::executor::execute(
            project,
            run_id,
            prompt,
            policy,
            base_oid,
            repository,
            pull_request,
            model,
            effort,
        ),
    }
}

pub(super) fn failed(message: impl Into<String>) -> Outcome {
    Outcome {
        result: Err(message.into()),
        checkout: None,
        session_id: None,
    }
}

pub(super) fn failed_checkout(message: impl Into<String>, checkout: PathBuf) -> Outcome {
    Outcome {
        result: Err(message.into()),
        checkout: Some(checkout),
        session_id: None,
    }
}

#[derive(Debug)]
pub(super) struct Captured {
    pub(super) status: ExitStatus,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
    pub(super) stdout_truncated: bool,
}

struct Pipe {
    bytes: Vec<u8>,
    truncated: bool,
}

impl Pipe {
    fn limit() -> Self {
        Self {
            bytes: Vec::new(),
            truncated: false,
        }
    }
}

pub(super) fn run(mut command: Command, timeout: Duration) -> Result<Captured, String> {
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
        .map_err(|error| format!("could not start provider process: {error}"))?;
    #[cfg(unix)]
    let process_group = child.id() as i32;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "provider stdout was unavailable".to_owned())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "provider stderr was unavailable".to_owned())?;
    let (stdout_sender, stdout_receiver) = mpsc::channel();
    let stdout_reader = thread::spawn(move || {
        let _ = stdout_sender.send(read_pipe(stdout, STDOUT_LIMIT, Pipe::limit()));
    });
    let (stderr_sender, stderr_receiver) = mpsc::channel();
    let stderr_reader = thread::spawn(move || {
        let _ = stderr_sender.send(read_pipe(stderr, STDERR_LIMIT, Pipe::limit()));
    });

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                timed_out = true;
                terminate(&mut child, process_group);
                break child
                    .wait()
                    .map_err(|error| format!("could not reap provider process: {error}"))?;
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(error) => {
                terminate(&mut child, process_group);
                return Err(format!("could not poll provider process: {error}"));
            }
        }
    };

    #[cfg(unix)]
    if let Some(group) = rustix::process::Pid::from_raw(process_group) {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    let stdout = stdout_receiver
        .recv_timeout(READER_GRACE)
        .map_err(|_| "provider stdout did not close".to_owned())?;
    let stderr = stderr_receiver
        .recv_timeout(READER_GRACE)
        .unwrap_or_else(|_| Pipe::limit());
    drop(stdout_reader);
    drop(stderr_reader);

    if timed_out {
        return Err(format!(
            "provider run exceeded its {} second limit",
            timeout.as_secs()
        ));
    }
    Ok(Captured {
        status,
        stdout: stdout.bytes,
        stderr: stderr.bytes,
        stdout_truncated: stdout.truncated,
    })
}

fn terminate(child: &mut Child, process_group: i32) {
    #[cfg(unix)]
    if let Some(group) = rustix::process::Pid::from_raw(process_group) {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    #[cfg(not(unix))]
    let _ = process_group;
    let _ = child.kill();
    let _ = child.wait();
}

fn read_pipe(mut pipe: impl Read, limit: usize, mut output: Pipe) -> Pipe {
    let mut buffer = [0_u8; 8192];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let remaining = limit.saturating_sub(output.bytes.len());
                if remaining > 0 {
                    output
                        .bytes
                        .extend_from_slice(&buffer[..read.min(remaining)]);
                }
                if read > remaining {
                    output.truncated = true;
                }
            }
        }
    }
    output
}

pub(super) fn stdout(captured: &Captured) -> Result<&str, String> {
    if captured.stdout_truncated {
        return Err(format!(
            "provider output exceeded the {} byte limit",
            STDOUT_LIMIT
        ));
    }
    std::str::from_utf8(&captured.stdout)
        .map_err(|error| format!("provider output was not valid UTF-8: {error}"))
}

pub(super) fn stderr_tail(captured: &Captured) -> String {
    let text = String::from_utf8_lossy(&captured.stderr);
    let text = text.trim();
    let length = text.chars().count();
    text.chars()
        .skip(length.saturating_sub(1200))
        .collect::<String>()
}

const PROVIDER_ENV_REMOVALS: &[&str] = &[
    "ANTIGRAVITY_APP_DATA_DIR",
    "ANTIGRAVITY_CONFIG_REL_DIR",
    "ANTIGRAVITY_GEMINI_DIR",
    "BASH_ENV",
    "BASHOPTS",
    "CDPATH",
    "DYLD_FRAMEWORK_PATH",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "ENV",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_SYSTEM",
    "GIT_DIR",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_WORK_TREE",
    "LD_PRELOAD",
    "NODE_OPTIONS",
    "NODE_PATH",
    "OPENCODE_CLI_CONFIG_CONTENT",
    "OPENCODE_CONFIG",
    "OPENCODE_CONFIG_CONTENT",
    "OPENCODE_CONFIG_DIR",
    "OPENCODE_CONFIG_PROJECT_DISABLE",
    "OPENCODE_DISABLE_PROJECT_CONFIG",
    "OPENCODE_FLAGS",
    "OPENCODE_PASSWORD",
    "OPENCODE_SERVER_PASSWORD",
    "OPENCODE_TEST_HOME",
    "PERL5OPT",
    "PYTHONHOME",
    "PYTHONPATH",
    "RUBYOPT",
    "SHELLOPTS",
];

pub(super) fn sanitize_provider_environment(command: &mut Command, cwd: &Path) {
    for key in PROVIDER_ENV_REMOVALS {
        command.env_remove(key);
    }
    command
        .env(
            "PATH",
            super::executor::process::sanitized_path(env::var_os("PATH"), cwd),
        )
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null_device())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_SYSTEM", null_device())
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("PAGER", "cat");
}

fn null_device() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

fn git_preflight_command(path: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(path)
        .env_clear()
        .env(
            "PATH",
            super::executor::process::sanitized_path(env::var_os("PATH"), path),
        )
        .env("HOME", env::temp_dir())
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null_device())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_SYSTEM", null_device())
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("PAGER", "cat")
        .arg("--no-pager");
    command
}

pub(super) fn repository_root(path: &Path) -> Result<PathBuf, String> {
    let mut command = git_preflight_command(path);
    command.args(["rev-parse", "--show-toplevel"]);
    let captured = run(command, PREFLIGHT_TIMEOUT)
        .map_err(|error| format!("could not resolve the repository root: {error}"))?;
    if !captured.status.success() {
        let detail = stderr_tail(&captured);
        return Err(if detail.is_empty() {
            "the project is not inside a Git repository".to_owned()
        } else {
            format!("the project is not inside a Git repository: {detail}")
        });
    }
    let root = PathBuf::from(stdout(&captured)?.trim());
    std::fs::canonicalize(&root)
        .map_err(|error| format!("could not resolve {}: {error}", root.display()))
}

pub(super) struct PreparedCheckout {
    pub(super) primary: PathBuf,
    pub(super) root: PathBuf,
    pub(super) checkout: PathBuf,
    pub(super) git_file: Vec<u8>,
}

fn read_git_pointer(checkout: &Path) -> Result<Vec<u8>, String> {
    let path = checkout.join(".git");
    let metadata = std::fs::symlink_metadata(&path)
        .map_err(|error| format!("could not inspect the managed Git metadata: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("managed checkout Git metadata is not a regular file".to_owned());
    }
    std::fs::read(&path)
        .map_err(|error| format!("could not read the managed Git metadata: {error}"))
}

pub(super) fn prepare_checkout_for_run(
    project: &Path,
    run_id: &str,
    base_oid: Option<&str>,
    repository: Option<&str>,
    pull_request: Option<u64>,
) -> Result<PreparedCheckout, Outcome> {
    let primary = match repository_root(project) {
        Ok(primary) => primary,
        Err(error) => return Err(failed(error)),
    };
    let checkout = match prepare_checkout(project, run_id, base_oid, repository, pull_request) {
        Ok(checkout) => checkout,
        Err(error) => return Err(failed(error)),
    };
    let resolved = match std::fs::canonicalize(&checkout) {
        Ok(resolved) => resolved,
        Err(error) => {
            return Err(failed_checkout(
                format!("could not resolve {}: {error}", checkout.display()),
                checkout,
            ))
        }
    };
    if !resolved.is_dir() {
        return Err(failed_checkout(
            format!("{} is not a directory", resolved.display()),
            checkout,
        ));
    }
    let worktree = match repository_root(&resolved) {
        Ok(worktree) => worktree,
        Err(error) => return Err(failed_checkout(error, checkout)),
    };
    if worktree == primary {
        return Err(failed_checkout(
            "refusing to run an automation in the primary checkout".to_owned(),
            checkout,
        ));
    }
    if let Err(error) = reject_symlinks(&worktree) {
        return Err(failed_checkout(error, checkout));
    }
    let git_file = match read_git_pointer(&worktree) {
        Ok(git_file) => git_file,
        Err(error) => return Err(failed_checkout(error, checkout)),
    };
    Ok(PreparedCheckout {
        primary,
        root: worktree,
        checkout: resolved,
        git_file,
    })
}

pub(super) fn verify_git_metadata(checkout: &Path, git_file: &[u8]) -> Result<(), String> {
    if read_git_pointer(checkout)? == git_file {
        Ok(())
    } else {
        Err("Automation run modified its managed Git metadata.".to_owned())
    }
}

pub(super) fn verify_checkout_unchanged(checkout: &Path, git_file: &[u8]) -> Result<(), String> {
    verify_git_metadata(checkout, git_file)?;
    let mut command = git_preflight_command(checkout);
    command.args([
        "status",
        "--porcelain=v2",
        "-z",
        "--untracked-files=all",
        "--ignored=matching",
        "--no-renames",
    ]);
    let captured = run(command, PREFLIGHT_TIMEOUT)
        .map_err(|error| format!("could not verify the read-only checkout: {error}"))?;
    if !captured.status.success() {
        return Err(format!(
            "could not verify the read-only checkout: {}",
            stderr_tail(&captured)
        ));
    }
    if captured.stdout.is_empty() {
        Ok(())
    } else {
        Err("Read-only automation modified its managed checkout.".to_owned())
    }
}

pub(super) fn reject_symlinks(checkout: &Path) -> Result<(), String> {
    let mut command = git_preflight_command(checkout);
    command.args(["ls-files", "--stage", "-z"]);
    let captured = run(command, PREFLIGHT_TIMEOUT)
        .map_err(|error| format!("could not inspect the automation checkout: {error}"))?;
    if !captured.status.success() {
        return Err(format!(
            "could not inspect the automation checkout: {}",
            stderr_tail(&captured)
        ));
    }
    let output = stdout(&captured)?;
    for entry in output.as_bytes().split(|byte| *byte == 0) {
        if !entry.starts_with(b"120000 ") {
            continue;
        }
        let path = entry
            .splitn(2, |byte| *byte == b'\t')
            .nth(1)
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .unwrap_or_else(|| "unknown".to_owned());
        return Err(format!(
            "the automation checkout contains symlink `{path}`; refusing to follow it"
        ));
    }
    Ok(())
}

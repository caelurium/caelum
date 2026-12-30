use std::{
    collections::BTreeSet,
    env,
    ffi::{OsStr, OsString},
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[cfg(unix)]
use std::os::unix::process::CommandExt;

use super::{RunDirs, CHECKOUT_STATUS};
use crate::automations::{
    cancellation, executor::process::kill_process_group, providers::PREFLIGHT_TIMEOUT,
};

const GIT_OUTPUT_LIMIT: usize = 8 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const GIT_STDOUT_LIMIT: usize = 8 * 1024 * 1024;
const GIT_STDERR_LIMIT: usize = 64 * 1024;
const GIT_READER_GRACE: Duration = Duration::from_secs(2);

pub(super) fn discover_filters(repository: &Path) -> Result<Vec<String>, String> {
    read_filters(repository, None)
}

fn read_filters(repository: &Path, deadline: Option<Instant>) -> Result<Vec<String>, String> {
    let mut command = git_command_without_dirs(repository, &[]);
    command.args(["config", "--null", "--list", "--name-only"]);
    let output = run_git(command, deadline)?;
    require_success(&output, "read Git filters")?;
    let mut filters = BTreeSet::new();
    for key in output.stdout.split(|byte| *byte == 0) {
        let key = String::from_utf8_lossy(key);
        let Some(rest) = key.strip_prefix("filter.") else {
            continue;
        };
        let Some((driver, field)) = rest.rsplit_once('.') else {
            continue;
        };
        if matches!(field, "smudge" | "process" | "clean" | "required") && !driver.is_empty() {
            filters.insert(driver.to_owned());
        }
    }
    let filters: Vec<_> = filters.into_iter().collect();
    if filters.iter().any(|driver| {
        driver.is_empty()
            || !driver.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | ' ')
            })
    }) {
        return Err("Git configuration contains an unsupported filter name.".into());
    }
    Ok(filters)
}

/// Fetches a pull request head into the shared object database without
/// updating refs, FETCH_HEAD or the primary checkout. The caller verifies the
/// exact event commit after a successful fetch.
#[cfg(test)]
pub(crate) fn fetch_pull_request_for_test(repository: &Path, number: u64) -> Result<(), String> {
    fetch_pull_request_with(repository, number, true)
}

pub(super) fn fetch_pull_request_with(
    repository: &Path,
    number: u64,
    allow_file: bool,
) -> Result<(), String> {
    let mut command = Command::new("git");
    command
        .current_dir(repository)
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_NAMESPACE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_WORK_TREE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "true")
        .env("SSH_ASKPASS", "true")
        .env("GIT_PAGER", "cat")
        .args([
            "--no-pager",
            "-c",
            "core.hooksPath=",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
            "-c",
            if allow_file {
                "protocol.file.allow=always"
            } else {
                "protocol.file.allow=never"
            },
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-auto-maintenance",
            "--no-recurse-submodules",
            "origin",
        ])
        .arg(format!("refs/pull/{number}/head"));
    let output = timed_output(command)?;
    require_success(&output, "fetch the pull request commit")
}

pub(super) fn git(repository: &Path, args: &[&str], filters: &[String]) -> Result<Output, String> {
    let mut command = git_command_without_dirs(repository, filters);
    command.args(args);
    timed_output(command)
}

pub(in crate::automations) fn checkout_is_clean(checkout: &Path) -> Result<bool, String> {
    // Discovery and status share one cancellable preflight budget.
    let deadline = Some(Instant::now() + PREFLIGHT_TIMEOUT);
    let filters = read_filters(checkout, deadline)?;
    let mut command = git_command_without_dirs(checkout, &filters);
    command.args(CHECKOUT_STATUS);
    let output = run_git(command, deadline)?;
    require_success(&output, "verify the read-only checkout")?;
    Ok(output.stdout.is_empty())
}

pub(super) fn git_at(
    dirs: &RunDirs,
    cwd: &Path,
    args: &[&str],
    filters: &[String],
) -> Result<Output, String> {
    let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
    git_owned(dirs, cwd, &owned, filters)
}

pub(super) fn git_text(repository: &Path, args: &[&str]) -> Result<String, String> {
    let output = git(repository, args, &[])?;
    require_success(&output, "run Git")?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(super) fn git_text_at(dirs: &RunDirs, cwd: &Path, args: &[&str]) -> Result<String, String> {
    let output = git_at(dirs, cwd, args, &dirs.filters)?;
    require_success(&output, "run Git")?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(super) fn git_owned(
    dirs: &RunDirs,
    cwd: &Path,
    args: &[OsString],
    filters: &[String],
) -> Result<Output, String> {
    let mut command = git_command(dirs, cwd, filters);
    command.args(args);
    timed_output(command)
}

fn git_command_without_dirs(repository: &Path, filters: &[String]) -> Command {
    let dirs = RunDirs {
        run_dir: PathBuf::new(),
        checkout: PathBuf::new(),
        hooks: PathBuf::from(null_device()),
        home: env::temp_dir(),
        tmp: env::temp_dir(),
        empty_config: PathBuf::from(null_device()),
        empty_attributes: PathBuf::from(null_device()),
        filters: Vec::new(),
    };
    git_command(&dirs, repository, filters)
}

fn git_command(dirs: &RunDirs, cwd: &Path, filters: &[String]) -> Command {
    let mut command = Command::new("git");
    command
        .env_clear()
        .env(
            "PATH",
            super::super::process::sanitized_path(env::var_os("PATH"), cwd),
        )
        .env("HOME", &dirs.home)
        .env("TMPDIR", &dirs.tmp)
        .env("LANG", "C")
        .env("LC_ALL", "C")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .env("GIT_SEQUENCE_EDITOR", "true")
        .current_dir(cwd)
        .arg("--no-pager");
    if !dirs.empty_config.as_os_str().is_empty() {
        command
            .env("GIT_CONFIG_GLOBAL", &dirs.empty_config)
            .env("GIT_CONFIG_SYSTEM", &dirs.empty_config);
    }
    if !dirs.hooks.as_os_str().is_empty() {
        config(&mut command, "core.hooksPath", dirs.hooks.as_os_str());
    }
    if !dirs.empty_attributes.as_os_str().is_empty() {
        config(
            &mut command,
            "core.attributesFile",
            dirs.empty_attributes.as_os_str(),
        );
    }
    for (key, value) in [
        ("core.fsmonitor", "false"),
        ("core.sparseCheckout", "false"),
        ("core.sparseCheckoutCone", "false"),
        ("submodule.recurse", "false"),
        ("gc.auto", "0"),
        ("maintenance.auto", "false"),
        ("advice.detachedHead", "false"),
        ("protocol.file.allow", "never"),
        ("core.symlinks", "true"),
    ] {
        command.arg("-c").arg(format!("{key}={value}"));
    }
    for driver in filters {
        for field in ["process", "smudge", "clean"] {
            config_value(&mut command, &format!("filter.{driver}.{field}"), "");
        }
        config_value(&mut command, &format!("filter.{driver}.required"), "false");
    }
    command
}

fn null_device() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

fn config(command: &mut Command, key: &str, value: &OsStr) {
    let mut setting = OsString::from(key);
    setting.push("=");
    setting.push(value);
    command.arg("-c").arg(setting);
}

fn config_value(command: &mut Command, key: &str, value: &str) {
    command.arg("-c").arg(format!("{key}={value}"));
}

fn timed_output(command: Command) -> Result<Output, String> {
    run_git(command, None)
}

fn run_git(mut command: Command, preflight: Option<Instant>) -> Result<Output, String> {
    // Ordinary Git operations include cleanup, which must run even after cancellation.
    let cancelled = || preflight.is_some() && cancellation::requested();
    if cancelled() {
        return Err("Cancelled".into());
    }
    if preflight.is_some_and(|deadline| Instant::now() >= deadline) {
        return Err("Git operation timed out.".into());
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not run Git: {error}"))?;
    let process_group = child.id() as i32;
    let Some(stdout) = child.stdout.take() else {
        terminate_git(&mut child, process_group);
        return Err("Git stdout was not piped.".into());
    };
    let Some(stderr) = child.stderr.take() else {
        terminate_git(&mut child, process_group);
        return Err("Git stderr was not piped.".into());
    };
    let (stdout_sender, stdout_receiver) = mpsc::channel();
    let stdout_reader = thread::Builder::new()
        .name("caelum-automation-git-stdout".into())
        .spawn(move || {
            let _ = stdout_sender.send(read_capped(stdout, GIT_STDOUT_LIMIT));
        });
    let stdout_reader = match stdout_reader {
        Ok(reader) => reader,
        Err(error) => {
            terminate_git(&mut child, process_group);
            return Err(format!("Could not read Git output: {error}"));
        }
    };
    let (stderr_sender, stderr_receiver) = mpsc::channel();
    let stderr_reader = thread::Builder::new()
        .name("caelum-automation-git-stderr".into())
        .spawn(move || {
            let _ = stderr_sender.send(read_capped(stderr, GIT_STDERR_LIMIT));
        });
    let stderr_reader = match stderr_reader {
        Ok(reader) => reader,
        Err(error) => {
            drop(stdout_reader);
            terminate_git(&mut child, process_group);
            return Err(format!("Could not read Git errors: {error}"));
        }
    };
    let deadline = preflight.unwrap_or_else(|| Instant::now() + GIT_TIMEOUT);
    // Local probes often finish in a millisecond. Back off for a long fetch.
    let mut delay = Duration::from_micros(400);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if cancelled() => {
                terminate_git(&mut child, process_group);
                return Err("Cancelled".into());
            }
            Ok(None) if Instant::now() >= deadline => break None,
            Ok(None) => {
                thread::sleep(delay.min(deadline.saturating_duration_since(Instant::now())));
                delay = (delay * 2).min(Duration::from_millis(25));
            }
            Err(error) => {
                terminate_git(&mut child, process_group);
                return Err(format!("Could not wait for Git: {error}"));
            }
        }
    };
    if status.is_none() {
        terminate_git(&mut child, process_group);
    }
    let _ = child.wait();
    kill_process_group(process_group);
    let grace = || {
        preflight.map_or(GIT_READER_GRACE, |end| {
            GIT_READER_GRACE.min(end.saturating_duration_since(Instant::now()))
        })
    };
    let (stdout, stdout_truncated) = stdout_receiver
        .recv_timeout(grace())
        .map_err(|_| "Could not collect Git output.")??;
    let (stderr, _) = stderr_receiver
        .recv_timeout(grace())
        .map_err(|_| "Could not collect Git errors.")??;
    drop(stdout_reader);
    drop(stderr_reader);
    let Some(status) = status else {
        return Err("Git operation timed out.".into());
    };
    if stdout_truncated {
        return Err("Git output exceeded the automation limit.".into());
    }
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn read_capped(mut pipe: impl Read, limit: usize) -> Result<(Vec<u8>, bool), String> {
    let mut bytes = Vec::new();
    let mut truncated = false;
    let mut buffer = [0; 8192];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => break,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("Could not read Git output: {error}")),
            Ok(read) => {
                let remaining = limit.saturating_sub(bytes.len());
                if remaining > 0 {
                    bytes.extend_from_slice(&buffer[..read.min(remaining)]);
                }
                if read > remaining {
                    truncated = true;
                }
            }
        }
    }
    Ok((bytes, truncated))
}

fn terminate_git(child: &mut Child, process_group: i32) {
    kill_process_group(process_group);
    let _ = child.kill();
    let _ = child.wait();
}

pub(super) fn require_success(output: &Output, action: &str) -> Result<(), String> {
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("Could not {action}: {}", stderr(output)))
    }
}

pub(super) fn stderr(output: &Output) -> String {
    let value = String::from_utf8_lossy(&output.stderr);
    let value = value.trim();
    if value.is_empty() {
        "Git exited without an error message.".into()
    } else if value.len() <= GIT_OUTPUT_LIMIT {
        value.to_owned()
    } else {
        let mut end = GIT_OUTPUT_LIMIT;
        while end > 0 && !value.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &value[..end])
    }
}

pub(super) use crate::test_support::TestDirectory as TempDirectory;
#[cfg(unix)]
use std::{
    path::Path,
    process::{Command, Output},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

mod engine;
mod store;

#[cfg(unix)]
pub(super) fn git_command(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(directory)
        .args(["-c", "core.excludesFile=/dev/null"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

#[cfg(unix)]
pub(super) fn git_output(directory: &Path, args: &[&str]) -> Output {
    let output = git_command(directory).args(args).output().expect("run Git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

impl TempDirectory {
    pub fn path(&self) -> &std::path::Path {
        self.0.as_path()
    }

    pub fn database(&self) -> PathBuf {
        self.path().join("automations.sqlite3")
    }
}

pub(super) fn wait_until(label: &str, timeout: Duration, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if check() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {label}");
}

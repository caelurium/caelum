use std::{
    ffi::OsStr,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

pub(crate) struct TestDirectory(pub(crate) PathBuf);

impl TestDirectory {
    pub(crate) fn new(label: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix(&format!("caelum-{label}-"))
            .tempdir()
            .expect("create test directory");
        Self(dir.keep())
    }

    pub(crate) fn storage(label: &str) -> Self {
        Self(storage_dir(label).keep())
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn checked_git(command: &mut Command, args: &[&str]) -> Output {
    // Git before 2.32 ignores GIT_CONFIG_GLOBAL.
    let output = command
        .args(["-c", "commit.gpgSign=false"])
        .args(args)
        .output()
        .expect("run Git in test");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

pub(crate) fn git(directory: &Path, args: &[&str]) -> Output {
    checked_git(Command::new("git").arg("-C").arg(directory), args)
}

pub(crate) fn isolated_git(directory: impl AsRef<Path>, args: &[&str]) -> Output {
    checked_git(
        Command::new("git")
            .current_dir(directory)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.com"),
        args,
    )
}

pub(crate) fn isolated_git_text(directory: &Path, args: &[&str]) -> String {
    String::from_utf8(isolated_git(directory, args).stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
fn fixture_commit_bypasses_signing_without_changing_repository_config() {
    let dir = tempfile::tempdir().unwrap();
    isolated_git(&dir, &["init", "-q"]);
    git(dir.path(), &["config", "commit.gpgSign", "true"]);
    git(dir.path(), &["config", "gpg.program", "./missing-signer"]);
    isolated_git(&dir, &["commit", "--allow-empty", "-m", "fixture"]);
    assert_eq!(
        isolated_git_text(dir.path(), &["config", "--local", "commit.gpgSign"]),
        "true"
    );
}

/// Keep real files, locking, journals and reopen behavior without making short
/// actor deadlines depend on unrelated disk flushes on shared Linux builders.
pub(crate) fn storage_dir(label: &str) -> tempfile::TempDir {
    let mut builder = tempfile::Builder::new();
    builder.prefix(label);
    #[cfg(target_os = "linux")]
    if let Ok(directory) = builder.tempdir_in("/dev/shm") {
        return directory;
    }
    builder.tempdir().expect("create storage test directory")
}

#[cfg(unix)]
pub(crate) fn write_executable(path: &Path, contents: impl AsRef<[u8]>) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "write-fixture"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("start executable fixture writer");
    writer
        .stdin
        .take()
        .expect("piped fixture input")
        .write_all(contents.as_ref())
        .expect("write executable fixture");
    assert!(
        writer.wait().expect("wait for fixture writer").success(),
        "could not create executable fixture {}",
        path.display()
    );
}

pub(crate) fn spock(trace: &[serde_json::Value], spec: &str, args: &[&str]) {
    run_spock(
        std::env::var_os("SPOCK_BIN").as_deref(),
        std::env::var_os("PATH").as_deref(),
        trace,
        spec,
        args,
    );
}

fn run_spock(
    configured: Option<&OsStr>,
    path: Option<&OsStr>,
    trace: &[serde_json::Value],
    spec: &str,
    args: &[&str],
) {
    let binary = configured.unwrap_or_else(|| OsStr::new("spock"));
    let spec = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../specs")
        .join(spec);
    let mut command = Command::new(binary);
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let mut child = match command
        .arg("trace")
        .arg(spec)
        .args(["-", "--model"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        // A missing script interpreter also produces NotFound.
        Err(e)
            if configured.is_none()
                && e.kind() == std::io::ErrorKind::NotFound
                && !path.is_some_and(spock_on_path) =>
        {
            return
        }
        Err(e) => panic!("failed to launch {binary:?}: {e}"),
    };
    let jsonl = trace
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(jsonl.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "spock trace failed (exit {:?}):\n{}\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn spock_on_path(path: &OsStr) -> bool {
    let name = if cfg!(windows) { "spock.exe" } else { "spock" };
    std::env::split_paths(path).any(|dir| dir.join(name).symlink_metadata().is_ok())
}

#[test]
#[should_panic(expected = "failed to launch")]
fn missing_explicit_spock_binary_fails_conformance() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("spock");
    run_spock(
        Some(missing.as_os_str()),
        None,
        &[],
        "opencode_inbox.spock",
        &["small"],
    );
}

#[cfg(unix)]
#[test]
fn absent_optional_spock_skips_conformance() {
    let dir = tempfile::tempdir().unwrap();
    run_spock(
        None,
        Some(dir.path().as_os_str()),
        &[],
        "opencode_inbox.spock",
        &["small"],
    );
}

#[cfg(unix)]
#[test]
#[should_panic(expected = "failed to launch")]
fn broken_spock_interpreter_on_path_fails_conformance() {
    let dir = tempfile::tempdir().unwrap();
    write_executable(&dir.path().join("spock"), "#!/missing/interpreter\n");
    run_spock(
        None,
        Some(dir.path().as_os_str()),
        &[],
        "opencode_inbox.spock",
        &["small"],
    );
}

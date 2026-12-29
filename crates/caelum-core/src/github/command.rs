//! Local `gh` discovery, non-interactive command setup and bounded output.
use super::{Gh, GitHubError};
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

pub(super) fn gh_executable() -> &'static Path {
    static CACHED: OnceLock<PathBuf> = OnceLock::new();
    CACHED.get_or_init(|| {
        let name = if cfg!(windows) { "gh.exe" } else { "gh" };
        let path = env::var_os("PATH");
        let home = env::var_os("HOME").map(PathBuf::from);
        let user_bins = home
            .iter()
            .flat_map(|home| [home.join(".local/bin"), home.join(".nix-profile/bin")]);
        let system_bins = [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/run/current-system/sw/bin",
        ];
        path.iter()
            .flat_map(env::split_paths)
            .chain(user_bins)
            .chain(system_bins.map(PathBuf::from))
            .map(|directory| directory.join(name))
            .find(|path| {
                let Ok(metadata) = fs::metadata(path) else {
                    return false;
                };
                if !metadata.is_file() {
                    return false;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    metadata.permissions().mode() & 0o111 != 0
                }
                #[cfg(not(unix))]
                {
                    true
                }
            })
            .unwrap_or_else(|| PathBuf::from(name))
    })
}

pub(super) fn github_command(executable: &(impl Gh + ?Sized), project_path: &Path) -> Command {
    let mut command = Command::new(executable.program());
    command
        .current_dir(project_path)
        .stdin(Stdio::null())
        .env_remove("GH_REPO")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_PAGER", "cat")
        .env("GH_SPINNER_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1");
    command
}

fn read(pipe: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "GitHub response exceeds 1 MiB",
        ));
    }
    Ok(bytes)
}

pub(super) fn checked_output(
    mut command: Command,
    timeout: Duration,
    tail: Option<usize>,
) -> Result<Vec<u8>, GitHubError> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let stdout = thread::spawn(move || {
        let Some(limit) = tail else {
            return read(stdout);
        };
        let mut kept = Vec::new();
        let mut buffer = [0; 8192];
        loop {
            let n = stdout.read(&mut buffer)?;
            if n == 0 {
                return Ok(kept);
            }
            kept.extend_from_slice(&buffer[..n]);
            kept.drain(..kept.len().saturating_sub(limit));
        }
    });
    let stderr = thread::spawn(move || read(stderr));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                break Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "GitHub request timed out",
                ))
            }
            Err(error) => break Err(error),
        }
    };
    if status.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let stdout = stdout
        .join()
        .map_err(|_| io::Error::other("GitHub stdout reader failed"))?;
    let stderr = stderr
        .join()
        .map_err(|_| io::Error::other("GitHub stderr reader failed"))?;
    let status = status?;
    let stdout = stdout?;
    let stderr = stderr?;
    if !status.success() {
        return Err(GitHubError::Command(
            String::from_utf8_lossy(&stderr).trim().to_owned(),
        ));
    }
    Ok(stdout)
}

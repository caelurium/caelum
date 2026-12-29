use std::{
    borrow::Cow,
    fs,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    process::Stdio,
    time::UNIX_EPOCH,
};

use caelum_protocol::{GitFileStatus, GitRepositoryStatus};

use super::{
    command_error, paths::project_relative_prefix, require_success, GitClient, GitError, Project,
};

pub(crate) const PORCELAIN_STATUS_ARGS: &[&str] = &[
    "status",
    "--porcelain=v2",
    "-z",
    "--untracked-files=all",
    "--no-renames",
];
const READ_STATUS: &str = "read working-tree status";

impl GitClient {
    pub fn repository_status(
        &self,
        project_path: impl AsRef<Path>,
    ) -> Result<GitRepositoryStatus, GitError> {
        let project = Project::open(project_path)?;
        match self.repository_root(&project)? {
            Some(root) => self.status_in(&project, &root),
            None => Ok(GitRepositoryStatus {
                project_path: project.path().to_string_lossy().into_owned(),
                repository_root: None,
                branch: None,
                changes: Vec::new(),
            }),
        }
    }

    pub(super) fn status_in(
        &self,
        project: &Project,
        root: &Path,
    ) -> Result<GitRepositoryStatus, GitError> {
        let prefix = project_relative_prefix(project, root)?;
        let mut command = self.command(root);
        command
            .args(PORCELAIN_STATUS_ARGS)
            .args(["--branch", "--no-ahead-behind"]);
        if !prefix.as_os_str().is_empty() {
            command.arg("--").arg(prefix);
        }
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| self.unavailable(e))?;
        let stdout = child.stdout.take().expect("piped status output");
        let mut changes = Vec::new();
        let mut absolute = PathBuf::new();
        // Drain stderr concurrently so Git can keep writing while we stat each path.
        let branch = std::thread::scope(|scope| {
            let done = scope.spawn(move || child.wait_with_output());
            let mut stdout = BufReader::new(stdout);
            let parsed = read_status(&mut stdout, |change| {
                let path = change.project_path(prefix)?;
                absolute.clear();
                absolute.push(project.path());
                absolute.push(path);
                changes.push(change.status(path, fs::symlink_metadata(&absolute).ok()));
                Ok(())
            });
            if parsed.is_err() {
                // Preserve Git's exit status and diagnostics on malformed output.
                let _ = io::copy(&mut stdout, &mut io::sink());
            }
            drop(stdout);
            let output = done
                .join()
                .expect("status worker panicked")
                .map_err(|e| self.unavailable(e))?;
            require_success(&output, READ_STATUS)?;
            parsed
        })?;
        Ok(GitRepositoryStatus {
            project_path: project.path().to_string_lossy().into_owned(),
            repository_root: Some(root.to_string_lossy().into_owned()),
            branch,
            changes,
        })
    }

    pub(super) fn file_status(
        &self,
        root: &Path,
        prefix: &Path,
        git_path: &Path,
        file_path: &str,
    ) -> Result<[u8; 2], GitError> {
        let output = self
            .command(root)
            .args(PORCELAIN_STATUS_ARGS)
            .arg("--")
            .arg(git_path)
            .output()
            .map_err(|e| self.unavailable(e))?;
        require_success(&output, READ_STATUS)?;
        let mut codes = None;
        read_status(&output.stdout[..], |change| {
            if codes.is_none() && change.project_path(prefix)? == file_path {
                codes = Some(change.xy);
            }
            Ok(())
        })?;
        codes.ok_or_else(|| GitError::NotChanged(file_path.to_owned()))
    }
}

pub(crate) fn parse_status(output: &[u8]) -> Result<Vec<GitFileStatus>, GitError> {
    let mut changes = Vec::new();
    read_status(output, |change| {
        changes.push(change.status(&change.path, None));
        Ok(())
    })?;
    Ok(changes)
}

fn read_status(
    mut input: impl BufRead,
    mut visit: impl FnMut(Change<'_>) -> Result<(), GitError>,
) -> Result<Option<String>, GitError> {
    let mut branch = None;
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let len = input
            .read_until(0, &mut buffer)
            .map_err(|e| command_error(READ_STATUS, e.to_string()))?;
        if len == 0 {
            return Ok(branch);
        }
        let record = buffer.strip_suffix(&[0]).ok_or(GitError::MalformedStatus)?;
        if let Some(header) = record.strip_prefix(b"# ") {
            if let Some(head) = header.strip_prefix(b"branch.head ") {
                let name = String::from_utf8_lossy(head);
                let name = name.trim();
                if !name.is_empty() && name != "(detached)" {
                    branch = Some(name.to_owned());
                }
            }
        } else {
            visit(Change::parse(record)?)?;
        }
    }
}

struct Change<'a> {
    xy: [u8; 2],
    path: Cow<'a, str>,
    revision: &'a [u8],
}

impl<'a> Change<'a> {
    fn parse(record: &'a [u8]) -> Result<Self, GitError> {
        let (xy, path) = match record {
            [b'?', b' ', path @ ..] => (*b"??", path),
            [kind @ (b'1' | b'u'), ..] => {
                // Ordinary and unmerged records have 8 and 10 fields before
                // the path. The remaining bytes, including spaces, are literal.
                let count = if *kind == b'1' { 9 } else { 11 };
                let mut fields = record.splitn(count, |&byte| byte == b' ');
                let xy = fields
                    .nth(1)
                    .and_then(|s| s.try_into().ok())
                    .ok_or(GitError::MalformedStatus)?;
                let path = fields.nth(count - 3).ok_or(GitError::MalformedStatus)?;
                (xy, path)
            }
            _ => return Err(GitError::MalformedStatus),
        };
        if path.is_empty() {
            return Err(GitError::MalformedStatus);
        }
        Ok(Self {
            xy: xy.map(|b| if b == b'.' { b' ' } else { b }),
            path: String::from_utf8_lossy(path),
            revision: &record[..record.len() - path.len()],
        })
    }

    fn project_path(&self, prefix: &Path) -> Result<&str, GitError> {
        let path = self.path.trim_end_matches('/');
        if prefix.as_os_str().is_empty() {
            return Ok(path);
        }
        Path::new(path)
            .strip_prefix(prefix)
            .ok()
            .and_then(Path::to_str)
            .ok_or_else(|| GitError::OutsideProject(self.path.to_string()))
    }

    fn status(&self, path: &str, metadata: Option<fs::Metadata>) -> GitFileStatus {
        let revision = String::from_utf8_lossy(self.revision);
        let (modified_at, revision) = if let Some(metadata) = metadata {
            let modified_at = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|time| time.as_nanos().to_string());
            let stamp = modified_at.as_deref().unwrap_or("-");
            let revision = format!("{revision} {stamp} {}", metadata.len());
            (modified_at, revision)
        } else {
            (None, revision.into_owned())
        };
        GitFileStatus {
            index_status: char::from(self.xy[0]).to_string(),
            worktree_status: char::from(self.xy[1]).to_string(),
            path: path.to_owned(),
            modified_at,
            revision,
        }
    }
}

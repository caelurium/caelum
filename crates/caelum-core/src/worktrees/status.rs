use std::path::Path;

use caelum_protocol::WorktreeLifecycleFlag;

use super::{command::git, WorktreeError};

/// Keep the exact NUL-delimited status for manual discard confirmation.
#[derive(Hash)]
pub(super) struct Status(Vec<u8>);

impl Status {
    pub(super) fn inspect(path: &Path) -> Result<Self, WorktreeError> {
        // `matching` collapses explicitly ignored directories, hiding new files
        // inside them. Traditional mode with -uall lists individual paths.
        let output = git(
            path,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--no-renames",
                "--untracked-files=all",
                "--ignored=traditional",
                "--ignore-submodules=none",
            ],
        )?;
        // Git can return success with a warning about an unreadable directory.
        if !output.status.success() || !output.stderr.is_empty() {
            return Err(WorktreeError::Git(
                "Could not inspect all changes and ignored paths.".into(),
            ));
        }
        Ok(Self(output.stdout))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn records(&self) -> impl Iterator<Item = &[u8]> {
        self.0.split(|b| *b == 0).filter(|r| !r.is_empty())
    }

    pub(super) fn dirty(&self) -> bool {
        self.records().any(|record| !record.starts_with(b"! "))
    }

    pub(super) fn affected_paths(&self) -> Result<Vec<String>, WorktreeError> {
        self.records()
            .map(|record| {
                // Porcelain v2 with renames disabled: ordinary, unmerged,
                // untracked or ignored. The final field may itself contain spaces.
                let fields = match record[0] {
                    b'1' => 8,
                    b'u' => 10,
                    b'?' | b'!' => 1,
                    _ => return Err(WorktreeError::InvalidPath),
                };
                let name = record
                    .splitn(fields + 1, |b| *b == b' ')
                    .nth(fields)
                    .ok_or(WorktreeError::InvalidPath)?;
                Ok(match std::str::from_utf8(name) {
                    Ok(name) if !name.contains(char::is_control) => name.to_owned(),
                    Ok(name) => format!("{name:?}"),
                    Err(_) => name.escape_ascii().to_string(),
                })
            })
            .collect()
    }

    pub(super) fn ignored(
        &self,
        path: &Path,
    ) -> Result<Option<WorktreeLifecycleFlag>, WorktreeError> {
        let mut ignored = self
            .records()
            .filter_map(|r| r.strip_prefix(b"! "))
            .peekable();
        if ignored.peek().is_none() {
            return Ok(None);
        }
        // Only the user's local repository config can opt in, never a file
        // from the checked-out branch, a global setting or an include.
        let config = git(
            path,
            &[
                "config",
                "--local",
                "--no-includes",
                "-z",
                "--get-all",
                "caelum.disposablePath",
            ],
        )?;
        if !config.stderr.is_empty() || !matches!(config.status.code(), Some(0 | 1)) {
            return Err(WorktreeError::Git(
                "Could not verify disposable paths.".into(),
            ));
        }
        let rules: Vec<_> = config
            .stdout
            .split(|b| *b == 0)
            .filter(|r| !r.is_empty())
            .collect();
        let disposable = ignored.all(|file| {
            // A remaining directory record (e.g. a nested Git repository)
            // has not been enumerated. Never infer approval for its contents.
            !file.ends_with(b"/")
                && rules
                    .iter()
                    .any(|rule| file == *rule || (rule.ends_with(b"/") && file.starts_with(rule)))
        });
        Ok(Some(if disposable {
            WorktreeLifecycleFlag::DisposableIgnored
        } else {
            WorktreeLifecycleFlag::Ignored
        }))
    }
}

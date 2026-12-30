use std::{fs, path::Path, time::UNIX_EPOCH};

use caelum_protocol::{GitFileStatus, GitRepositoryStatus};

use super::{
    paths::{git_path_string, project_relative_prefix},
    GitClient, GitError, Project,
};

pub(crate) const PORCELAIN_STATUS_ARGS: &[&str] = &[
    "status",
    "--porcelain=v2",
    "-z",
    "--untracked-files=all",
    "--no-renames",
];

impl GitClient {
    pub fn repository_status(
        &self,
        project_path: impl AsRef<Path>,
    ) -> Result<GitRepositoryStatus, GitError> {
        let project = Project::open(project_path)?;
        let Some(repository_root) = self.repository_root(&project)? else {
            return Ok(GitRepositoryStatus {
                project_path: project.path().to_string_lossy().into_owned(),
                repository_root: None,
                branch: None,
                changes: Vec::new(),
            });
        };

        let (branch, changes) = self.project_status_with_branch(&project, &repository_root)?;
        Ok(GitRepositoryStatus {
            project_path: project.path().to_string_lossy().into_owned(),
            repository_root: Some(repository_root.to_string_lossy().into_owned()),
            branch,
            changes,
        })
    }

    fn project_status_with_branch(
        &self,
        project: &Project,
        repository_root: &Path,
    ) -> Result<(Option<String>, Vec<GitFileStatus>), GitError> {
        let repository_project = Project::open(repository_root)?;
        let project_prefix = project_relative_prefix(project, repository_root)?;
        let scope = git_path_string(&project_prefix);
        let scoped = ["--branch", "--", &scope];
        let (branch, mut changes) = self.read_status(
            &repository_project,
            if scope.is_empty() {
                &["--branch"]
            } else {
                &scoped
            },
        )?;
        for change in &mut changes {
            change.path = project_status_path(&change.path, &project_prefix)?;
            if let Ok(metadata) = fs::symlink_metadata(project.path().join(&change.path)) {
                change.modified_at = metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|time| time.as_nanos().to_string());
                change.revision = format!(
                    "{} {} {}",
                    change.revision,
                    change.modified_at.as_deref().unwrap_or("-"),
                    metadata.len()
                );
            }
        }
        Ok((branch, changes))
    }

    pub(super) fn file_status_change(
        &self,
        repository_project: &Project,
        project_prefix: &Path,
        git_path: &str,
        file_path: &str,
    ) -> Result<Option<GitFileStatus>, GitError> {
        let (_, changes) = self.read_status(repository_project, &["--", git_path])?;
        for mut change in changes {
            change.path = project_status_path(&change.path, project_prefix)?;
            if change.path == file_path {
                return Ok(Some(change));
            }
        }
        Ok(None)
    }

    fn read_status(
        &self,
        repository: &Project,
        extra: &[&str],
    ) -> Result<(Option<String>, Vec<GitFileStatus>), GitError> {
        let args = [PORCELAIN_STATUS_ARGS, extra].concat();
        let output = self.run(repository, &args)?;
        self.require_success(&output, "read working-tree status")?;
        parse_status_with_branch(&output.stdout)
    }
}

fn project_status_path(path: &str, project_prefix: &Path) -> Result<String, GitError> {
    Path::new(path)
        .strip_prefix(project_prefix)
        .map(git_path_string)
        .map_err(|_| GitError::OutsideProject(path.to_owned()))
}

pub(crate) fn parse_status(output: &[u8]) -> Result<Vec<GitFileStatus>, GitError> {
    parse_status_with_branch(output).map(|(_, changes)| changes)
}

fn parse_status_with_branch(
    output: &[u8],
) -> Result<(Option<String>, Vec<GitFileStatus>), GitError> {
    let mut branch = None;
    let mut changes = Vec::new();
    let mut offset = 0;
    while offset < output.len() {
        let end = output[offset..]
            .iter()
            .position(|byte| *byte == 0)
            .map(|position| offset + position)
            .ok_or(GitError::MalformedStatus)?;
        let record = &output[offset..end];
        if record.starts_with(b"# ") {
            if let Some(head) = record.strip_prefix(b"# branch.head ") {
                let name = String::from_utf8_lossy(head).trim().to_owned();
                if !name.is_empty() && name != "(detached)" {
                    branch = Some(name);
                }
            }
            offset = end + 1;
            continue;
        }

        let (xy, path) = match record.first() {
            Some(b'?') if record.starts_with(b"? ") => (&b"??"[..], &record[2..]),
            Some(b'1' | b'u') => {
                let fields = record
                    .splitn(if record[0] == b'1' { 9 } else { 11 }, |byte| *byte == b' ')
                    .collect::<Vec<_>>();
                if fields.len() != if record[0] == b'1' { 9 } else { 11 } {
                    return Err(GitError::MalformedStatus);
                }
                (fields[1], *fields.last().ok_or(GitError::MalformedStatus)?)
            }
            _ => return Err(GitError::MalformedStatus),
        };
        if xy.len() != 2 || path.is_empty() {
            return Err(GitError::MalformedStatus);
        }
        let status = |byte| if byte == b'.' { ' ' } else { char::from(byte) }.to_string();
        changes.push(GitFileStatus {
            index_status: status(xy[0]),
            worktree_status: status(xy[1]),
            path: String::from_utf8_lossy(path).into_owned(),
            modified_at: None,
            revision: String::from_utf8_lossy(&record[..record.len() - path.len()]).into_owned(),
        });
        offset = end + 1;
    }
    Ok((branch, changes))
}

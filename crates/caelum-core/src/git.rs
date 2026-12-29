use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use caelum_protocol::GitRepositoryStatus;
use thiserror::Error;

use crate::projects::{Project, ProjectError};

pub mod clone;
mod diff;
mod handoff;
mod paths;
pub(crate) mod repository;
mod status;
#[cfg(test)]
mod tests;

pub(crate) use status::{parse_status, PORCELAIN_STATUS_ARGS};

/// Git operations for projects opened in Caelum.
#[derive(Clone, Debug)]
pub struct GitClient {
    executable: OsString,
}

/// The checkout identity and its current branch, without reading file changes.
pub struct GitBranchContext {
    pub root: PathBuf,
    pub branch: Option<String>,
}

impl Default for GitClient {
    fn default() -> Self {
        Self::new()
    }
}

impl GitClient {
    pub fn new() -> Self {
        Self {
            executable: OsString::from("git"),
        }
    }

    #[cfg(test)]
    fn with_executable(executable: impl Into<OsString>) -> Self {
        Self {
            executable: executable.into(),
        }
    }

    pub fn branch_context(
        &self,
        project_path: impl AsRef<Path>,
    ) -> Result<Option<GitBranchContext>, GitError> {
        self.discover(&Project::open(project_path)?, true)
    }

    fn repository_root(&self, project: &Project) -> Result<Option<PathBuf>, GitError> {
        Ok(self.discover(project, false)?.map(|context| context.root))
    }

    fn discover(
        &self,
        project: &Project,
        with_branch: bool,
    ) -> Result<Option<GitBranchContext>, GitError> {
        let mut command = self.command(project.path());
        command.args(["rev-parse", "--show-toplevel"]);
        if with_branch {
            command.args(["--symbolic-full-name", "--verify", "--quiet", "HEAD"]);
        }
        let output = command.output().map_err(|e| self.unavailable(e))?;
        // An unborn HEAD fails verification but Git still prints the worktree root.
        let unborn = with_branch && output.status.code() == Some(1) && !output.stdout.is_empty();
        if !output.status.success() && !unborn {
            let message = String::from_utf8_lossy(&output.stderr);
            if message.contains("not a git repository") {
                return Ok(None);
            }
            return Err(command_error(
                "detect repository root",
                message.trim().into(),
            ));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let top = stdout.strip_suffix('\n').unwrap_or(&stdout);
        // Only the final line is a ref: the root itself may contain newlines.
        let (top, branch) = if with_branch {
            match top.rsplit_once('\n') {
                Some((root, "HEAD")) if !unborn => (root, None),
                Some((root, name)) if !unborn && name.starts_with("refs/heads/") => {
                    (root, Some(name["refs/heads/".len()..].to_owned()))
                }
                _ => {
                    let output = self.run(project.path(), &["branch", "--show-current"])?;
                    require_success(&output, "read current branch")?;
                    let name = String::from_utf8_lossy(&output.stdout);
                    (
                        top,
                        (!name.trim().is_empty()).then(|| name.trim().to_owned()),
                    )
                }
            }
        } else {
            (top, None)
        };
        let path = PathBuf::from(top);
        let root = if path == project.path() {
            path
        } else {
            let root = path
                .canonicalize()
                .map_err(|source| GitError::ResolvePath { path, source })?;
            paths::project_relative_prefix(project, &root)?;
            root
        };
        Ok(Some(GitBranchContext { root, branch }))
    }

    pub fn recent_commits(&self, path: &str) -> Result<Vec<String>, GitError> {
        let project = Project::open(path)?;
        let output = self.run(project.path(), &["log", "-5", "--format=%h %s", "--", "."])?;
        require_success(&output, "read project commits")?;
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::to_owned)
            .collect())
    }

    pub fn switch_branch(
        &self,
        project_path: impl AsRef<Path>,
        branch: &str,
    ) -> Result<GitRepositoryStatus, GitError> {
        let project = Project::open(project_path)?;
        let branch = branch.trim();
        if branch.is_empty() || branch.starts_with('-') {
            return Err(command_error(
                "switch branch",
                format!("invalid branch name '{branch}'"),
            ));
        }
        let root = self
            .repository_root(&project)?
            .ok_or(GitError::NotRepository)?;
        let output = if self.needs_tracking(&root, branch)? {
            self.run(&root, &["switch", "--track", branch])?
        } else {
            self.run(&root, &["switch", branch])?
        };
        if !output.status.success()
            && String::from_utf8_lossy(&output.stderr).contains(
                "Your local changes to the following files would be overwritten by checkout:",
            )
        {
            return Err(GitError::LocalChangesBlockSwitch(branch.to_owned()));
        }
        require_success(&output, "switch branch")?;
        if root == project.path() {
            self.status_in(&project, &root)
        } else {
            // A switch can remove or replace the selected subdirectory.
            self.repository_status(project.path())
        }
    }

    fn needs_tracking(&self, root: &Path, branch: &str) -> Result<bool, GitError> {
        let local = format!("refs/heads/{branch}");
        let remote = format!("refs/remotes/{branch}");
        let output = self.run(
            root,
            &["for-each-ref", "--format=%(refname)", &local, &remote],
        )?;
        let mut tracking = false;
        // A ref pattern also matches descendants; only exact names count here.
        for name in output.stdout.split(|&b| b == b'\n') {
            if name == local.as_bytes() {
                return Ok(false);
            }
            tracking |= name == remote.as_bytes();
        }
        Ok(output.status.success() && tracking)
    }

    pub(crate) fn github_origin(&self, path: &str) -> Result<String, String> {
        let project = Project::open(path).map_err(|e| e.to_string())?;
        self.run(project.path(), &["remote", "get-url", "origin"])
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| crate::remote::github_slug(&String::from_utf8_lossy(&o.stdout)))
            .ok_or_else(|| "A GitHub origin is required to open this project on Boat".into())
    }

    fn command(&self, directory: &Path) -> Command {
        let mut command = Command::new(&self.executable);
        command
            .arg("-C")
            .arg(directory)
            .arg("--literal-pathspecs")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("LC_ALL", "C");
        command
    }

    fn run(&self, directory: &Path, args: &[&str]) -> Result<Output, GitError> {
        self.command(directory)
            .args(args)
            .output()
            .map_err(|e| self.unavailable(e))
    }

    fn unavailable(&self, source: std::io::Error) -> GitError {
        GitError::Unavailable {
            executable: self.executable.clone(),
            source,
        }
    }
}

fn require_success(output: &Output, operation: &'static str) -> Result<(), GitError> {
    if output.status.success() {
        Ok(())
    } else {
        Err(command_error(
            operation,
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

fn command_error(operation: &'static str, message: String) -> GitError {
    GitError::CommandFailed {
        operation,
        message: if message.is_empty() {
            "Git exited unsuccessfully without an error message".to_owned()
        } else {
            message
        },
    }
}

#[derive(Debug, Error)]
pub enum GitError {
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("Git is unavailable at '{executable:?}': {source}")]
    Unavailable {
        executable: OsString,
        #[source]
        source: std::io::Error,
    },
    #[error("Git could not {operation}: {message}")]
    CommandFailed {
        operation: &'static str,
        message: String,
    },
    #[error("Commit or stash your changes before switching to {0}.")]
    LocalChangesBlockSwitch(String),
    #[error("the selected folder is not inside a Git repository")]
    NotRepository,
    #[error("'{0}' is not a changed file in this project")]
    NotChanged(String),
    #[error("invalid project-relative Git path '{0}'")]
    InvalidPath(String),
    #[error("'{0}' is not a file")]
    NotAFile(String),
    #[error("Git path '{0}' resolves outside the selected project")]
    OutsideProject(String),
    #[error("could not resolve Git path '{path}': {source}")]
    ResolvePath {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Git returned malformed porcelain status data")]
    MalformedStatus,
}

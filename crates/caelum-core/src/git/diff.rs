use std::path::Path;

use caelum_protocol::GitFileDiff;

use super::{
    command_error, output_text,
    paths::{
        git_path_string, project_relative_prefix, validate_project_relative_path,
        validate_scoped_file,
    },
    GitClient, GitError, Project,
};

/// Local and VM workspaces use the same literal pathspecs and exit conventions.
#[derive(Clone, Copy)]
pub(crate) enum DiffKind {
    Staged,
    Unstaged,
    Untracked,
}

impl DiffKind {
    pub(crate) fn args(self, path: &str) -> Vec<&str> {
        let mut args = Vec::with_capacity(8);
        args.push("diff");
        match self {
            Self::Staged => args.push("--cached"),
            Self::Unstaged => {}
            Self::Untracked => args.push("--no-index"),
        }
        args.extend(["--no-ext-diff", "--no-textconv", "--color=never", "--"]);
        if matches!(self, Self::Untracked) {
            args.push("/dev/null");
        }
        args.push(path);
        args
    }

    pub(crate) fn exit_codes(self) -> &'static [i32] {
        match self {
            // --no-index reports differences with status 1.
            Self::Untracked => &[0, 1],
            _ => &[0],
        }
    }
}

impl GitClient {
    pub fn file_diff(
        &self,
        project_path: impl AsRef<Path>,
        file_path: &str,
    ) -> Result<GitFileDiff, GitError> {
        let project = Project::open(project_path)?;
        let relative_path = validate_project_relative_path(file_path)?;
        validate_scoped_file(&project, &relative_path)?;

        let repository_root = self
            .repository_root(&project)?
            .ok_or(GitError::NotRepository)?;
        let repository_project = Project::open(&repository_root)?;
        let project_prefix = project_relative_prefix(&project, &repository_root)?;
        let repository_relative_path = project_prefix.join(&relative_path);
        let git_path = git_path_string(&repository_relative_path);
        let change = self
            .file_status_change(&repository_project, &project_prefix, &git_path, file_path)?
            .ok_or_else(|| GitError::NotChanged(file_path.to_owned()))?;

        let read = |kind| self.diff_output(&repository_project, kind, &git_path);
        let tracked_change = |status: &str| !matches!(status, " " | "?");
        let (staged, unstaged) = match (
            tracked_change(&change.index_status),
            tracked_change(&change.worktree_status),
        ) {
            (true, true) => std::thread::scope(|scope| {
                let staged_handle = scope.spawn(|| read(DiffKind::Staged));
                let unstaged = read(DiffKind::Unstaged)?;
                let staged = staged_handle.join().expect("staged diff worker panicked")?;
                Ok::<_, GitError>((staged, unstaged))
            })?,
            (true, false) => (read(DiffKind::Staged)?, String::new()),
            (false, true) => (String::new(), read(DiffKind::Unstaged)?),
            (false, false) => Default::default(),
        };
        let untracked = if change.index_status == "?" && change.worktree_status == "?" {
            read(DiffKind::Untracked)?
        } else {
            String::new()
        };

        Ok(GitFileDiff {
            path: file_path.to_owned(),
            staged,
            unstaged,
            untracked,
        })
    }

    fn diff_output(
        &self,
        project: &Project,
        kind: DiffKind,
        file_path: &str,
    ) -> Result<String, GitError> {
        let output = self.run(project, &kind.args(file_path))?;
        if output
            .status
            .code()
            .is_some_and(|code| kind.exit_codes().contains(&code))
        {
            Ok(output_text(&output.stdout))
        } else {
            Err(command_error(
                match kind {
                    DiffKind::Untracked => "read untracked file diff",
                    _ => "read file diff",
                },
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ))
        }
    }
}

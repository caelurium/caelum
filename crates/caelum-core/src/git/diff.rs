use std::path::Path;

use caelum_protocol::GitFileDiff;

use super::{paths, require_success, GitClient, GitError, Project};

enum Diff {
    Staged,
    Unstaged,
    Untracked,
}

impl GitClient {
    pub fn file_diff(
        &self,
        project_path: impl AsRef<Path>,
        file_path: &str,
    ) -> Result<GitFileDiff, GitError> {
        let project = Project::open(project_path)?;
        paths::validate_scoped_file(&project, file_path)?;
        let root = self
            .repository_root(&project)?
            .ok_or(GitError::NotRepository)?;
        let prefix = paths::project_relative_prefix(&project, &root)?;
        let git_path = prefix.join(file_path);
        let [index, worktree] = self.file_status(&root, prefix, &git_path, file_path)?;
        let mut diff = GitFileDiff {
            path: file_path.to_owned(),
            staged: String::new(),
            unstaged: String::new(),
            untracked: String::new(),
        };
        let read = |kind| self.read_diff(&root, &git_path, kind);
        let changed = |code| !matches!(code, b' ' | b'?');
        match (changed(index), changed(worktree)) {
            (true, true) => std::thread::scope(|scope| {
                let staged = scope.spawn(|| read(Diff::Staged));
                diff.unstaged = read(Diff::Unstaged)?;
                diff.staged = staged.join().expect("staged diff worker panicked")?;
                Ok::<_, GitError>(())
            })?,
            (true, false) => diff.staged = read(Diff::Staged)?,
            (false, true) => diff.unstaged = read(Diff::Unstaged)?,
            (false, false) if [index, worktree] == *b"??" => {
                diff.untracked = read(Diff::Untracked)?
            }
            (false, false) => {}
        }
        Ok(diff)
    }

    fn read_diff(&self, root: &Path, path: &Path, kind: Diff) -> Result<String, GitError> {
        let mut command = self.command(root);
        command.args(["diff", "--no-ext-diff", "--no-textconv", "--color=never"]);
        match kind {
            Diff::Staged => command.args(["--cached", "--"]),
            Diff::Unstaged => command.arg("--"),
            Diff::Untracked => command.args([
                "--no-index",
                "--",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            ]),
        };
        let output = command
            .arg(path)
            .output()
            .map_err(|e| self.unavailable(e))?;
        if matches!(kind, Diff::Untracked) {
            // --no-index returns 1 when the two files differ.
            if output.status.code() != Some(1) {
                require_success(&output, "read untracked file diff")?;
            }
        } else {
            require_success(&output, "read file diff")?;
        }
        Ok(String::from_utf8(output.stdout)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    }
}

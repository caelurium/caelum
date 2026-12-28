//! Git on a personal machine owns both branch selection and the location of
//! linked worktrees. No local directory preference crosses the connection.
use super::Access;
use crate::{
    application::TaskReply,
    remote::{
        shell::{quote, quote_args},
        valid_root,
    },
};
use caelum_protocol::{GitWorktrees, ProjectInfo};
use std::collections::BTreeMap;

impl Access {
    /// A provider-reported path is only a hint. Require Git to list that
    /// exact worktree before inspecting it, including detached worktrees.
    pub(crate) async fn linked_worktree(&self, root: &str) -> Result<bool, String> {
        if !valid_root(root) || root == self.root {
            return Ok(false);
        }
        let listing = self
            .run(
                &format!("git -C {} worktree list --porcelain -z", quote(&self.root)),
                8 * 1024 * 1024,
                &[0],
            )
            .await?;
        if !listing
            .split(|&b| b == 0)
            .any(|field| field.strip_prefix(b"worktree ") == Some(root.as_bytes()))
        {
            return Ok(false);
        }
        // A prunable entry can refer to a missing or replaced directory.
        let script = format!(
            r#"set -eu
unset CDPATH GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR
cd -P -- {}
common=$(cd -P -- "$(git rev-parse --git-common-dir)" && pwd -P)
cd -P -- {root}
test "$PWD" = {root}
test "$(git rev-parse --show-toplevel)" = "$PWD"
test "$(cd -P -- "$(git rev-parse --git-common-dir)" && pwd -P)" = "$common"
printf verified"#,
            quote(&self.root),
            root = quote(root)
        );
        Ok(self.run(&script, 32, &[0, 1, 2, 128]).await? == b"verified")
    }

    async fn worktree_command(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        if args.iter().any(|arg| arg.contains('\0')) {
            return Err("Invalid Git branch.".into());
        }
        let args = quote_args(args.iter().copied());
        let script = format!(
            "set -- {} {args}\n{}\n{}",
            quote(&self.root),
            crate::worktrees::BASE_SCRIPT,
            include_str!("worktrees.sh")
        );
        self.run(&script, 8 * 1024 * 1024, &[0]).await
    }

    pub(super) async fn ssh_branches(&self) -> Result<TaskReply, String> {
        let output = self.worktree_command(&["list"]).await?;
        if output.is_empty() {
            return Ok(TaskReply::Worktrees(None));
        }
        let output = std::str::from_utf8(&output).map_err(|_| "Invalid SSH branch list.")?;
        let (directory, refs) = output
            .split_once('\0')
            .ok_or("Missing SSH worktree directory.")?;
        if !valid_root(directory) {
            return Err("Invalid SSH worktree directory.".into());
        }
        let mut branches = Vec::new();
        let mut checked_out = BTreeMap::new();
        for line in refs.lines() {
            let (name, path) = line.split_once('\0').ok_or("Invalid SSH branch entry.")?;
            let Some(branch) = name
                .strip_prefix("refs/heads/")
                .or_else(|| name.strip_prefix("refs/remotes/"))
            else {
                continue;
            };
            if branch.ends_with("/HEAD") || branch.starts_with("caelum/handoff/") {
                continue;
            }
            if valid_root(path) {
                checked_out.insert(branch.to_owned(), path.to_owned());
            }
            branches.push(branch.to_owned());
        }
        let current = checked_out
            .iter()
            .find(|(_, path)| **path == self.root)
            .map(|(branch, _)| branch);
        branches.sort_by_key(|branch| Some(branch) != current);
        let default_base = ["main", "master", "origin/main", "origin/master"]
            .into_iter()
            .find(|base| branches.iter().any(|b| b == base))
            .or(current.map(String::as_str))
            .unwrap_or("HEAD");
        Ok(TaskReply::SshBranches {
            listing: GitWorktrees {
                project: ProjectInfo {
                    path: self.root.clone(),
                    name: self.root.rsplit('/').next().unwrap_or_default().into(),
                },
                storage_directory: directory.into(),
                default_base: default_base.into(),
                branches,
                suggested_branch: None,
                worktrees: vec![],
            },
            checked_out,
        })
    }

    pub(super) async fn switch_branch(&self, branch: &str) -> Result<(), String> {
        self.worktree_command(&["switch", branch]).await?;
        Ok(())
    }

    pub(in crate::remote::native) async fn add_worktree(
        &self,
        base: &str,
        branch: &str,
    ) -> Result<String, String> {
        let leaf = crate::worktrees::slug(branch);
        let output = self.worktree_command(&["add", branch, base, &leaf]).await?;
        let path = std::str::from_utf8(&output).map_err(|_| "Invalid SSH worktree path.")?;
        if !valid_root(path) || !path.ends_with(&format!("/{leaf}")) {
            return Err("The SSH machine returned a different worktree.".into());
        }
        Ok(path.into())
    }
}

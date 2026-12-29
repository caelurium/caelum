use std::{
    fs,
    path::{Component, Path, PathBuf},
};

use caelum_protocol::{GitWorktree, GitWorktrees};

use super::{
    command::{checked, checked_output, git, run, text},
    discovery::Inventory,
    Project, WorktreeError, WorktreePaths,
};

pub(crate) const BASE_SCRIPT: &str = include_str!("base.sh");

impl WorktreePaths {
    pub(super) fn destination<'a>(
        &self,
        project: &'a Project,
        branch: &str,
        base_directory: &str,
    ) -> Result<(PathBuf, &'a Path), WorktreeError> {
        validate_branch(project.path(), branch)?;
        let inventory = Inventory::open(project)?;
        let storage = self.storage_directory(&inventory, base_directory)?;
        Ok((branch_path(&storage, branch), inventory.prefix))
    }

    pub(super) fn create(
        &self,
        path: impl AsRef<Path>,
        branch: &str,
        base: &str,
        base_directory: &str,
    ) -> Result<GitWorktree, WorktreeError> {
        let project = Project::open(path)?;
        let (destination, prefix) = self.destination(&project, branch, base_directory)?;
        if destination.symlink_metadata().is_ok() {
            return Err(WorktreeError::Occupied(destination));
        }
        let script = format!("{BASE_SCRIPT}\nworktree_revision \"$1\"");
        let revision = checked_output(run(
            project.path(),
            "sh",
            &["-c", &script, "worktree-base", base],
        )?)?;
        let revision = text(&revision);
        if !prefix.as_os_str().is_empty() {
            let kind = checked(
                project.path(),
                &[
                    "cat-file",
                    "-t",
                    &format!("{revision}:{}", prefix.to_string_lossy()),
                ],
            )?;
            if text(&kind) != "tree" {
                return Err(WorktreeError::MissingProjectDirectory);
            }
        }
        let parent = destination.parent().ok_or(WorktreeError::InvalidPath)?;
        fs::create_dir_all(parent)?;
        let destination = parent
            .canonicalize()?
            .join(destination.file_name().ok_or(WorktreeError::InvalidPath)?);
        checked(
            project.path(),
            &[
                "worktree",
                "add",
                "-b",
                branch,
                "--",
                &destination.to_string_lossy(),
                &revision,
            ],
        )?;

        // Re-read Git's actual checkout after add, without enumerating branch bases.
        let inventory = Inventory::discover(&project)?.ok_or(WorktreeError::UnknownWorktree)?;
        let mut entry = inventory
            .checkouts()
            .find(|checkout| Path::new(checkout.path) == destination)
            .ok_or(WorktreeError::UnknownWorktree)?
            .resolve();
        entry.project.name = inventory.primary()?.resolve().project.name;
        Ok(entry)
    }

    pub(super) fn storage_directory(
        &self,
        inventory: &Inventory<'_>,
        base_directory: &str,
    ) -> Result<String, WorktreeError> {
        let name = Path::new(inventory.primary()?.path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let storage = self.base_directory(base_directory)?.join(format!(
            "{}-{:016x}",
            slug(&name),
            path_id(&inventory.common)
        ));
        Ok(resolved_directory(&storage).to_string_lossy().into_owned())
    }

    fn base_directory(&self, value: &str) -> Result<PathBuf, WorktreeError> {
        let value = value.trim();
        let path = if value.is_empty() {
            self.home.join(".caelum/worktrees")
        } else if value == "~" {
            self.home.clone()
        } else if let Some(relative) = value.strip_prefix("~/") {
            self.home.join(relative)
        } else {
            PathBuf::from(value)
        };
        if !path.is_absolute()
            || path
                .components()
                .any(|part| matches!(part, Component::ParentDir))
        {
            return Err(WorktreeError::InvalidPath);
        }
        Ok(path)
    }
}

fn resolved_directory(path: &Path) -> PathBuf {
    path.canonicalize()
        .unwrap_or_else(|_| match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => resolved_directory(parent).join(name),
            _ => path.to_owned(),
        })
}

fn validate_branch(path: &Path, branch: &str) -> Result<(), WorktreeError> {
    if branch.is_empty() || branch.len() > 200 || branch.starts_with('-') {
        return Err(WorktreeError::InvalidBranch);
    }
    let result = git(path, &["check-ref-format", &format!("refs/heads/{branch}")])?;
    if !result.status.success() {
        return Err(WorktreeError::InvalidBranch);
    }
    Ok(())
}

/// Uses the resolved listing, so previews never perform Git or filesystem work.
pub fn destination_preview(listing: &GitWorktrees, branch: &str) -> PathBuf {
    branch_path(&listing.storage_directory, branch)
}

pub(super) fn branch_path(storage_directory: &str, branch: &str) -> PathBuf {
    Path::new(storage_directory).join(slug(branch.trim()))
}

pub(crate) fn slug(value: &str) -> String {
    let result: String = value
        .chars()
        .take(100)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if result.is_empty() {
        "project".into()
    } else {
        result
    }
}

fn path_id(path: &Path) -> u64 {
    path.as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf29ce484222325, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        })
}

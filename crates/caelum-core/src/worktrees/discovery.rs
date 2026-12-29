use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use caelum_protocol::{GitWorktree, GitWorktrees, ProjectInfo};

use super::{branches, command::checked, labels, repo_dirs, Project, WorktreeError, WorktreePaths};

/// One Git listing. Keep the NUL-delimited records together so callers looking
/// for a single checkout need not resolve every other directory on disk.
pub(super) struct Inventory<'a> {
    pub(super) root: PathBuf,
    pub(super) common: PathBuf,
    pub(super) prefix: &'a Path,
    pub(super) labels: BTreeMap<String, String>,
    records: String,
}

impl<'a> Inventory<'a> {
    pub(super) fn discover(project: &'a Project) -> Result<Option<Self>, WorktreeError> {
        let Some((root, common)) = repo_dirs(project.path())? else {
            return Ok(None);
        };
        let prefix = project
            .path()
            .strip_prefix(&root)
            .map_err(|_| WorktreeError::InvalidPath)?;
        let records = checked(project.path(), &["worktree", "list", "--porcelain", "-z"])?;
        let records = String::from_utf8(records).map_err(|_| WorktreeError::InvalidPath)?;
        if records.split('\0').any(|field| field == "bare") {
            return Err(WorktreeError::NotRepository);
        }
        let labels = labels::read(&common)?;
        Ok(Some(Self {
            root,
            common,
            prefix,
            labels,
            records,
        }))
    }

    pub(super) fn open(project: &'a Project) -> Result<Self, WorktreeError> {
        Self::discover(project)?.ok_or(WorktreeError::NotRepository)
    }

    pub(super) fn checkouts(&self) -> impl Iterator<Item = Checkout<'_>> {
        self.records
            .split("\0\0")
            .filter_map(|record| record.strip_prefix("worktree "))
            .enumerate()
            .map(|(index, record)| {
                let (path, fields) = record.split_once('\0').unwrap_or((record, ""));
                Checkout {
                    path,
                    main: index == 0,
                    fields,
                    prefix: self.prefix,
                    label: self.labels.get(path).map(String::as_str),
                }
            })
    }

    pub(super) fn primary(&self) -> Result<Checkout<'_>, WorktreeError> {
        self.checkouts().next().ok_or(WorktreeError::NotRepository)
    }

    pub(super) fn linked(&self, path: &str) -> Result<GitWorktree, WorktreeError> {
        let checkout = self
            .checkouts()
            .find(|checkout| checkout.path == path)
            .ok_or(WorktreeError::UnknownWorktree)?;
        if checkout.main {
            return Err(WorktreeError::MainWorktree);
        }
        Ok(checkout.resolve())
    }
}

pub(super) struct Checkout<'a> {
    pub(super) path: &'a str,
    pub(super) main: bool,
    fields: &'a str,
    prefix: &'a Path,
    label: Option<&'a str>,
}

impl Checkout<'_> {
    pub(super) fn resolve(self) -> GitWorktree {
        let root = Path::new(self.path);
        let directory = root.join(self.prefix);
        let resolved = directory.canonicalize().ok().filter(|directory| {
            directory.is_dir()
                && (self.prefix.as_os_str().is_empty()
                    || root
                        .canonicalize()
                        .is_ok_and(|root| directory.starts_with(root)))
        });
        let available = resolved.is_some();
        let directory = resolved.unwrap_or(directory);
        let mut entry = GitWorktree {
            path: self.path.to_owned(),
            project: ProjectInfo {
                name: directory
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path: directory.to_string_lossy().into_owned(),
            },
            label: self.label.map(str::to_owned),
            branch: None,
            main: self.main,
            locked: None,
            prunable: None,
            available,
        };
        for field in self.fields.split('\0') {
            let (key, value) = field.split_once(' ').unwrap_or((field, ""));
            match key {
                "branch" => entry.branch = value.strip_prefix("refs/heads/").map(str::to_owned),
                "locked" => entry.locked = Some(value.to_owned()),
                "prunable" => entry.prunable = Some(value.to_owned()),
                _ => {}
            }
        }
        entry
    }
}

impl WorktreePaths {
    pub(super) fn list(
        &self,
        path: impl AsRef<Path>,
        base_directory: &str,
    ) -> Result<Option<GitWorktrees>, WorktreeError> {
        let project = Project::open(path)?;
        let Some(inventory) = Inventory::discover(&project)? else {
            return Ok(None);
        };
        let storage_directory = self.storage_directory(&inventory, base_directory)?;
        let mut worktrees: Vec<_> = inventory.checkouts().map(Checkout::resolve).collect();
        let (primary, linked) = worktrees
            .split_first_mut()
            .ok_or(WorktreeError::NotRepository)?;
        for entry in linked {
            entry.project.name.clone_from(&primary.project.name);
        }
        let group = primary.project.clone();
        let catalog = branches::discover(
            project.path(),
            &inventory.root,
            &storage_directory,
            &worktrees,
        )?;
        Ok(Some(GitWorktrees {
            project: group,
            storage_directory,
            branches: catalog.branches,
            default_base: catalog.default_base,
            suggested_branch: Some(catalog.suggested_branch),
            worktrees,
        }))
    }
}

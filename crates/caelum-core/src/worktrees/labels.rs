use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use caelum_protocol::GitWorktree;

use super::{discovery::Inventory, Project, WorktreeError};

const LABELS_FILE: &str = "caelum-worktree-labels.json";

pub(super) fn rename(
    project_path: &Path,
    worktree_path: &str,
    name: &str,
) -> Result<GitWorktree, WorktreeError> {
    let project = Project::open(project_path)?;
    let mut inventory = Inventory::open(&project)?;
    let mut entry = inventory.linked(worktree_path)?;
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(WorktreeError::InvalidName);
    }
    let folder = Path::new(&entry.path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    if name == folder {
        inventory.labels.remove(&entry.path);
        entry.label = None;
    } else {
        inventory.labels.insert(entry.path.clone(), name.to_owned());
        entry.label = Some(name.to_owned());
    }
    write(&inventory.common, &inventory.labels)?;
    Ok(entry)
}

pub(super) fn labels_path(common: &Path) -> PathBuf {
    common.join(LABELS_FILE)
}

pub(super) fn read(common: &Path) -> Result<BTreeMap<String, String>, WorktreeError> {
    match fs::read(labels_path(common)) {
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|error| WorktreeError::InvalidLabels(error.to_string())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn write(common: &Path, labels: &BTreeMap<String, String>) -> Result<(), WorktreeError> {
    let path = labels_path(common);
    if labels.is_empty() {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        };
    }
    let temporary = common.join(format!("{LABELS_FILE}.{}.tmp", std::process::id()));
    let data = serde_json::to_vec_pretty(labels)
        .map_err(|error| WorktreeError::InvalidLabels(error.to_string()))?;
    fs::write(&temporary, data)?;
    fs::rename(temporary, path)?;
    Ok(())
}

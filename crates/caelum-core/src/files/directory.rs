use std::{fs, path::Path};

use caelum_protocol::{ProjectDirectoryListing, ProjectEntryKind, ProjectFileEntry};

use super::{resolve_project_path, FileBrowserError, Project, MAX_DIRECTORY_PAGE_SIZE};

/// Read one directory level of an opened project. Child directories are loaded on demand.
pub fn list_directory(
    project_path: impl AsRef<Path>,
    relative_path: &str,
    offset: usize,
    limit: usize,
) -> Result<ProjectDirectoryListing, FileBrowserError> {
    let project = Project::open(project_path)?;
    let path = resolve_project_path(&project, relative_path, true)?;
    if !path.is_dir() {
        return Err(FileBrowserError::NotDirectory(relative_path.to_owned()));
    }

    let mut entries = Vec::new();
    for entry in fs::read_dir(&path).map_err(|source| FileBrowserError::ReadDirectory {
        path: path.clone(),
        source,
    })? {
        let entry = entry.map_err(|source| FileBrowserError::ReadDirectoryEntry {
            path: path.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }

        let file_type = entry
            .file_type()
            .map_err(|source| FileBrowserError::ReadEntry {
                path: entry.path(),
                source,
            })?;
        let (kind, size_bytes) = if file_type.is_dir() {
            (ProjectEntryKind::Directory, None)
        } else if file_type.is_symlink() {
            (ProjectEntryKind::Symlink, None)
        } else if file_type.is_file() {
            let metadata = entry
                .metadata()
                .map_err(|source| FileBrowserError::ReadEntry {
                    path: entry.path(),
                    source,
                })?;
            (ProjectEntryKind::File, Some(metadata.len()))
        } else {
            continue;
        };

        entries.push(ProjectFileEntry {
            path: join_relative_path(relative_path, &name),
            name,
            kind,
            size_bytes,
        });
    }

    Ok(directory_page(entries, relative_path, offset, limit))
}

pub(crate) fn directory_page(
    mut entries: Vec<ProjectFileEntry>,
    relative_path: &str,
    offset: usize,
    limit: usize,
) -> ProjectDirectoryListing {
    entries.sort_by(|left, right| {
        entry_order(left.kind)
            .cmp(&entry_order(right.kind))
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.name.cmp(&right.name))
    });

    let total = entries.len();
    let page_size = limit.clamp(1, MAX_DIRECTORY_PAGE_SIZE);
    let page = entries
        .into_iter()
        .skip(offset)
        .take(page_size)
        .collect::<Vec<_>>();
    let next_offset =
        (offset.saturating_add(page.len()) < total).then_some(offset.saturating_add(page.len()));

    ProjectDirectoryListing {
        path: relative_path.to_owned(),
        entries: page,
        total,
        next_offset,
    }
}

fn join_relative_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{}/{name}", parent.trim_end_matches('/'))
    }
}

fn entry_order(kind: ProjectEntryKind) -> u8 {
    match kind {
        ProjectEntryKind::Directory => 0,
        ProjectEntryKind::File => 1,
        ProjectEntryKind::Symlink => 2,
    }
}

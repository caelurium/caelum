use std::{fs, path::Path};

use caelum_protocol::{ProjectDirectoryListing, ProjectEntryKind, ProjectFileEntry};

use super::{
    lowercase_key, resolve_project_path, FileBrowserError, Project, MAX_DIRECTORY_PAGE_SIZE,
};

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

    let directory = fs::read_dir(&path).map_err(|source| FileBrowserError::ReadDirectory {
        path: path.clone(),
        source,
    })?;
    let end = page_end(offset, limit);
    let mut total = 0;
    let mut entries = Vec::new();
    for entry in directory {
        let entry = entry.map_err(|source| FileBrowserError::ReadDirectoryEntry {
            path: path.clone(),
            source,
        })?;
        let Some(entry) = Entry::local(entry, total)? else {
            continue;
        };
        entries.push(entry);
        total += 1;
        // Discard batches that can't reach this page. A first-page request
        // retains at most twice its limit, even in a very large directory.
        if entries.len() == end.saturating_mul(2) {
            keep_first(&mut entries, end);
        }
    }

    let page = select_page(entries, offset, end)
        .map(|entry| entry.into_file_entry(relative_path))
        .collect::<Result<_, _>>()?;
    Ok(listing(relative_path, page, offset, total))
}

pub(crate) fn directory_page(
    entries: Vec<ProjectFileEntry>,
    relative_path: &str,
    offset: usize,
    limit: usize,
) -> ProjectDirectoryListing {
    let total = entries.len();
    let entries = entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            Entry::new(
                entry.kind,
                entry.name,
                index,
                (entry.path, entry.size_bytes),
            )
        })
        .collect();
    let page = select_page(entries, offset, page_end(offset, limit))
        .map(|entry| ProjectFileEntry {
            name: entry.name,
            kind: entry.kind,
            path: entry.source.0,
            size_bytes: entry.source.1,
        })
        .collect();
    listing(relative_path, page, offset, total)
}

struct Entry<T> {
    kind: ProjectEntryKind,
    name: String,
    folded: Option<String>,
    index: usize,
    source: T,
}

impl Entry<fs::DirEntry> {
    fn local(entry: fs::DirEntry, index: usize) -> Result<Option<Self>, FileBrowserError> {
        let name = entry.file_name();
        if name == ".git" {
            return Ok(None);
        }
        let file_type = entry
            .file_type()
            .map_err(|source| FileBrowserError::ReadEntry {
                path: entry.path(),
                source,
            })?;
        let kind = if file_type.is_dir() {
            ProjectEntryKind::Directory
        } else if file_type.is_symlink() {
            ProjectEntryKind::Symlink
        } else if file_type.is_file() {
            ProjectEntryKind::File
        } else {
            return Ok(None);
        };
        let name = name
            .into_string()
            .unwrap_or_else(|name| name.to_string_lossy().into_owned());
        Ok(Some(Self::new(kind, name, index, entry)))
    }

    fn into_file_entry(self, parent: &str) -> Result<ProjectFileEntry, FileBrowserError> {
        // Stat only files on the requested page, using the original DirEntry
        // since lossy display names may not round-trip to the filesystem.
        let size_bytes = if self.kind == ProjectEntryKind::File {
            let metadata =
                self.source
                    .metadata()
                    .map_err(|source| FileBrowserError::ReadEntry {
                        path: self.source.path(),
                        source,
                    })?;
            Some(metadata.len())
        } else {
            None
        };
        let path = if parent.is_empty() {
            self.name.clone()
        } else {
            format!("{}/{}", parent.trim_end_matches('/'), self.name)
        };
        Ok(ProjectFileEntry {
            name: self.name,
            path,
            kind: self.kind,
            size_bytes,
        })
    }
}

impl<T> Entry<T> {
    fn new(kind: ProjectEntryKind, name: String, index: usize, source: T) -> Self {
        Self {
            kind,
            folded: lowercase_key(&name),
            name,
            index,
            source,
        }
    }

    fn key(&self) -> (u8, &str, &str, usize) {
        let order = match self.kind {
            ProjectEntryKind::Directory => 0,
            ProjectEntryKind::File => 1,
            ProjectEntryKind::Symlink => 2,
        };
        (
            order,
            self.folded.as_deref().unwrap_or(&self.name),
            &self.name,
            self.index,
        )
    }

    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}

fn page_end(offset: usize, limit: usize) -> usize {
    offset.saturating_add(limit.clamp(1, MAX_DIRECTORY_PAGE_SIZE))
}

fn keep_first<T>(entries: &mut Vec<Entry<T>>, end: usize) {
    if end < entries.len() {
        entries.select_nth_unstable_by(end, Entry::compare);
        entries.truncate(end);
    }
}

fn select_page<T>(
    mut entries: Vec<Entry<T>>,
    offset: usize,
    end: usize,
) -> impl Iterator<Item = Entry<T>> {
    keep_first(&mut entries, end);
    let start = offset.min(entries.len());
    // The original index keeps ties stable even for names that decode identically.
    if start > 0 && start < entries.len() {
        entries.select_nth_unstable_by(start, Entry::compare);
    }
    entries[start..].sort_unstable_by(Entry::compare);
    entries.into_iter().skip(start)
}

fn listing(
    path: &str,
    entries: Vec<ProjectFileEntry>,
    offset: usize,
    total: usize,
) -> ProjectDirectoryListing {
    let end = offset.saturating_add(entries.len());
    ProjectDirectoryListing {
        path: path.to_owned(),
        entries,
        total,
        next_offset: (end < total).then_some(end),
    }
}

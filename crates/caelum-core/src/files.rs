use std::{
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
};

use caelum_protocol::ProjectFileContent;
use thiserror::Error;

use crate::projects::{Project, ProjectError};

mod directory;
pub(crate) mod preview;
mod search;
#[cfg(test)]
mod tests;

pub(crate) use directory::directory_page;
pub use directory::list_directory;
pub(crate) use search::path_score;
pub use search::search_project;

pub const DEFAULT_DIRECTORY_PAGE_SIZE: usize = 200;
pub const MAX_DIRECTORY_PAGE_SIZE: usize = 500;
pub const MAX_TEXT_FILE_BYTES: usize = 1024 * 1024;

// Reuse the original name for the common, already-lowercase ASCII case.
fn lowercase_key(value: &str) -> Option<String> {
    value
        .bytes()
        .any(|b| !b.is_ascii() || b.is_ascii_uppercase())
        .then(|| value.to_lowercase())
}

pub fn read_image(project_path: impl AsRef<Path>, relative_path: &str) -> Result<String, String> {
    let project = Project::open(project_path).map_err(|error| error.to_string())?;
    let path =
        resolve_project_path(&project, relative_path, false).map_err(|error| error.to_string())?;
    let file = File::open(path).map_err(|error| error.to_string())?;
    if !file
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("Image source is not a file".into());
    }
    crate::images::data_url(file)
}

/// Read a bounded text preview without loading an arbitrarily large file into memory.
pub fn read_text_file(
    project_path: impl AsRef<Path>,
    relative_path: &str,
) -> Result<ProjectFileContent, FileBrowserError> {
    let project = Project::open(project_path)?;
    let path = resolve_project_path(&project, relative_path, false)?;
    read_bounded_text_file(&path, relative_path)
}

/// Read a bounded text preview for an absolute local path outside the project root.
pub fn read_external_text_file(
    path: impl AsRef<Path>,
) -> Result<ProjectFileContent, FileBrowserError> {
    let path = path.as_ref();
    validate_external(path)?;
    read_bounded_text_file(path, &path.to_string_lossy())
}

fn validate_external(path: &Path) -> Result<(), FileBrowserError> {
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(FileBrowserError::InvalidPath(
            path.to_string_lossy().into_owned(),
        ));
    }
    Ok(())
}

fn read_bounded_text_file(
    path: &Path,
    display_path: &str,
) -> Result<ProjectFileContent, FileBrowserError> {
    let (bytes, size) = bounded_bytes(path, display_path, MAX_TEXT_FILE_BYTES)?;
    text_preview(display_path, size, bytes)
}

fn bounded_bytes(
    path: &Path,
    display_path: &str,
    limit: usize,
) -> Result<(Vec<u8>, u64), FileBrowserError> {
    let read_error = |source| FileBrowserError::ReadFile {
        path: path.to_path_buf(),
        source,
    };
    let metadata = fs::metadata(path).map_err(read_error)?;
    if !metadata.is_file() {
        return Err(FileBrowserError::NotFile(display_path.to_owned()));
    }
    let file = File::open(path).map_err(read_error)?;
    let mut bytes = Vec::with_capacity(metadata.len().min(limit as u64) as usize + 1);
    file.take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    Ok((bytes, metadata.len()))
}

pub(crate) fn text_preview(
    relative_path: &str,
    size: u64,
    bytes: Vec<u8>,
) -> Result<ProjectFileContent, FileBrowserError> {
    try_text_preview(relative_path, size, bytes)
        .map_err(|_| FileBrowserError::NotTextFile(relative_path.to_owned()))
}

fn try_text_preview(
    relative_path: &str,
    size: u64,
    bytes: Vec<u8>,
) -> Result<ProjectFileContent, Vec<u8>> {
    let (content, truncated) = decode_text(bytes, size)?;
    Ok(ProjectFileContent {
        path: relative_path.to_owned(),
        content,
        size_bytes: size,
        truncated,
    })
}

// Return the allocation even for non-text files so search can reuse it and
// file tabs can extract a binary prefix only when decoding actually fails.
fn decode_text(mut bytes: Vec<u8>, size: u64) -> Result<(String, bool), Vec<u8>> {
    let truncated = bytes.len() > MAX_TEXT_FILE_BYTES || size > MAX_TEXT_FILE_BYTES as u64;
    bytes.truncate(MAX_TEXT_FILE_BYTES);
    if bytes.contains(&0) {
        return Err(bytes);
    }
    let content = match String::from_utf8(bytes) {
        Ok(content) => content,
        Err(error) if truncated && error.utf8_error().error_len().is_none() => {
            let valid_up_to = error.utf8_error().valid_up_to();
            let mut bytes = error.into_bytes();
            bytes.truncate(valid_up_to);
            String::from_utf8(bytes).expect("valid UTF-8 prefix")
        }
        Err(error) => return Err(error.into_bytes()),
    };
    Ok((content, truncated))
}

fn resolve_project_path(
    project: &Project,
    relative_path: &str,
    allow_root: bool,
) -> Result<PathBuf, FileBrowserError> {
    if relative_path.is_empty() && allow_root {
        return Ok(project.path().to_path_buf());
    }
    validate_relative_path(relative_path)?;
    project
        .resolve_scoped_path(relative_path)
        .map_err(FileBrowserError::Project)
}

pub(crate) fn validate_relative_path(path: &str) -> Result<(), FileBrowserError> {
    if path.is_empty()
        || path.contains('\0')
        || Path::new(path)
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(FileBrowserError::InvalidPath(path.to_owned()));
    }
    Ok(())
}

#[derive(Debug, Error)]
pub enum FileBrowserError {
    #[error("Search queries must be at most 256 characters")]
    QueryTooLong,
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("invalid project-relative path '{0}'")]
    InvalidPath(String),
    #[error("'{0}' is not a directory")]
    NotDirectory(String),
    #[error("'{0}' is not a file")]
    NotFile(String),
    #[error("'{0}' is not a UTF-8 text file")]
    NotTextFile(String),
    #[error("could not read project directory '{path}': {source}")]
    ReadDirectory {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not read an entry in project directory '{path}': {source}")]
    ReadDirectoryEntry {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not inspect project entry '{path}': {source}")]
    ReadEntry {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not read project file '{path}': {source}")]
    ReadFile {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

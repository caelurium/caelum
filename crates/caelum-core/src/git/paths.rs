use std::{fs, path::Path};

use super::GitError;
use crate::projects::Project;

pub(super) fn project_relative_prefix<'a>(
    project: &'a Project,
    repository_root: &Path,
) -> Result<&'a Path, GitError> {
    project
        .path()
        .strip_prefix(repository_root)
        .map_err(|_| GitError::OutsideProject(project.path().display().to_string()))
}

pub(super) fn validate_scoped_file(project: &Project, relative_path: &str) -> Result<(), GitError> {
    crate::files::validate_relative_path(relative_path)
        .map_err(|_| GitError::InvalidPath(relative_path.to_owned()))?;
    let candidate = project.path().join(relative_path);
    // Deleted paths may still have a diff. Check their first existing ancestor
    // so a missing leaf can't hide a symlink that escapes the project.
    for ancestor in candidate.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(metadata) if ancestor == candidate => {
                let canonical = project.resolve_scoped_path(ancestor)?;
                let valid = if metadata.is_symlink() {
                    canonical
                        .metadata()
                        .is_ok_and(|m| m.is_file() || m.is_dir())
                } else {
                    metadata.is_file() || metadata.is_dir()
                };
                if !valid {
                    return Err(GitError::NotAFile(relative_path.to_owned()));
                }
                return Ok(());
            }
            Ok(_) => {
                let resolved = ancestor
                    .canonicalize()
                    .map_err(|source| GitError::ResolvePath {
                        path: ancestor.to_path_buf(),
                        source,
                    })?;
                if !resolved.starts_with(project.path()) {
                    return Err(GitError::OutsideProject(relative_path.to_owned()));
                }
                return Ok(());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(GitError::ResolvePath {
                    path: ancestor.to_path_buf(),
                    source,
                });
            }
        }
    }
    Err(GitError::InvalidPath(relative_path.to_owned()))
}

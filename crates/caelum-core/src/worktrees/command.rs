use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    process::{Command, Output},
    str::Lines,
};

use super::WorktreeError;

pub(super) fn run(path: &Path, program: &str, args: &[&str]) -> Result<Output, WorktreeError> {
    Ok(Command::new(program)
        .current_dir(path)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .output()?)
}

pub(super) fn git(path: &Path, args: &[&str]) -> Result<Output, WorktreeError> {
    run(path, "git", args)
}

pub(super) fn checked(path: &Path, args: &[&str]) -> Result<Vec<u8>, WorktreeError> {
    checked_output(git(path, args)?)
}

pub(super) fn checked_output(output: Output) -> Result<Vec<u8>, WorktreeError> {
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(WorktreeError::Git(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

pub(super) fn text(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes.strip_suffix(b"\n").unwrap_or(bytes))
}

pub(crate) fn repo_dirs(project: &Path) -> Result<Option<(PathBuf, PathBuf)>, WorktreeError> {
    let output = git(
        project,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ],
    )?;
    if !output.status.success()
        && String::from_utf8_lossy(&output.stderr).contains("not a git repository")
    {
        return Ok(None);
    }
    let output = checked_output(output)?;
    parse_dirs(&mut text(&output).lines()).map(Some)
}

fn parse_dirs(lines: &mut Lines<'_>) -> Result<(PathBuf, PathBuf), WorktreeError> {
    let root = lines.next().ok_or(WorktreeError::NotRepository)?;
    let common = lines.next().ok_or(WorktreeError::NotRepository)?;
    Ok((
        Path::new(root).canonicalize()?,
        Path::new(common).canonicalize()?,
    ))
}

/// Read ownership and the verified commit together. A checkout listed by Git
/// can have been replaced by a different repository since discovery.
pub(super) fn checkout_identity(
    path: &Path,
    common: &Path,
) -> Result<(String, Option<String>), WorktreeError> {
    let canonical = path.canonicalize()?;
    let output = checked(
        path,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
            "--verify",
            "--end-of-options",
            "HEAD^{commit}",
        ],
    )?;
    let output = text(&output);
    let mut lines = output.lines();
    let (root, actual_common) = parse_dirs(&mut lines)?;
    if root != canonical || actual_common != common {
        return Err(WorktreeError::UnknownWorktree);
    }
    let head = lines.next().ok_or(WorktreeError::UnknownWorktree)?;
    Ok((head.to_owned(), checkout_branch(path)?))
}

pub(super) fn checkout_branch(path: &Path) -> Result<Option<String>, WorktreeError> {
    let branch = git(path, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    Ok(branch
        .status
        .success()
        .then(|| text(&branch.stdout).into_owned())
        .filter(|branch| !branch.is_empty()))
}

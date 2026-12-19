//! Capture physical ownership before giving a provider access. A path or the
//! shape of a run directory alone never grants permission to remove anything.
use std::{
    cell::OnceCell,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::{discover_filters, git, git_text, read_git_pointer};

pub(in crate::automations) type Register =
    Box<dyn Fn(&Path, Identity) -> Result<(), String> + Send>;

// Like the cancellation token, this belongs to one dedicated execution thread.
thread_local! {
    static REGISTER: OnceCell<Register> = const { OnceCell::new() };
}

pub(in crate::automations) fn install(register: Register) {
    REGISTER.with(|slot| assert!(slot.set(register).is_ok()));
}

pub(super) fn register(root: &Path) -> Result<(), String> {
    REGISTER.with(|slot| match slot.get() {
        Some(save) => save(root, Identity::capture(root)?),
        None => Ok(()),
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::automations) struct Identity {
    common: PathBuf,
    admin: PathBuf,
    directory: FileId,
    pointer: FileId,
    metadata: FileId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FileId {
    device: u64,
    inode: u64,
    created: Option<std::time::SystemTime>,
}

#[cfg(unix)]
fn file_id(path: &Path) -> Result<FileId, String> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(path).map_err(|_| "Checkout or Git metadata is missing.")?;
    if meta.file_type().is_symlink() || meta.uid() != rustix::process::geteuid().as_raw() {
        return Err("Checkout is linked or belongs to another user.".into());
    }
    Ok(FileId {
        device: meta.dev(),
        inode: meta.ino(),
        created: meta.created().ok(),
    })
}

#[cfg(not(unix))]
fn file_id(_: &Path) -> Result<FileId, String> {
    Err("Cannot prove ownership on this platform.".into())
}

fn git_path(root: &Path, arg: &str) -> Result<PathBuf, String> {
    let path = git_text(root, &["rev-parse", "--path-format=absolute", arg])?;
    Path::new(path.trim_end_matches('\n'))
        .canonicalize()
        .map_err(|_| "Repository metadata is unavailable.".into())
}

impl Identity {
    pub(in crate::automations) fn capture(root: &Path) -> Result<Self, String> {
        let directory = file_id(root)?;
        let pointer = file_id(&root.join(".git"))?;
        let common = git_path(root, "--git-common-dir")?;
        let admin = git_path(root, "--git-dir")?;
        let metadata = file_id(&admin)?;
        if root.canonicalize().as_deref().ok() != Some(root)
            || git_path(root, "--show-toplevel")? != root
            || admin.parent() != Some(common.join("worktrees").as_path())
            || read_git_pointer(root)? != format!("gitdir: {}\n", admin.display()).as_bytes()
            || fs::read(admin.join("gitdir")).ok().as_deref()
                != Some(format!("{}/.git\n", root.display()).as_bytes())
        {
            return Err("Git worktree ownership changed.".into());
        }
        Ok(Self {
            common,
            admin,
            directory,
            pointer,
            metadata,
        })
    }

    pub(in crate::automations) fn check_files(&self, root: &Path) -> Result<(), String> {
        if file_id(root)? != self.directory
            || file_id(&root.join(".git"))? != self.pointer
            || file_id(&self.admin)? != self.metadata
        {
            return Err("Checkout path was reused.".into());
        }
        Ok(())
    }

    pub(in crate::automations) fn verify(&self, project: &Path, root: &Path) -> Result<(), String> {
        self.check_files(root)?;
        if project.canonicalize().as_deref().ok() != Some(project)
            || git_path(project, "--git-common-dir")? != self.common
            || Self::capture(root)? != *self
        {
            return Err("Repository moved or ownership changed.".into());
        }
        Ok(())
    }

    pub(in crate::automations) fn idle(&self) -> Result<(), String> {
        for marker in [
            "locked",
            "index.lock",
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-apply",
            "rebase-merge",
            "sequencer",
            "BISECT_START",
        ] {
            if self
                .admin
                .join(marker)
                .try_exists()
                .map_err(|e| e.to_string())?
            {
                return Err("Git lock or unfinished Git operation.".into());
            }
        }
        Ok(())
    }
}

/// Return the reviewed revision. Never infer safety just from a clean index:
/// a detached commit can be the user's only copy of a change.
pub(in crate::automations) fn review(root: &Path, filters: &[String]) -> Result<String, String> {
    let head = git_text(root, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    if git(root, &["symbolic-ref", "-q", "HEAD"], &[])?
        .status
        .code()
        != Some(1)
    {
        return Err("Checkout is no longer detached.".into());
    }
    // Removing a linked checkout also drops its private HEAD reflog. Protect
    // commits left behind by a reset as well as its current detached tip.
    let log = git_text(root, &["reflog", "show", "--format=%H", "HEAD"])?;
    let mut args = vec!["rev-list", "--max-count=1", "HEAD"];
    args.extend(log.lines());
    args.extend(["--not", "--branches", "--tags"]);
    if !git_text(root, &args)?.is_empty() {
        return Err("Detached commit has no local branch or tag.".into());
    }
    let files = git(root, &["ls-files", "-v", "-z"], filters)?;
    if !files.status.success()
        || !files.stderr.is_empty()
        || files
            .stdout
            .split(|b| *b == 0)
            .any(|file| !file.is_empty() && !file.starts_with(b"H "))
    {
        return Err("Index contains hidden or unresolved files.".into());
    }
    clean(root, filters)?;
    Ok(head)
}

pub(in crate::automations) fn clean(root: &Path, filters: &[String]) -> Result<(), String> {
    let status = git(
        root,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
            "--ignore-submodules=none",
        ],
        filters,
    )?;
    if !status.status.success() || !status.stderr.is_empty() {
        return Err("Could not verify all checkout files.".into());
    }
    if !status.stdout.is_empty() {
        return Err("Contains changes, untracked or ignored files.".into());
    }
    Ok(())
}

pub(in crate::automations) fn filters(root: &Path) -> Result<Vec<String>, String> {
    discover_filters(root)
}

pub(in crate::automations) fn remove(
    project: &Path,
    root: &Path,
    filters: &[String],
) -> Result<(), String> {
    let path = root.to_str().ok_or("Invalid checkout path.")?;
    let output = git(project, &["worktree", "remove", "--", path], filters)?;
    super::require_success(&output, "remove checkout")
}

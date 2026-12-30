//! Turn-scoped undo verification. Only recorded edits are reversed, never adjacent work.
use std::fs;
use std::path::Path;

use super::{
    require_repo_root, restore_reviewed, run_git, safe_relative, stderr_or, validate_oid,
    verify_tree, write_working_tree, IndexGuard,
};

/// One recorded file edit from a turn, used to prove Undo matches the actual file.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TurnEdit {
    pub path: String,
    pub patch: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileState {
    content: Vec<u8>,
    executable: bool,
}

/// Undoes only a turn's recorded edits.
///
/// Every selected file must still match the after-image produced by applying its
/// recorded patch to the checkpoint tree. A later edit to the same file therefore
/// refuses the whole undo instead of reverting unrelated work. Other paths are
/// never touched.
pub(crate) fn restore_turn(
    project: &str,
    tree_oid: &str,
    expected: Option<&str>,
    edits: &[TurnEdit],
) -> Result<Vec<String>, String> {
    if edits.is_empty() {
        return Err("No recorded turn edits to undo.".into());
    }
    validate_oid(tree_oid)?;
    let root = require_repo_root(Path::new(project))?;
    verify_tree(&root, tree_oid)?;
    let current = write_working_tree(&root)?;
    if expected.is_some_and(|tree| tree != current) {
        return Err("The checkout changed after the diff was computed. Refresh the diff before restoring files.".into());
    }
    for edit in edits {
        verify_turn_edit(&root, tree_oid, edit)?;
    }
    let paths: Vec<String> = edits.iter().map(|edit| edit.path.clone()).collect();
    restore_reviewed(project, tree_oid, Some(&current), Some(&paths))
}

fn verify_turn_edit(root: &Path, tree_oid: &str, edit: &TurnEdit) -> Result<(), String> {
    if !safe_relative(&edit.path) {
        return Err("Cannot undo an invalid checkpoint path.".into());
    }
    let expected = expected_after_image(root, tree_oid, &edit.path, &edit.patch)
        .map_err(|reason| format!("Cannot undo {}: {reason}", edit.path))?;
    let current = worktree_file(root, &edit.path)
        .map_err(|reason| format!("Cannot inspect {}: {reason}", edit.path))?;
    match (&current, &expected) {
        (Some(current), Some(expected))
            if current.content == expected.content && current.executable != expected.executable =>
        {
            return Err(format!(
                "Undo stopped: {} permissions changed outside this turn. No files were restored.",
                edit.path
            ));
        }
        (current, expected) if current != expected => {
            return Err(format!(
                "Undo stopped: {} changed outside this turn. No files were restored.",
                edit.path
            ));
        }
        _ => {}
    }
    Ok(())
}

fn tree_file(root: &Path, tree_oid: &str, path: &str) -> Result<Option<FileState>, String> {
    let out = run_git(
        root,
        &["--literal-pathspecs", "ls-tree", "-z", tree_oid, "--", path],
        None,
    )?;
    if !out.status.success() {
        return Err(stderr_or("inspect checkpoint file", &out));
    }
    if out.stdout.is_empty() {
        return Ok(None);
    }
    let first = out.stdout.split(|&b| b == 0).next().unwrap_or_default();
    let tab = first
        .iter()
        .position(|&b| b == b'\t')
        .ok_or_else(|| "Checkpoint file metadata is malformed.".to_owned())?;
    let meta = &first[..tab];
    let mut fields = meta.split(|&b| b == b' ');
    let mode = fields.next().unwrap_or_default();
    let kind = fields.next().unwrap_or_default();
    let oid = fields.next().unwrap_or_default();
    if kind != b"blob" || !matches!(mode, b"100644" | b"100755") {
        return Err("Undo does not support symlinks, submodules or special files.".into());
    }
    let oid =
        std::str::from_utf8(oid).map_err(|_| "Checkpoint object ID is not UTF-8.".to_owned())?;
    read_blob(root, mode, oid, "read checkpoint file").map(Some)
}

fn read_blob(root: &Path, mode: &[u8], oid: &str, action: &str) -> Result<FileState, String> {
    let blob = run_git(root, &["cat-file", "blob", oid], None)?;
    if !blob.status.success() {
        return Err(stderr_or(action, &blob));
    }
    Ok(FileState {
        content: blob.stdout,
        executable: mode == b"100755",
    })
}

fn worktree_file(root: &Path, path: &str) -> Result<Option<FileState>, String> {
    let target = root.join(path);
    let meta = match target.symlink_metadata() {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if meta.file_type().is_symlink() {
        return Err("the checkout path is a symlink".into());
    }
    if !meta.file_type().is_file() {
        return Err("the checkout path is not a regular file".into());
    }
    Ok(Some(FileState {
        content: fs::read(&target).map_err(|error| error.to_string())?,
        executable: executable(&meta)?,
    }))
}

fn executable(meta: &fs::Metadata) -> Result<bool, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Ok(meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Err("executable mode cannot be verified on this platform".into())
    }
}

/// Rejects recorded patch formats that turn Undo cannot verify. The restore
/// still has to reconstruct the file from the checkpoint and check its contents.
pub fn check_turn_patch_format(patch: &str) -> Result<(), &'static str> {
    if patch.trim().is_empty() {
        return Err("the turn has no recorded patch for this file");
    }
    // Metadata starts in column zero. Check every file in a merged record;
    // hunk content always carries a change or context prefix.
    if patch.lines().any(|line| {
        line.starts_with("GIT binary patch")
            || line.starts_with("Binary files ")
            || line.starts_with("rename from ")
            || line.starts_with("rename to ")
            || line.starts_with("copy from ")
            || line.starts_with("copy to ")
            || line.starts_with("old mode ")
            || line.starts_with("new mode ")
            || line.starts_with("similarity index ")
            || line.starts_with("dissimilarity index ")
            || line.starts_with("*** Move to: ")
    }) {
        return Err("binary or renamed records cannot be verified");
    }
    Ok(())
}

fn expected_after_image(
    root: &Path,
    tree_oid: &str,
    path: &str,
    patch: &str,
) -> Result<Option<FileState>, String> {
    check_turn_patch_format(patch)?;
    if patch.lines().any(|line| {
        line.starts_with("*** Update File: ")
            || line.starts_with("*** Add File: ")
            || line.starts_with("*** Delete File: ")
    }) {
        return begin_patch_after_image(root, tree_oid, path, patch);
    }
    if patch.lines().any(|line| line.starts_with("@@")) {
        return git_patch_after_image(root, tree_oid, path, patch);
    }
    fragment_after_image(root, tree_oid, path, patch)
}

fn git_patch_after_image(
    root: &Path,
    tree_oid: &str,
    path: &str,
    patch: &str,
) -> Result<Option<FileState>, String> {
    let temp = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
    let index_path = temp.path().to_owned();
    drop(temp);
    let _cleanup = IndexGuard(index_path.clone());
    let read = run_git(root, &["read-tree", tree_oid], Some(&index_path))?;
    if !read.status.success() {
        return Err(stderr_or("seed checkpoint index", &read));
    }
    let patch_file = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
    fs::write(patch_file.path(), patch).map_err(|error| error.to_string())?;
    let patch_path = patch_file
        .path()
        .to_str()
        .ok_or_else(|| "Temporary patch path is not UTF-8.".to_owned())?;
    let applied = run_git(
        root,
        &["apply", "--cached", "--whitespace=nowarn", patch_path],
        Some(&index_path),
    )?;
    if !applied.status.success() {
        return Err(format!(
            "the recorded patch no longer matches the checkpoint ({})",
            stderr_or("apply recorded patch", &applied)
        ));
    }
    let names = run_git(
        root,
        &["diff-index", "--cached", "--name-only", "-z", tree_oid],
        Some(&index_path),
    )?;
    if !names.status.success() {
        return Err(stderr_or("verify recorded patch", &names));
    }
    let changed: Vec<&[u8]> = names
        .stdout
        .split(|&b| b == 0)
        .filter(|path| !path.is_empty())
        .collect();
    if changed.len() != 1 || changed[0] != path.as_bytes() {
        return Err("the recorded patch touches files other than this turn record".into());
    }
    let entry = run_git(
        root,
        &[
            "--literal-pathspecs",
            "ls-files",
            "--stage",
            "-z",
            "--",
            path,
        ],
        Some(&index_path),
    )?;
    if !entry.status.success() {
        return Err(stderr_or("read patched checkpoint file", &entry));
    }
    if entry.stdout.is_empty() {
        return Ok(None);
    }
    let line = entry.stdout.split(|&b| b == 0).next().unwrap_or_default();
    let tab = line
        .iter()
        .position(|&b| b == b'\t')
        .ok_or_else(|| "Patched checkpoint file metadata is malformed.".to_owned())?;
    let meta = &line[..tab];
    let mut fields = meta.split(|&b| b == b' ');
    let mode = fields.next().unwrap_or_default();
    let oid = fields
        .next()
        .ok_or_else(|| "Patched checkpoint object ID is missing.".to_owned())?;
    if !matches!(mode, b"100644" | b"100755") {
        return Err("the recorded patch produced a non-regular file".into());
    }
    let oid = std::str::from_utf8(oid)
        .map_err(|_| "Patched checkpoint object ID is not UTF-8.".to_owned())?;
    read_blob(root, mode, oid, "read patched checkpoint file").map(Some)
}

fn begin_patch_after_image(
    root: &Path,
    tree_oid: &str,
    path: &str,
    patch: &str,
) -> Result<Option<FileState>, String> {
    enum Kind {
        Update,
        Add,
        Delete,
    }
    let mut kind: Option<Kind> = None;
    let mut recorded_path = String::new();
    let mut hunks: Vec<(Vec<String>, Vec<String>, bool)> = Vec::new();
    let mut additions: Vec<String> = Vec::new();
    let mut hunk: Option<(Vec<String>, Vec<String>, bool)> = None;
    let mut end_of_file = false;
    for line in patch.lines() {
        if line.starts_with("*** Begin Patch") || line.starts_with("*** End Patch") {
            continue;
        }
        if let Some(next) = line.strip_prefix("*** Update File: ") {
            if kind.is_some() {
                return Err("multiple files in one recorded patch".into());
            }
            kind = Some(Kind::Update);
            recorded_path = next.trim().to_owned();
            continue;
        }
        if let Some(next) = line.strip_prefix("*** Add File: ") {
            if kind.is_some() {
                return Err("multiple files in one recorded patch".into());
            }
            kind = Some(Kind::Add);
            recorded_path = next.trim().to_owned();
            continue;
        }
        if let Some(next) = line.strip_prefix("*** Delete File: ") {
            if kind.is_some() {
                return Err("multiple files in one recorded patch".into());
            }
            kind = Some(Kind::Delete);
            recorded_path = next.trim().to_owned();
            continue;
        }
        if line.starts_with("*** End of File") {
            if let Some(current) = hunk.as_mut() {
                current.2 = true;
            } else {
                end_of_file = true;
            }
            continue;
        }
        if line.starts_with("@@") {
            if let Some(done) = hunk.take() {
                hunks.push(done);
            }
            hunk = Some((Vec::new(), Vec::new(), false));
            continue;
        }
        if line.starts_with('\\') {
            return Err("no-newline records are ambiguous".into());
        }
        match kind {
            Some(Kind::Add) => {
                let Some(line) = line.strip_prefix('+') else {
                    return Err("unsupported added-file record".into());
                };
                additions.push(line.into());
            }
            Some(Kind::Update) => {
                let Some((old, new, _)) = hunk.as_mut() else {
                    return Err("update record has no hunk".into());
                };
                if let Some(line) = line.strip_prefix(' ') {
                    old.push(line.into());
                    new.push(line.into());
                } else if let Some(line) = line.strip_prefix('-') {
                    old.push(line.into());
                } else if let Some(line) = line.strip_prefix('+') {
                    new.push(line.into());
                } else if !line.is_empty() {
                    return Err("unsupported update record".into());
                }
            }
            Some(Kind::Delete) => {}
            None => return Err("record has no file marker".into()),
        }
    }
    if let Some(done) = hunk.take() {
        hunks.push(done);
    }
    if recorded_path != path {
        return Err("the recorded patch targets another file".into());
    }
    let pre = tree_file(root, tree_oid, path)?;
    match kind {
        Some(Kind::Delete) => Ok(None),
        Some(Kind::Add) => {
            if pre.is_some() {
                return Err("the file already existed before this turn".into());
            }
            if end_of_file {
                return Err("end-of-file added-file records are ambiguous".into());
            }
            Ok(Some(FileState {
                content: joined_patch_file(&additions, true),
                executable: false,
            }))
        }
        Some(Kind::Update) => {
            let Some(pre) = pre else {
                return Err("the file did not exist before this turn".into());
            };
            let executable = pre.executable;
            let mut text = String::from_utf8(pre.content)
                .map_err(|_| "text records cannot verify a binary file".to_owned())?;
            if hunks.is_empty() {
                return Err("update record has no hunk".into());
            }
            for (old, new, anchored) in hunks {
                text = replace_unique_block(&text, &old, &new, anchored)?;
            }
            Ok(Some(FileState {
                content: text.into_bytes(),
                executable,
            }))
        }
        None => Err("record has no file marker".into()),
    }
}

fn fragment_after_image(
    root: &Path,
    tree_oid: &str,
    path: &str,
    patch: &str,
) -> Result<Option<FileState>, String> {
    let mut old = Vec::new();
    let mut new = Vec::new();
    let mut lines = patch.lines().peekable();
    // merge_file separates records with an unsigned blank line. Blank lines
    // belonging to an edit still have a '+' or '-' prefix.
    while lines.peek().is_some() {
        lines.next_if(|line| line.starts_with("diff --git "));
        lines.next_if(|line| line.starts_with("index "));
        let mut body = lines.clone();
        if body.next_if(|line| line.starts_with("--- ")).is_some()
            && body.next_if(|line| line.starts_with("+++ ")).is_some()
        {
            lines = body;
        }
        for line in lines.by_ref().take_while(|line| !line.is_empty()) {
            if line.starts_with('\\') {
                return Err("no-newline records are ambiguous".into());
            }
            if let Some(line) = line.strip_prefix('-') {
                old.push(line.into());
            } else if let Some(line) = line.strip_prefix('+') {
                new.push(line.into());
            } else if !line.trim().is_empty() {
                return Err("unsupported record shape".into());
            }
        }
    }
    if old.is_empty() && new.is_empty() {
        return Err("the recorded patch is empty".into());
    }
    let pre = tree_file(root, tree_oid, path)?;
    if old.is_empty() {
        if pre.is_some() {
            return Err("the patch has no context to locate its change".into());
        }
        return Ok(Some(FileState {
            content: joined_patch_file(&new, true),
            executable: false,
        }));
    }
    let Some(pre) = pre else {
        return Err("the file did not exist before this turn".into());
    };
    let executable = pre.executable;
    let mut text = String::from_utf8(pre.content)
        .map_err(|_| "text records cannot verify a binary file".to_owned())?;
    text = replace_unique_block(&text, &old, &new, false)?;
    Ok(Some(FileState {
        content: text.into_bytes(),
        executable,
    }))
}

fn joined_patch_file(lines: &[String], trailing_newline: bool) -> Vec<u8> {
    let mut text = lines.join("\n");
    if trailing_newline && !lines.is_empty() {
        text.push('\n');
    }
    text.into_bytes()
}

fn replace_unique_block(
    text: &str,
    old: &[String],
    new: &[String],
    anchor_end: bool,
) -> Result<String, String> {
    if old.is_empty() {
        return Err("the patch has no context to locate its change".into());
    }
    let trailing_newline = text.ends_with('\n');
    let lines: Vec<&str> = if text.is_empty() {
        Vec::new()
    } else {
        text.split_terminator('\n').collect()
    };
    if old.len() > lines.len() {
        return Err("the recorded patch matches the checkpoint ambiguously".into());
    }
    let mut matches = Vec::new();
    for start in 0..=lines.len() - old.len() {
        let end = start + old.len();
        if lines[start..end]
            .iter()
            .zip(old)
            .all(|(line, expected)| line == expected)
            && (!anchor_end || end == lines.len())
        {
            matches.push((start, end));
        }
    }
    if matches.len() != 1 {
        return Err("the recorded patch matches the checkpoint ambiguously".into());
    }
    let (start, end) = matches[0];
    let mut output: Vec<String> = Vec::with_capacity(lines.len() - old.len() + new.len());
    output.extend(lines[..start].iter().map(|line| (*line).to_owned()));
    output.extend(new.iter().cloned());
    output.extend(lines[end..].iter().map(|line| (*line).to_owned()));
    let mut replaced = output.join("\n");
    if trailing_newline && !output.is_empty() {
        replaced.push('\n');
    }
    Ok(replaced)
}

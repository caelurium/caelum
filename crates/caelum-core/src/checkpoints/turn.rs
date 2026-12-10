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
    if current != expected {
        return Err(format!(
            "Undo stopped: {} changed outside this turn. No files were restored.",
            edit.path
        ));
    }
    Ok(())
}

fn tree_file(root: &Path, tree_oid: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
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
    let blob = run_git(root, &["cat-file", "blob", oid], None)?;
    if !blob.status.success() {
        return Err(stderr_or("read checkpoint file", &blob));
    }
    Ok(Some(blob.stdout))
}

fn worktree_file(root: &Path, path: &str) -> Result<Option<Vec<u8>>, String> {
    let target = root.join(path);
    match target.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => Err("the checkout path is a symlink".into()),
        Ok(meta) if meta.is_dir() => Err("the checkout path is a directory".into()),
        Ok(_) => fs::read(&target)
            .map(Some)
            .map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn expected_after_image(
    root: &Path,
    tree_oid: &str,
    path: &str,
    patch: &str,
) -> Result<Option<Vec<u8>>, String> {
    if patch.trim().is_empty() {
        return Err("the turn has no recorded patch for this file".into());
    }
    if patch.contains("GIT binary patch")
        || patch.contains("Binary files ")
        || patch.contains("rename from ")
        || patch.contains("rename to ")
        || patch.contains("copy from ")
        || patch.contains("copy to ")
        || patch.contains("old mode ")
        || patch.contains("new mode ")
        || patch.contains("similarity index ")
    {
        return Err("binary or renamed records cannot be verified".into());
    }
    if patch.contains("*** Update File: ")
        || patch.contains("*** Add File: ")
        || patch.contains("*** Delete File: ")
        || patch.contains("*** Move to: ")
    {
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
) -> Result<Option<Vec<u8>>, String> {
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
    let oid = meta
        .split(|&b| b == b' ')
        .nth(1)
        .ok_or_else(|| "Patched checkpoint object ID is missing.".to_owned())?;
    let oid = std::str::from_utf8(oid)
        .map_err(|_| "Patched checkpoint object ID is not UTF-8.".to_owned())?;
    let blob = run_git(root, &["cat-file", "blob", oid], None)?;
    if !blob.status.success() {
        return Err(stderr_or("read patched checkpoint file", &blob));
    }
    Ok(Some(blob.stdout))
}

fn begin_patch_after_image(
    root: &Path,
    tree_oid: &str,
    path: &str,
    patch: &str,
) -> Result<Option<Vec<u8>>, String> {
    enum Kind {
        Update,
        Add,
        Delete,
    }
    let mut kind: Option<Kind> = None;
    let mut recorded_path = String::new();
    let mut hunks: Vec<(Vec<String>, Vec<String>)> = Vec::new();
    let mut additions: Vec<String> = Vec::new();
    let mut hunk: Option<(Vec<String>, Vec<String>)> = None;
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
        if let Some(next) = line.strip_prefix("*** Move to: ") {
            let _ = next;
            return Err("renamed records cannot be verified".into());
        }
        if line.starts_with("*** End of File") {
            end_of_file = true;
            continue;
        }
        if line.starts_with("@@") {
            if let Some(done) = hunk.take() {
                hunks.push(done);
            }
            hunk = Some((Vec::new(), Vec::new()));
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
                let Some((old, new)) = hunk.as_mut() else {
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
            Ok(Some(joined_patch_file(&additions, !end_of_file)))
        }
        Some(Kind::Update) => {
            let Some(pre) = pre else {
                return Err("the file did not exist before this turn".into());
            };
            let mut text = String::from_utf8(pre)
                .map_err(|_| "text records cannot verify a binary file".to_owned())?;
            for (old, new) in hunks {
                text = replace_unique_block(&text, &old, &new)?;
            }
            if end_of_file {
                while text.ends_with('\n') {
                    text.pop();
                }
            }
            Ok(Some(text.into_bytes()))
        }
        None => Err("record has no file marker".into()),
    }
}

fn fragment_after_image(
    root: &Path,
    tree_oid: &str,
    path: &str,
    patch: &str,
) -> Result<Option<Vec<u8>>, String> {
    let mut old = Vec::new();
    let mut new = Vec::new();
    for line in patch.lines() {
        if line.starts_with("diff --git ")
            || line.starts_with("index ")
            || line.starts_with("--- ")
            || line.starts_with("+++ ")
        {
            continue;
        }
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
    if old.is_empty() && new.is_empty() {
        return Err("the recorded patch is empty".into());
    }
    let pre = tree_file(root, tree_oid, path)?;
    if old.is_empty() {
        if pre.is_some() {
            return Err("the patch has no context to locate its change".into());
        }
        return Ok(Some(joined_patch_file(&new, true)));
    }
    let Some(pre) = pre else {
        return Err("the file did not exist before this turn".into());
    };
    let mut text = String::from_utf8(pre)
        .map_err(|_| "text records cannot verify a binary file".to_owned())?;
    text = replace_unique_block(&text, &old, &new)?;
    Ok(Some(text.into_bytes()))
}

fn joined_patch_file(lines: &[String], trailing_newline: bool) -> Vec<u8> {
    let mut text = lines.join("\n");
    if trailing_newline && !lines.is_empty() {
        text.push('\n');
    }
    text.into_bytes()
}

fn replace_unique_block(text: &str, old: &[String], new: &[String]) -> Result<String, String> {
    if old.is_empty() {
        return Err("the patch has no context to locate its change".into());
    }
    let needle = old.join("\n");
    let replacement = new.join("\n");
    let mut matches = Vec::new();
    let mut from = 0;
    while let Some(offset) = text[from..].find(&needle) {
        let start = from + offset;
        let end = start + needle.len();
        let before_ok = start == 0 || text.as_bytes()[start - 1] == b'\n';
        let after_ok = end == text.len() || text.as_bytes()[end] == b'\n';
        if before_ok && after_ok {
            matches.push((start, end));
        }
        from = start + 1;
    }
    if matches.len() != 1 {
        return Err("the recorded patch matches the checkpoint ambiguously".into());
    }
    let (mut start, mut end) = matches[0];
    if replacement.is_empty() {
        if text[end..].starts_with('\n') {
            end += 1;
        } else if text[..start].ends_with('\n') {
            start -= 1;
        }
    }
    let mut replaced = String::with_capacity(text.len() + replacement.len());
    replaced.push_str(&text[..start]);
    replaced.push_str(&replacement);
    replaced.push_str(&text[end..]);
    Ok(replaced)
}

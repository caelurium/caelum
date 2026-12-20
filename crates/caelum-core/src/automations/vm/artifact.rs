//! Bounded diff, transcript and session artifacts captured before the VM is deleted.
mod read_only;

use super::quote;

use super::super::super::remote::native::{AutomationOutput, AutomationSession};
use super::super::{AutomationProvider, Policy};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) const MAX_PATCH_BYTES: usize = 8 * 1024 * 1024;
const MAX_STATUS_BYTES: usize = 1024 * 1024;
const MAX_TEXT_BYTES: usize = 64 * 1024;
const MAX_SESSION_BYTES: usize = 1024 * 1024;
const MAX_MESSAGE_BYTES: usize = 256 * 1024;
const MAX_ARTIFACT_DIRECTORIES: usize = 220;
const SESSION_FILE: &str = "session.md";
const PATCH_FILE: &str = "changes.patch";
const SUMMARY_FILE: &str = "summary.txt";
const TRANSCRIPT_FILE: &str = "provider.jsonl";

pub(super) struct Artifact {
    pub directory: PathBuf,
}

pub(super) struct Summary {
    pub detail: String,
    pub patch: Patch,
}

pub(super) enum Patch {
    Empty,
    Saved,
    Unavailable,
}

pub(super) struct Session<'a> {
    pub run_id: &'a str,
    pub provider: AutomationProvider,
    pub prompt: &'a str,
    pub status: &'a str,
    pub message: &'a str,
    pub session_id: Option<&'a str>,
    pub root: Option<&'a str>,
    pub summary: Option<&'a Summary>,
}

/// Locally retained files for one completed VM run. Every path is rechecked as
/// a regular file below the artifact root so a saved `run_id` cannot escape it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunArtifact {
    pub directory: PathBuf,
    pub session: Option<PathBuf>,
    pub patch: Option<PathBuf>,
    pub transcript: Option<PathBuf>,
}

impl Artifact {
    pub(super) fn begin(run_id: &str) -> Result<Self, String> {
        Self::begin_at(&default_root(), run_id)
    }

    pub(super) fn begin_at(root: &Path, run_id: &str) -> Result<Self, String> {
        let root = prepare_root(root)?;
        prune(&root, MAX_ARTIFACT_DIRECTORIES);
        let directory = root.join(safe_name(run_id));
        if let Ok(metadata) = fs::symlink_metadata(&directory) {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err("The automation artifact path is not a private directory.".into());
            }
            fs::remove_dir_all(&directory).map_err(|error| error.to_string())?;
        }
        fs::create_dir(&directory).map_err(|error| error.to_string())?;
        restrict(&directory, 0o700)?;
        let artifact = Self { directory };
        write_private(&artifact.transcript(), b"")?;
        Ok(artifact)
    }

    pub(super) fn transcript(&self) -> PathBuf {
        self.directory.join(TRANSCRIPT_FILE)
    }
}

pub(super) trait Checkout {
    fn exec_unrecorded(
        &self,
        script: &str,
        timeout: Duration,
        limit: usize,
    ) -> Result<AutomationOutput, String>;
}

impl Checkout for AutomationSession {
    fn exec_unrecorded(
        &self,
        script: &str,
        timeout: Duration,
        limit: usize,
    ) -> Result<AutomationOutput, String> {
        self.exec_unrecorded(script, timeout, limit)
    }
}

pub(super) fn inspect(
    session: &impl Checkout,
    root: &str,
    pin: &str,
    artifact: &Artifact,
    policy: Policy,
) -> (Result<(), String>, Result<Summary, String>) {
    // Capture evidence even if the checkout violates the policy, and keep the
    // policy failure even if the subsequent diff transfer fails.
    let verified = read_only::verify(session, root, pin, policy);
    let captured = capture(session, root, pin, artifact, policy);
    (verified, captured)
}

fn capture(
    session: &impl Checkout,
    root: &str,
    base_oid: &str,
    artifact: &Artifact,
    policy: Policy,
) -> Result<Summary, String> {
    capture_with(
        root,
        base_oid,
        artifact,
        policy,
        |script, timeout, limit| {
            let output = session.exec_unrecorded(script, timeout, limit)?;
            if output.code != 0 {
                return Err(format!("VM command exited with status {}.", output.code));
            }
            Ok(output.stdout)
        },
    )
    .map_err(|error| format!("{error} Review the provider log and rerun or use a local worktree."))
}

pub(super) fn capture_with(
    root: &str,
    base_oid: &str,
    artifact: &Artifact,
    policy: Policy,
    exec: impl Fn(&str, Duration, usize) -> Result<Vec<u8>, String>,
) -> Result<Summary, String> {
    if !valid_oid(base_oid) {
        return Err("The automation checkout is not pinned to a valid commit.".into());
    }
    let status_script = format!(
        "cd -P {} && test \"$PWD\" = {} && git -c color.ui=false status --porcelain=v2 -z --untracked-files=all --no-renames",
        quote(root),
        quote(root)
    );
    let status = exec(&status_script, Duration::from_secs(60), MAX_STATUS_BYTES)
        .map_err(|error| format!("Could not read the automation VM checkout status: {error}"))?;
    let files = status
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
        .count();
    let violation = (files > 0 && matches!(policy, Policy::ReadOnly))
        .then(|| changed_paths(&status))
        .map(|names| format!("The read-only automation changed {files} checkout path(s): {names}"));

    let stage_script = format!(
        "set -eu\ncd -P {root}\ntest \"$PWD\" = {root}\nstage=$(mktemp -d /tmp/caelum-artifact.XXXXXX)\nprintf '%s\\n' \"$stage\"\ngit -c core.hooksPath=/dev/null add -N -A --\ngit -c color.ui=false -c core.quotepath=false -c core.hooksPath=/dev/null diff --no-ext-diff --no-textconv --binary {base} -- > \"$stage/changes.patch\"\ngit -c color.ui=false -c core.quotepath=false -c core.hooksPath=/dev/null diff --numstat {base} -- > \"$stage/numstat\"\ngit -c color.ui=false -c core.quotepath=false -c core.hooksPath=/dev/null diff --stat {base} -- > \"$stage/stat\"\nwc -c < \"$stage/changes.patch\"\n",
        root = quote(root),
        base = quote(base_oid)
    );
    let staged = exec(&stage_script, Duration::from_secs(90), MAX_TEXT_BYTES)
        .map_err(|error| format!("Could not prepare the automation diff on the VM: {error}"))?;
    let text = String::from_utf8(staged)
        .map_err(|_| "The automation VM returned an invalid diff size.")?;
    let lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    let stage = lines
        .first()
        .filter(|line| {
            line.starts_with("/tmp/caelum-artifact.")
                && line.len() <= 128
                && !line.contains("..")
                && line
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '/' | '.' | '-' | '_'))
        })
        .ok_or("The automation VM did not create a safe artifact directory.")?;
    let size = lines
        .last()
        .and_then(|line| line.parse::<usize>().ok())
        .ok_or("The automation VM returned an invalid diff size.")?;
    // Collect the summary first: the connection may fail during the larger transfer.
    let read = |name: &str, seconds, limit| {
        exec(
            &format!("cat -- {}", quote(&format!("{stage}/{name}"))),
            Duration::from_secs(seconds),
            limit,
        )
    };
    let mut detail = format!("Base commit: {base_oid}\n{files} changed file(s)");
    if let Ok(numstat) = read("numstat", 30, MAX_TEXT_BYTES) {
        let (additions, deletions) = totals(&numstat);
        detail.push_str(&format!(", +{additions} -{deletions}"));
    }
    let stat = read("stat", 30, MAX_TEXT_BYTES)
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .unwrap_or_else(|_| changed_paths(&status));
    if !stat.is_empty() {
        detail.push('\n');
        detail.push_str(&stat);
    }
    if let Some(violation) = &violation {
        detail.push('\n');
        detail.push_str(violation);
    }
    let patch = match save_patch(artifact, size, || read(PATCH_FILE, 60, MAX_PATCH_BYTES)) {
        Ok(patch) => patch,
        Err(error) => {
            // Put recovery guidance before potentially large stats in the bounded Inbox.
            detail = format!(
                "Patch not saved: {error} Review the summary and provider log, then rerun with fewer changes or use a local worktree.\n{detail}"
            );
            Patch::Unavailable
        }
    };
    let _ = exec(
        &format!("rm -rf -- {}", quote(stage)),
        Duration::from_secs(20),
        1024,
    );
    write_private(&artifact.directory.join(SUMMARY_FILE), detail.as_bytes())?;
    Ok(Summary { detail, patch })
}

fn save_patch(
    artifact: &Artifact,
    size: usize,
    read: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<Patch, String> {
    if size == 0 {
        return Ok(Patch::Empty);
    }
    if size > MAX_PATCH_BYTES {
        return Err(format!(
            "The diff ({size} bytes) exceeds the {} MiB limit.",
            MAX_PATCH_BYTES / (1024 * 1024)
        ));
    }
    let bytes = read().map_err(|error| format!("Transfer failed: {error}"))?;
    if bytes.len() != size {
        return Err(format!(
            "Incomplete transfer: expected {size} bytes, received {}.",
            bytes.len()
        ));
    }
    // Lookup treats the final filename as proof of a complete patch.
    let mut temp =
        tempfile::NamedTempFile::new_in(&artifact.directory).map_err(|error| error.to_string())?;
    temp.write_all(&bytes)
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|error| error.to_string())?;
    temp.persist(artifact.directory.join(PATCH_FILE))
        .map_err(|error| error.to_string())?;
    Ok(Patch::Saved)
}

pub(super) fn write_session(artifact: &Artifact, session: &Session<'_>) -> Result<(), String> {
    let mut body = String::new();
    body.push_str("# Fresh VM automation\n\n");
    body.push_str(&format!("- Run: `{}`\n", clean(session.run_id, 200)));
    body.push_str(&format!("- Provider: {}\n", session.provider.as_str()));
    body.push_str("- Execution: Fresh VM\n");
    body.push_str(&format!("- Status: {}\n", clean(session.status, 40)));
    if let Some(id) = session.session_id {
        body.push_str(&format!(
            "- Provider session: `{}` (VM only)\n",
            clean(id, 200)
        ));
    } else {
        body.push_str("- Provider session: unavailable\n");
    }
    if let Some(root) = session.root {
        body.push_str(&format!("- VM checkout: `{}`\n", clean(root, 4096)));
    }
    if let Some(summary) = session.summary {
        match &summary.patch {
            Patch::Saved => body.push_str(&format!("- Patch: [{PATCH_FILE}]({PATCH_FILE})\n")),
            Patch::Empty => body.push_str("- Patch: no changes\n"),
            Patch::Unavailable => body.push_str("- Patch: not saved\n"),
        }
    } else {
        body.push_str("- Patch: unavailable\n");
    }
    if artifact.transcript().is_file() {
        body.push_str(&format!(
            "- Provider log: [{TRANSCRIPT_FILE}]({TRANSCRIPT_FILE})\n"
        ));
    }
    body.push_str("\n## Prompt\n\n");
    body.push_str(&clean(session.prompt, MAX_MESSAGE_BYTES));
    body.push_str("\n\n## Result\n\n");
    body.push_str(&clean(session.message, MAX_MESSAGE_BYTES));
    if let Some(summary) = session.summary {
        body.push_str("\n\n## Diff summary\n\n");
        body.push_str(&clean(&summary.detail, MAX_TEXT_BYTES));
    }
    body.push('\n');
    if body.len() > MAX_SESSION_BYTES {
        body = bounded(&body, MAX_SESSION_BYTES);
    }
    write_private(&artifact.directory.join(SESSION_FILE), body.as_bytes())
}

pub fn lookup(run_id: &str) -> Option<RunArtifact> {
    lookup_at(&default_root(), run_id)
}

pub fn lookup_at(root: &Path, run_id: &str) -> Option<RunArtifact> {
    let root_metadata = fs::symlink_metadata(root).ok()?;
    if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
        return None;
    }
    let root = fs::canonicalize(root).ok()?;
    let directory = root.join(safe_name(run_id));
    let metadata = fs::symlink_metadata(&directory).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return None;
    }
    let directory = fs::canonicalize(&directory).ok()?;
    if !directory.starts_with(&root) {
        return None;
    }
    let session = regular_file(&directory.join(SESSION_FILE));
    let patch = regular_file(&directory.join(PATCH_FILE));
    let transcript = regular_file(&directory.join(TRANSCRIPT_FILE));
    if session.is_none() && patch.is_none() && transcript.is_none() {
        return None;
    }
    Some(RunArtifact {
        directory,
        session,
        patch,
        transcript,
    })
}

fn default_root() -> PathBuf {
    crate::application::Store::default_path().with_file_name("automation-artifacts")
}

fn prepare_root(root: &Path) -> Result<PathBuf, String> {
    let root = if root.is_absolute() {
        root.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| error.to_string())?
            .join(root)
    };
    if let Ok(metadata) = fs::symlink_metadata(&root) {
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err("The automation artifact root is not a private directory.".into());
        }
    } else {
        fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    }
    let root = fs::canonicalize(&root).map_err(|error| error.to_string())?;
    restrict(&root, 0o700)?;
    Ok(root)
}

fn regular_file(path: &Path) -> Option<PathBuf> {
    let metadata = fs::symlink_metadata(path).ok()?;
    (metadata.is_file() && !metadata.file_type().is_symlink()).then(|| path.to_path_buf())
}

fn prune(root: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut directories = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file_type = entry.file_type().ok()?;
            if !file_type.is_dir() || file_type.is_symlink() {
                return None;
            }
            let metadata = entry.metadata().ok()?;
            let modified = metadata
                .modified()
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            Some((modified, entry.path()))
        })
        .collect::<Vec<_>>();
    if directories.len() < keep {
        return;
    }
    directories.sort_by_key(|(modified, _)| *modified);
    let remove = directories.len().saturating_sub(keep) + 1;
    for (_, directory) in directories.into_iter().take(remove) {
        let _ = fs::remove_dir_all(directory);
    }
}

fn clean(value: &str, limit: usize) -> String {
    bounded(value, limit)
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect()
}

fn bounded(value: &str, limit: usize) -> String {
    if value.len() <= limit {
        return value.to_owned();
    }
    let mut end = limit.saturating_sub('…'.len_utf8());
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &value[..end])
}

fn changed_paths(status: &[u8]) -> String {
    let mut paths = Vec::new();
    for entry in status
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let text = String::from_utf8_lossy(entry);
        let fields = match entry[0] {
            b'1' => 9,
            b'u' => 11,
            _ => 2,
        };
        let Some(path) = text.splitn(fields, ' ').nth(fields - 1) else {
            continue;
        };
        paths.push(project_relative(path));
        if paths.len() == 4 {
            break;
        }
    }
    let more = status
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
        .count()
        .saturating_sub(paths.len());
    let mut joined = paths.join(", ");
    if more > 0 {
        joined.push_str(&format!(" and {more} more"));
    }
    joined
}

fn project_relative(path: &str) -> String {
    let path = path.trim_matches('"');
    path.chars()
        .filter(|ch| !ch.is_control())
        .take(160)
        .collect()
}

fn totals(numstat: &[u8]) -> (u64, u64) {
    String::from_utf8_lossy(numstat)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            Some((
                fields.next()?.parse::<u64>().ok()?,
                fields.next()?.parse::<u64>().ok()?,
            ))
        })
        .fold((0, 0), |(add, del), (a, d)| (add + a, del + d))
}

fn safe_name(run_id: &str) -> String {
    let mut safe = run_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                ch
            } else {
                '-'
            }
        })
        .take(80)
        .collect::<String>();
    if safe.trim_matches('-').is_empty() {
        safe = "run".into();
    }
    safe
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        restrict(parent, 0o700)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    restrict(path, 0o600)
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|error| error.to_string())
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}

pub(super) fn valid_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hex_object_ids_are_pinned() {
        assert!(valid_oid(&"a".repeat(40)));
        assert!(valid_oid(&"B".repeat(64)));
        assert!(!valid_oid("main"));
        assert!(!valid_oid(&"g".repeat(40)));
    }

    #[test]
    fn numstat_totals_skip_binary_rows() {
        let totals = totals(b"2\t1\tsrc/a.rs\n-\t-\timage.png\n3\t4\tb\n");
        assert_eq!(totals, (5, 5));
    }

    #[test]
    fn artifact_ids_cannot_escape_the_artifact_root() {
        let name = safe_name("../../etc/passwd");
        assert!(!name.contains('/'));
        assert!(!name.contains(".."));
        assert_eq!(safe_name("a***b"), "a---b");
        assert_eq!(safe_name("***"), "run");
        assert_eq!(safe_name(""), "run");
    }

    #[test]
    fn read_only_messages_name_paths_without_controls() {
        let status = b"1 .M N... 100644 100644 100644 abc abc src/\x1b[31mfile.rs\0";
        assert_eq!(changed_paths(status), "src/[31mfile.rs");
    }

    #[test]
    fn local_artifacts_are_bounded_private_and_independent() {
        let root = tempfile::tempdir().unwrap();
        let artifact = Artifact::begin_at(root.path(), "run-a/b").unwrap();
        let summary = Summary {
            detail: "1 changed file(s), +1 -1".into(),
            patch: Patch::Saved,
        };
        write_session(
            &artifact,
            &Session {
                run_id: "run-a/b",
                provider: AutomationProvider::OpenCode,
                prompt: "Review\n\u{7}the checkout",
                status: "failed",
                message: "The VM was deleted before the provider answered.",
                session_id: Some("ses_deleted"),
                root: Some("/workspace/project"),
                summary: Some(&summary),
            },
        )
        .unwrap();
        write_private(
            &artifact.directory.join(PATCH_FILE),
            b"diff --git a/a b/a\n",
        )
        .unwrap();
        let found = lookup_at(root.path(), "run-a/b").unwrap();
        assert_eq!(found.directory, artifact.directory);
        assert!(found.session.is_some());
        assert!(found.patch.is_some());
        assert!(found.transcript.is_some());
        let session = fs::read_to_string(found.session.unwrap()).unwrap();
        assert!(session.contains("Fresh VM automation"));
        assert!(session.contains("ses_deleted"));
        assert!(session.contains("Review\nthe checkout"));
        assert!(!session.contains('\u{7}'));
        assert!(session.contains("[changes.patch](changes.patch)"));
    }

    #[cfg(unix)]
    #[test]
    fn artifact_lookup_rejects_symlinked_directories_and_files() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("session.md"), "secret").unwrap();
        symlink(outside.path(), root.path().join("run-link")).unwrap();
        assert!(lookup_at(root.path(), "run-link").is_none());

        let artifact = Artifact::begin_at(root.path(), "run-file").unwrap();
        fs::write(artifact.directory.join(SESSION_FILE), "local session").unwrap();
        fs::remove_file(artifact.directory.join(SESSION_FILE)).unwrap();
        symlink(
            outside.path().join("session.md"),
            artifact.directory.join(SESSION_FILE),
        )
        .unwrap();
        let found = lookup_at(root.path(), "run-file").unwrap();
        assert!(found.session.is_none());
        assert!(found.transcript.is_some());
    }

    #[test]
    fn old_artifacts_are_pruned_before_a_new_run_starts() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..4 {
            fs::create_dir(root.path().join(format!("run-{index}"))).unwrap();
        }
        prune(root.path(), 3);
        let remaining = fs::read_dir(root.path()).unwrap().count();
        assert_eq!(remaining, 2);
        Artifact::begin_at(root.path(), "run-new").unwrap();
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 3);
    }
}

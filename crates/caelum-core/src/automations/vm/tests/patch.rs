use super::*;
use std::{fs, process::Command};

fn run_command(root: &Path, program: &str, args: &[&str]) -> Vec<u8> {
    let output = Command::new(program)
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn git(root: &Path, args: &[&str]) -> String {
    String::from_utf8(run_command(root, "git", args))
        .unwrap()
        .trim()
        .to_owned()
}

#[test]
fn complete_binary_patches_survive_vm_deletion_through_the_inclusive_limit() {
    for size in [artifact::MAX_PATCH_BYTES - 1, artifact::MAX_PATCH_BYTES] {
        check_patch(size, Ok, None);
    }
}

#[test]
fn oversized_binary_patch_fails_a_successful_turn_without_downloading_a_prefix() {
    let size = artifact::MAX_PATCH_BYTES + 1;
    check_patch(
        size,
        |_| panic!("oversized patch requested"),
        Some(&format!("{size} bytes) exceeds the 8 MiB limit")),
    );
}

#[test]
fn short_successful_transfer_fails_the_turn_and_retains_the_summary() {
    check_patch(
        4096,
        |mut bytes| {
            bytes.pop();
            Ok(bytes)
        },
        Some("expected 4096 bytes, received 4095"),
    );
}

#[test]
fn interrupted_transfer_preserves_the_summary_and_reports_the_cause() {
    check_patch(
        4096,
        |_| Err("Connection closed.".into()),
        Some("Transfer failed: Connection closed."),
    );
}

fn check_patch(
    size: usize,
    transfer: impl Fn(Vec<u8>) -> Result<Vec<u8>, String>,
    failure: Option<&str>,
) {
    let repo = tempfile::tempdir().unwrap();
    let base = repo.path();
    git(base, &["init", "-q"]);
    git(base, &["config", "user.name", "Test"]);
    git(base, &["config", "user.email", "test@example.com"]);
    fs::write(base.join("tracked.txt"), "before\n").unwrap();
    fs::write(base.join("deleted.txt"), "delete me\n").unwrap();
    git(base, &["add", "-A"]);
    git(base, &["commit", "-qm", "base"]);
    let pin = git(base, &["rev-parse", "HEAD"]);

    let vm = tempfile::tempdir().unwrap();
    let root = vm.path().canonicalize().unwrap();
    git(&root, &["clone", "-q", base.to_str().unwrap(), "."]);
    fs::remove_file(root.join("deleted.txt")).unwrap();
    fs::write(root.join("new.bin"), b"\0binary\xff\n").unwrap();
    // Calibrate the text hunk to the exact boundary, including Git's binary
    // encoding, file headers and deletion. Leave the binary untracked.
    fs::write(root.join("tracked.txt"), "x\n").unwrap();
    git(&root, &["add", "-N", "-A"]);
    let sample = run_command(&root, "git", &["diff", "--binary", "HEAD"]);
    assert!(String::from_utf8_lossy(&sample).contains("GIT binary patch"));
    git(&root, &["reset", "-q"]);
    let padding = "x".repeat(size - sample.len() + 1);
    fs::write(root.join("tracked.txt"), format!("{padding}\n")).unwrap();

    let artifacts = tempfile::tempdir().unwrap();
    let artifact = artifact::Artifact::begin_at(artifacts.path(), "run").unwrap();
    let log = b"{\"type\":\"turn.completed\"}\n";
    fs::write(artifact.transcript(), log).unwrap();
    let summary = artifact::capture_with(
        root.to_str().unwrap(),
        &pin,
        &artifact,
        Policy::WorktreeWrite,
        |script, _, limit| {
            let bytes = run_command(&root, "sh", &["-c", script]);
            assert!(bytes.len() <= limit);
            if script.contains("changes.patch") && !script.contains("git ") {
                assert_eq!(bytes.len(), size);
                return transfer(bytes);
            }
            Ok(bytes)
        },
    )
    .unwrap();
    git(&root, &["add", "-A"]);
    let expected_tree = git(&root, &["write-tree"]);
    vm.close().unwrap();
    let turn = Turn {
        message: "Updated the files.".into(),
        session_id: "session-1".into(),
    };
    let outcome = save_outcome(
        &artifact,
        "run",
        AutomationProvider::Codex,
        "Update the files",
        Ok((turn, summary)),
    );
    assert_eq!(outcome.session_id.as_deref(), Some("session-1"));
    assert!(outcome.checkout.is_none());
    let found = artifact::lookup_at(artifacts.path(), "run").unwrap();
    let session = fs::read_to_string(found.session.unwrap()).unwrap();
    assert_eq!(fs::read(found.transcript.unwrap()).unwrap(), log);
    assert!(session.contains("Updated the files."));
    assert!(session.contains("new.bin"));
    let recorded = session
        .lines()
        .find_map(|line| line.strip_prefix("Base commit: "))
        .unwrap();
    assert_eq!(recorded, pin);
    if let Some(reason) = failure {
        let detail = outcome.result.unwrap_err();
        for text in [&session, &detail] {
            assert!(text.contains(reason), "{text}");
            assert!(text.contains("rerun"));
            assert!(text.contains("local worktree"));
            assert!(!text.contains("changes.patch"));
        }
        assert!(session.contains("Status: failed"));
        assert!(found.patch.is_none());
        let summary = fs::read_to_string(found.directory.join("summary.txt")).unwrap();
        assert!(summary.contains("new.bin"));
        assert!(summary.contains("deleted.txt"));
    } else {
        outcome.result.unwrap();
        assert!(session.contains("Status: succeeded"));
        assert!(session.contains("[changes.patch](changes.patch)"));
        let patch = found.patch.unwrap();
        assert_eq!(fs::metadata(&patch).unwrap().len(), size as u64);
        git(base, &["switch", "--detach", recorded]);
        git(base, &["apply", "--index", patch.to_str().unwrap()]);
        assert_eq!(git(base, &["write-tree"]), expected_tree);
    }
}

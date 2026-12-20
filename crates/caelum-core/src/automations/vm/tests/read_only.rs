use super::*;
use crate::automations::{
    model::now_ms,
    store::Store,
    tests::{wait_until, TempDirectory},
    AutomationService, AutomationSpec, ExecutionTarget, Trigger,
};
use crate::remote::native::AutomationOutput;
use std::{fs, process::Command};

struct LocalCheckout<'a>(&'a Path);

impl artifact::Checkout for LocalCheckout<'_> {
    fn exec_unrecorded(
        &self,
        script: &str,
        _: Duration,
        limit: usize,
    ) -> Result<AutomationOutput, String> {
        let output = shell(self.0, script);
        assert!(output.stdout.len() <= limit);
        Ok(output)
    }
}

// Run the VM's capture scripts against a disposable checkout instead of SSH.
fn shell(directory: &Path, script: &str) -> AutomationOutput {
    let output = Command::new("sh")
        .args(["-ec", script])
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{script}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    AutomationOutput {
        code: 0,
        stdout: output.stdout,
        stderr: output.stderr,
    }
}

fn simulate(policy: Policy, change: &str, cleanup: Result<(), String>) -> (String, String, String) {
    let directory = TempDirectory::new("vm-result");
    let mut store = Store::open(directory.database()).unwrap();
    let spec = AutomationSpec {
        name: "Review".into(),
        prompt: "Inspect the checkout.".into(),
        trigger: Trigger::Manual,
        policy,
        provider: AutomationProvider::Codex,
        target: ExecutionTarget::FreshVm,
        model: None,
        effort: None,
    };
    let definition = store
        .save_definition("project", None, spec, None, now_ms())
        .unwrap();
    store.enqueue_manual(&definition, now_ms()).unwrap();
    let run = store.claim_next(now_ms(), 1, 1).unwrap().unwrap();
    let artifacts = directory.path().join("artifacts");
    let artifact = artifact::Artifact::begin_at(&artifacts, &run.id).unwrap();
    let checkout = tempfile::tempdir().unwrap();
    let root = checkout.path().canonicalize().unwrap();
    let base = shell(
        &root,
        "git init -q
         git config user.name Test
         git config user.email test@example.com
         echo original > tracked
         echo ignored > .gitignore
         git add .
         git commit -qm initial
         git switch -q --detach
         git rev-parse HEAD",
    );
    let pin = String::from_utf8(base.stdout).unwrap();
    shell(&root, change);
    let turn = Turn {
        message: "Review complete.".into(),
        session_id: "session-1".into(),
    };
    let outcome = execute_with(
        artifact,
        &run.id,
        &run.prompt,
        run.policy,
        run.provider,
        None,
        None,
        |request, artifact| {
            let session = LocalCheckout(&root);
            let path = root.to_str().unwrap();
            let (verified, captured) =
                artifact::inspect(&session, path, pin.trim(), artifact, request.policy);
            finish(Ok(turn), verified, captured, path.into(), || {
                checkout.close().unwrap();
                cleanup
            })
        },
    );
    assert!(!root.exists());
    let status = if outcome.result.is_ok() {
        "succeeded"
    } else {
        "failed"
    };
    assert!(store
        .finish_run(
            &run.id,
            outcome.result,
            outcome.checkout.as_deref(),
            outcome.session_id.as_deref(),
            now_ms(),
        )
        .unwrap());
    drop(store);

    let service = AutomationService::open_at(directory.database());
    wait_until("reopened Inbox", Duration::from_secs(3), || {
        !service.snapshot().1.is_empty()
    });
    let inbox = service.snapshot().1.remove(0);
    assert_eq!(inbox.id, run.id);
    assert_eq!(inbox.status, status);
    assert!(inbox.terminal && !inbox.read && !inbox.archived);
    assert_eq!(inbox.session_id.as_deref(), Some("session-1"));
    assert_eq!(inbox.target, ExecutionTarget::FreshVm);
    let saved = artifact::lookup_at(&artifacts, &run.id).unwrap();
    let session = fs::read_to_string(saved.session.unwrap()).unwrap();
    assert!(session.contains(&format!("- Status: {status}\n")));
    assert!(session.contains("session-1"));
    assert!(session.contains("Review complete."));
    assert!(saved.transcript.is_some());
    let patch = saved
        .patch
        .map(|path| fs::read_to_string(path).unwrap())
        .unwrap_or_default();
    (inbox.detail, session, patch)
}

#[test]
fn successful_turn_fails_in_session_and_reopened_inbox_for_each_checkout_change() {
    for (change, evidence) in [
        ("echo changed > tracked", "tracked"),
        ("echo changed > tracked; git add tracked", "tracked"),
        ("echo changed > 'new file'", "new file"),
        (
            "echo changed > tracked; git commit -qam edit; test -z \"$(git status --porcelain)\"",
            "HEAD from",
        ),
    ] {
        let (detail, session, patch) = simulate(Policy::ReadOnly, change, Ok(()));
        assert!(session.contains("- Status: failed"), "{change}: {session}");
        assert!(session.contains("[changes.patch]"));
        for text in [&detail, &session] {
            assert!(text.contains("read-only automation changed"), "{text}");
            assert!(text.contains(evidence), "{text}");
        }
        assert!(patch.contains("+changed"), "{patch}");
    }
}

#[test]
fn ignored_writes_fail_like_the_local_executor_and_cleanup_errors_are_additive() {
    let (detail, session, _) = simulate(
        Policy::ReadOnly,
        "echo changed > ignored",
        Err("Boat deletion failed".into()),
    );
    for text in [detail, session] {
        assert!(text.contains("read-only automation changed 1 checkout path(s): ignored"));
        assert!(text.contains("also not cleaned up: Boat deletion failed"));
    }
}

#[test]
fn clean_read_only_and_permitted_writes_succeed() {
    for (policy, change) in [
        (Policy::ReadOnly, ":"),
        (
            Policy::WorktreeWrite,
            "echo changed > tracked; git commit -qam edit; echo extra > new",
        ),
    ] {
        let (detail, session, patch) = simulate(policy, change, Ok(()));
        assert!(session.contains("- Status: succeeded"), "{session}");
        assert!(detail.contains("Review complete."));
        assert_eq!(patch.contains("+changed"), policy == Policy::WorktreeWrite);
    }
}

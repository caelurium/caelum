use super::*;

#[cfg(unix)]
mod read_only;

#[cfg(unix)]
fn run_command(root: &Path, program: &str, args: &[&str]) -> std::process::Output {
    let output = std::process::Command::new(program)
        .current_dir(root)
        // Git also reads the default global ignore file, including in capture scripts.
        .env("HOME", root)
        .env_remove("XDG_CONFIG_HOME")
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
    output
}

#[test]
fn detail_truncation_stays_on_a_utf8_boundary() {
    assert_eq!(bounded("abc€€", 7), "abc…");
    let text = format!("{}éabc", "a".repeat(MAX_DETAIL_BYTES - 4));
    let bounded = bounded(&text, MAX_DETAIL_BYTES);
    assert!(bounded.len() <= MAX_DETAIL_BYTES);
    assert!(bounded.ends_with('…'));
}

#[test]
fn cancelled_setup_keeps_unconfirmed_deletion_in_inbox_and_session() {
    let dir = tempfile::tempdir().unwrap();
    let artifact = artifact::Artifact::begin_at(dir.path(), "run").unwrap();
    let failure = setup_failure(
        format!("Automation cancelled. {}", "x".repeat(MAX_DETAIL_BYTES)),
        Err("Boat deletion failed".into()),
    );
    let outcome = save_outcome(
        &artifact,
        "run",
        AutomationProvider::Codex,
        "Review",
        Err(failure),
    );
    assert_eq!(
        cleanup_diagnostic(&outcome.result),
        Some("The fresh VM was also not cleaned up: Boat deletion failed.")
    );
    let detail = bounded(
        &outcome.result.unwrap_err(),
        crate::automations::model::MAX_DETAIL_BYTES,
    );
    let session = std::fs::read_to_string(artifact.directory.join("session.md")).unwrap();
    for text in [detail, session] {
        assert!(text.contains("not cleaned up: Boat deletion failed"));
        assert!(text.contains("Automation cancelled."));
    }
}

#[test]
fn reported_text_cannot_impersonate_a_failed_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let artifact = artifact::Artifact::begin_at(dir.path(), "run").unwrap();
    let outcome = save_outcome(
        &artifact,
        "run",
        AutomationProvider::Codex,
        "Review",
        Err(setup_failure(
            "The fresh VM was not cleaned up: quoted text.".into(),
            Ok(()),
        )),
    );
    assert!(cleanup_diagnostic(&outcome.result).is_none());
}

fn run_prompt(prompt: &str, policy: Policy, provider: AutomationProvider) -> Outcome {
    let outcome = execute(
        Path::new("/nonexistent/automation-project"),
        "run",
        prompt,
        policy,
        None,
        None,
        None,
        provider,
        None,
        None,
    );
    assert!(outcome.checkout.is_none());
    assert!(outcome.session_id.is_none());
    outcome
}

#[test]
fn empty_prompts_fail_before_any_vm_work() {
    let outcome = run_prompt(" ", Policy::ReadOnly, AutomationProvider::Codex);
    assert_eq!(
        outcome.result.unwrap_err(),
        "Automation prompt cannot be empty."
    );
}

#[test]
fn oversized_prompts_fail_before_any_vm_work() {
    let prompt = "a".repeat(MAX_PROMPT_BYTES + 1);
    let outcome = run_prompt(&prompt, Policy::WorktreeWrite, AutomationProvider::OpenCode);
    assert_eq!(
        outcome.result.unwrap_err(),
        format!("Automation prompt must be at most {MAX_PROMPT_BYTES} bytes.")
    );
}

#[test]
fn nul_prompts_fail_before_any_vm_work() {
    let outcome = run_prompt(
        "before\0after",
        Policy::ReadOnly,
        AutomationProvider::Antigravity,
    );
    assert_eq!(
        outcome.result.unwrap_err(),
        "Automation prompt cannot contain NUL bytes."
    );
}

#[test]
fn opencode_vm_selection_is_gated_before_the_run_closure() {
    use std::fs;
    const FORM: &str = "OpenCode model must use the provider/model form.";
    const EFFORT: &str = "OpenCode reasoning effort requires an explicit provider/model selection.";
    let root = tempfile::tempdir().unwrap();
    let run_id = "run";
    for (model, effort, expected) in [
        (Some("provider/"), None, FORM),
        (Some("/model"), None, FORM),
        (None, Some("high"), EFFORT),
    ] {
        let artifact = artifact::Artifact::begin_at(root.path(), run_id).unwrap();
        let outcome = execute_with(
            artifact,
            run_id,
            "Inspect the checkout.",
            Policy::ReadOnly,
            AutomationProvider::OpenCode,
            model,
            effort,
            |_, _| panic!("invalid OpenCode selection reached the run closure"),
        );
        let detail = outcome.result.unwrap_err();
        assert!(detail.contains(expected), "{detail}");
        assert!(outcome.checkout.is_none() && outcome.session_id.is_none());
        let saved = artifact::lookup_at(root.path(), run_id).unwrap();
        let session = fs::read_to_string(saved.session.unwrap()).unwrap();
        assert!(saved.transcript.is_some());
        assert!(session.contains("- Status: failed"), "{session}");
        assert!(session.contains(expected), "{session}");
        assert!(session.contains("Inspect the checkout."), "{session}");
    }
    for (provider, model, effort) in [
        (AutomationProvider::OpenCode, None, None),
        (AutomationProvider::OpenCode, Some("provider/model"), None),
        (
            AutomationProvider::OpenCode,
            Some("provider/model"),
            Some("high"),
        ),
        (AutomationProvider::Codex, Some("gpt-5"), None),
        (AutomationProvider::Antigravity, Some("gemini-3-pro"), None),
    ] {
        let artifact = artifact::Artifact::begin_at(root.path(), run_id).unwrap();
        let outcome = execute_with(
            artifact,
            run_id,
            "Inspect the checkout.",
            Policy::ReadOnly,
            provider,
            model,
            effort,
            |_, _| Err(setup("run reached")),
        );
        let detail = outcome.result.unwrap_err();
        assert!(detail.contains("run reached"), "{provider:?}: {detail}");
        assert!(outcome.checkout.is_none() && outcome.session_id.is_none());
    }
}

#[cfg(unix)]
mod patch;

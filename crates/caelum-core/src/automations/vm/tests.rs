use super::*;

#[cfg(unix)]
mod read_only;

#[test]
fn detail_truncation_stays_on_a_utf8_boundary() {
    let text = format!("{}é", "a".repeat(MAX_DETAIL_BYTES - 1));
    let bounded = bounded(&text, MAX_DETAIL_BYTES);
    assert!(bounded.len() <= MAX_DETAIL_BYTES);
    assert!(bounded.ends_with('…'));
    assert!(std::str::from_utf8(bounded.as_bytes()).is_ok());
}

#[test]
fn empty_prompts_fail_before_any_vm_work() {
    let outcome = execute(
        Path::new("/nonexistent/automation-project"),
        "run",
        " ",
        Policy::ReadOnly,
        None,
        None,
        None,
        AutomationProvider::Codex,
        None,
        None,
    );
    assert!(outcome.result.is_err());
    assert!(outcome.checkout.is_none());
    assert!(outcome.session_id.is_none());
}

#[test]
fn oversized_prompts_fail_before_any_vm_work() {
    let prompt = "a".repeat(MAX_PROMPT_BYTES + 1);
    let outcome = execute(
        Path::new("/nonexistent/automation-project"),
        "run",
        &prompt,
        Policy::WorktreeWrite,
        None,
        None,
        None,
        AutomationProvider::OpenCode,
        None,
        None,
    );
    assert!(outcome.result.is_err());
}

#[test]
fn nul_prompts_fail_before_any_vm_work() {
    let outcome = execute(
        Path::new("/nonexistent/automation-project"),
        "run",
        "before\0after",
        Policy::ReadOnly,
        None,
        None,
        None,
        AutomationProvider::Antigravity,
        None,
        None,
    );
    assert!(outcome.result.is_err());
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

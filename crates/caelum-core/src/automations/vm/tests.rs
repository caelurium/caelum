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

#[cfg(unix)]
mod patch;

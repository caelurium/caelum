use super::*;

#[cfg(unix)]
mod read_only;

#[test]
fn detail_truncation_stays_on_a_utf8_boundary() {
    assert_eq!(bounded("abc€€", 7), "abc…");
}

#[test]
fn invalid_prompts_fail_before_any_vm_work() {
    let oversized = "a".repeat(MAX_PROMPT_BYTES + 1);
    for (prompt, reason) in [
        (" ", "cannot be empty"),
        (&oversized, "at most"),
        ("before\0after", "NUL"),
    ] {
        let outcome = execute(
            Path::new("/nonexistent/automation-project"),
            "run",
            prompt,
            Policy::ReadOnly,
            None,
            None,
            None,
            AutomationProvider::Codex,
            None,
            None,
        );
        assert!(outcome.result.unwrap_err().contains(reason));
        assert!(outcome.checkout.is_none());
        assert!(outcome.session_id.is_none());
    }
}

#[cfg(unix)]
mod patch;

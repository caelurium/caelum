use super::format;
use chrono::{TimeZone, Utc};

fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
    Utc.with_ymd_and_hms(year, month, day, hour, minute, 0)
        .unwrap()
        .timestamp_millis()
}

#[test]
fn dismiss_only_removes_the_visible_automation_error() {
    let mut state = super::State {
        error: Some("missing artifact".into()),
        service_error: Some("storage unavailable".into()),
        ..Default::default()
    };
    assert_eq!(state.banner().unwrap(), "missing artifact");
    state.dismiss_error();
    assert_eq!(state.banner().unwrap(), "storage unavailable");
    state.dismiss_error();
    assert!(state.banner().is_none());
}

#[test]
fn due_uses_relative_time_then_exact_utc() {
    let now = utc(2026, 12, 4, 12, 0);
    assert_eq!(format::due(now, now + 30_000), "Next in <1m");
    assert_eq!(format::due(now, now + 90 * 60_000), "Next in 1h 30m");
    assert_eq!(
        format::due(now, utc(2026, 12, 18, 9, 0)),
        "Next Dec 18, 2026, 09:00 UTC"
    );
}

#[test]
fn utc_crosses_month_and_year_boundaries() {
    assert_eq!(
        format::utc(utc(2026, 12, 31, 23, 59)),
        "Dec 31, 2026, 23:59 UTC"
    );
    assert_eq!(format::utc(utc(2027, 1, 1, 0, 0)), "Jan 1, 2027, 00:00 UTC");
}

#[test]
fn run_attention_distinguishes_terminal_failures() {
    use caelum_core::automations::{AutomationProvider, ExecutionTarget, RunView};
    let run = |status: &str, terminal: bool| RunView {
        project: "/test".into(),
        timestamp_ms: 0,
        read: false,
        archived: false,
        definition_id: "test".into(),
        id: "run".into(),
        name: "Audit".into(),
        status: status.into(),
        detail: String::new(),
        checkout: None,
        session_id: None,
        terminal,
        provider: AutomationProvider::Codex,
        target: ExecutionTarget::LocalWorktree,
        model: None,
        effort: None,
    };
    assert!(format::attention(&run("failed", true)));
    assert!(format::attention(&run("waiting", false)));
    assert!(!format::attention(&run("succeeded", true)));
    assert!(!format::attention(&run("running", false)));
}

#[test]
fn editor_preserves_trigger_provider_target_and_permission() {
    use super::form::{Editor, PolicyChoice, TriggerKind};
    use caelum_core::automations::{AutomationProvider, ExecutionTarget, Policy, Trigger};

    let mut editor = Editor::new();
    editor.trigger = TriggerKind::IssueLabeled;
    editor.label.replace_text("needs-triage");
    editor.provider = AutomationProvider::OpenCode;
    editor.target = ExecutionTarget::FreshVm;
    editor.policy = PolicyChoice::WorktreeWrite;
    editor.model.replace_text("openai/gpt-6");
    editor.effort.replace_text("high");
    let spec = editor.spec();

    assert_eq!(spec.trigger, Trigger::IssueLabeled("needs-triage".into()));
    assert_eq!(spec.provider, AutomationProvider::OpenCode);
    assert_eq!(spec.target, ExecutionTarget::FreshVm);
    assert_eq!(spec.policy, Policy::WorktreeWrite);
    assert_eq!(spec.model.as_deref(), Some("openai/gpt-6"));
    assert_eq!(spec.effort.as_deref(), Some("high"));
}

#[test]
fn a_clock_edit_round_trips_through_custom_cron_without_rewriting_other_schedules() {
    use super::schedule::Schedule;
    let mut weekdays = Schedule::new("0 9 * * 1-5");
    assert_eq!(weekdays.input.text, "09:00");
    weekdays.input.replace_text("16:42");
    weekdays.select("Fridays");
    weekdays.select("Custom cron");
    assert_eq!(weekdays.input.text, "42 16 * * 5");
    weekdays.select("Daily");
    assert_eq!(weekdays.expression().as_deref(), Some("42 16 * * *"));
    for invalid in ["24:00", "09:60", "8:3", "", "17:00:00"] {
        weekdays.input.replace_text(invalid);
        assert!(weekdays.expression().is_none(), "{invalid}");
    }
    for cron in [
        "*/15 8-17 * * MON-FRI",
        "0 9 * * 7",
        "0 9 1 * *",
        "00 08 * * 3",
        " 0  08 1 * * ",
    ] {
        let value = Schedule::new(cron);
        assert_eq!(value.expression().as_deref(), Some(cron));
    }
    let mut custom = Schedule::new("*/15 8-17 * * MON-FRI");
    custom.select("Daily");
    custom.select("Custom cron");
    assert_eq!(custom.input.text, "*/15 8-17 * * MON-FRI");
}

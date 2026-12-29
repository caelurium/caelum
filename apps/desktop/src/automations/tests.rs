use super::format;

fn utc(year: i64, month: i64, day: i64, hour: i64, minute: i64) -> i64 {
    let days = days_from_civil(year, month, day);
    (days * 1_440 + hour * 60 + minute) * 60_000
}

fn days_from_civil(mut year: i64, month: i64, day: i64) -> i64 {
    year -= i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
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
    editor.name.replace_text("Review labels");
    editor.prompt.replace_text("Inspect the linked issue.");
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
fn model_picker_preserves_unlisted_ids_and_clears_incompatible_effort() {
    use crate::tests::{advance, click, design_runtime, element};
    use caelum_core::application::{Provider, Scope};
    let mut rt = design_runtime("automations-editor", (1280., 1000.));
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        let scope = Scope {
            project: l.automations.project.clone().unwrap(),
            provider: Provider::Codex,
        };
        l.app.choices.insert(
            scope,
            serde_json::from_value(serde_json::json!({
                "agents": [],
                "models": [{"id": "fast", "name": "Fast", "efforts": [{"id": "low", "name": "Low"}]}]
            })).unwrap(),
        );
        let editor = l.automations.editor.as_mut().unwrap();
        editor.model.replace_text("saved-model");
        editor.effort.replace_text("high");
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "automation-model-trigger");
    assert_eq!(
        element(&rt, "option2").label.as_deref(),
        Some("saved-model")
    );
    click(&mut rt, "option1");
    let editor = crate::live::live(&rt.state)
        .automations
        .editor
        .as_ref()
        .unwrap();
    assert_eq!(editor.model.text, "fast");
    assert!(editor.effort.text.is_empty());
    click(&mut rt, "automation-effort-trigger");
    click(&mut rt, "option1");
    let editor = crate::live::live(&rt.state)
        .automations
        .editor
        .as_ref()
        .unwrap();
    assert_eq!(editor.effort.text, "low");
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

//! Stable labels and UTC timing for automation definitions and runs.
use caelum_core::automations::{AutomationProvider, ExecutionTarget, Policy, RunView, Trigger};

pub fn provider(provider: AutomationProvider) -> &'static str {
    match provider {
        AutomationProvider::Codex => "Codex",
        AutomationProvider::OpenCode => "OpenCode",
        AutomationProvider::Antigravity => "Antigravity",
    }
}

pub fn target(target: ExecutionTarget) -> &'static str {
    match target {
        ExecutionTarget::LocalWorktree => "Local worktree",
        ExecutionTarget::FreshVm => "New VM",
    }
}

pub fn policy(policy: &Policy) -> &'static str {
    match policy {
        Policy::ReadOnly => "Read only",
        Policy::WorktreeWrite => "Write worktree",
    }
}

pub fn trigger(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Manual => "Manual".into(),
        Trigger::Cron(value) => format!("Cron · {value} UTC"),
        Trigger::CheckFailure => "Check failure".into(),
        Trigger::ReviewComment => "Review comment".into(),
        Trigger::IssueLabeled(label) => format!("Issue label · {label}"),
    }
}

pub fn trigger_help(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Manual => "Runs only when you choose Run now.".into(),
        Trigger::Cron(value) => format!("Five-field UTC schedule: {value}"),
        Trigger::CheckFailure => "Runs when a CI check fails on one of your pull requests.".into(),
        Trigger::ReviewComment => {
            "Runs when a new review comment arrives on a pull request.".into()
        }
        Trigger::IssueLabeled(label) => {
            format!("Runs when a new issue receives the label “{label}”.")
        }
    }
}

pub fn attention(run: &RunView) -> bool {
    let status = run.status.to_ascii_lowercase();
    if status.contains("fail")
        || status.contains("error")
        || status.contains("attention")
        || status.contains("waiting")
    {
        return true;
    }
    run.terminal && !succeeded(&status)
}

pub fn succeeded(status: &str) -> bool {
    ["succeed", "complete", "done", "pass", "success"]
        .iter()
        .any(|word| status.contains(word))
}

pub fn run_meta(run: &RunView) -> String {
    let mut parts = vec![
        provider(run.provider).to_owned(),
        target(run.target).to_owned(),
    ];
    if let Some(model) = &run.model {
        parts.push(model.clone());
    }
    if let Some(effort) = &run.effort {
        parts.push(format!("{effort} effort"));
    }
    if let Some(checkout) = &run.checkout
        && let Some(name) = checkout.file_name().and_then(|name| name.to_str())
    {
        parts.push(name.to_owned());
    }
    parts.join(" · ")
}

pub fn run_help(run: &RunView) -> String {
    let mut help = format!("{} · {}", run.name, run_meta(run));
    if !run.detail.trim().is_empty() {
        help.push('\n');
        help.push_str(run.detail.trim());
    }
    if let Some(checkout) = &run.checkout {
        help.push_str("\nCheckout: ");
        help.push_str(&checkout.to_string_lossy());
    }
    if run.target == ExecutionTarget::FreshVm {
        help.push_str("\nThe fresh VM and its resumable provider session were deleted; open the saved transcript and patch.");
    } else if let Some(session) = &run.session_id {
        help.push_str("\nSession: ");
        help.push_str(session);
    }
    help
}

pub fn due(now: i64, at: i64) -> String {
    let remaining = at.saturating_sub(now);
    if remaining <= 0 {
        return "Due now".into();
    }
    if remaining < 60_000 {
        return "Next in <1m".into();
    }
    let minutes = remaining / 60_000;
    if minutes < 60 {
        return format!("Next in {minutes}m");
    }
    let hours = minutes / 60;
    if hours < 24 {
        let rest = minutes % 60;
        return if rest == 0 {
            format!("Next in {hours}h")
        } else {
            format!("Next in {hours}h {rest}m")
        };
    }
    let days = hours / 24;
    if days < 7 {
        let rest = hours % 24;
        return if rest == 0 {
            format!("Next in {days}d")
        } else {
            format!("Next in {days}d {rest}h")
        };
    }
    format!("Next {}", utc(at))
}

pub fn utc(at: i64) -> String {
    let minutes = at.div_euclid(60_000);
    let days = minutes.div_euclid(1_440);
    let minute_of_day = minutes.rem_euclid(1_440);
    let (year, month, day) = civil_from_days(days);
    let hour = minute_of_day / 60;
    let minute = minute_of_day % 60;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(month.saturating_sub(1) as usize).min(11)];
    format!("{month} {day}, {year}, {hour:02}:{minute:02} UTC")
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month, day)
}

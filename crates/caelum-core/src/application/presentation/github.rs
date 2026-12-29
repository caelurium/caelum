//! GitHub checks and merge readiness.
use super::{duration, outcome, timestamp, Outcome};
use caelum_protocol::{GitHubPullRequestDetails, GitHubStatusCheck};
use std::fmt::Write;

pub struct Check<'a> {
    pub name: &'a str,
    pub label: &'a str,
    pub url: Option<&'a str>,
    pub outcome: Outcome,
    pub timing: String,
}

impl<'a> Check<'a> {
    pub fn new(check: &'a GitHubStatusCheck, now: u64) -> Self {
        let (name, label, outcome) = check_result(check);
        let (url, timing) = match check {
            GitHubStatusCheck::CheckRun {
                details_url,
                started_at,
                completed_at,
                ..
            } => {
                let start = started_at.as_deref().and_then(timestamp);
                let end = completed_at
                    .as_deref()
                    .and_then(timestamp)
                    .or((outcome == Outcome::Running).then_some(now));
                let elapsed = start
                    .zip(end)
                    .and_then(|(start, end)| end.checked_sub(start));
                (details_url, elapsed.map(duration))
            }
            GitHubStatusCheck::StatusContext { target_url, .. } => (target_url, None),
        };
        Self {
            name,
            label,
            url: url.as_deref(),
            outcome,
            timing: timing.unwrap_or_else(|| "—".into()),
        }
    }
}

// Collapsed summaries don't need to parse or format every job's timestamps.
fn check_result(check: &GitHubStatusCheck) -> (&str, &str, Outcome) {
    match check {
        GitHubStatusCheck::CheckRun {
            name,
            status,
            conclusion,
            ..
        } => {
            let label = conclusion
                .as_deref()
                .filter(|c| !c.is_empty())
                .unwrap_or(status);
            let result = if label.eq_ignore_ascii_case("completed") {
                Outcome::Unknown
            } else {
                outcome(label, status.eq_ignore_ascii_case("completed"))
            };
            (name, label, result)
        }
        GitHubStatusCheck::StatusContext { context, state, .. } => {
            (context, state, outcome(state, true))
        }
    }
}

pub struct CheckSummary<'a> {
    pub finished: usize,
    pub failed: usize,
    pub title: &'static str,
    pub detail: String,
    pub outcome: Outcome,
    pub first_failure: Option<&'a str>,
}

impl<'a> CheckSummary<'a> {
    pub fn new(checks: Option<&'a [GitHubStatusCheck]>) -> Self {
        let Some(checks) = checks else {
            return Self {
                title: "Waiting for checks",
                finished: 0,
                failed: 0,
                detail: "GitHub hasn't reported check results yet.".into(),
                outcome: Outcome::Running,
                first_failure: None,
            };
        };
        let (mut passed, mut failed, mut running) = (0, 0, 0);
        let (mut cancelled, mut skipped, mut neutral, mut unknown) = (0, 0, 0, 0);
        let mut first_failure = None;
        for (name, label, result) in checks.iter().map(check_result) {
            match result {
                Outcome::Success => passed += 1,
                Outcome::Failure => {
                    first_failure.get_or_insert(name);
                    failed += 1;
                }
                Outcome::Interrupted => cancelled += 1,
                Outcome::Running => running += 1,
                Outcome::Neutral if label.eq_ignore_ascii_case("neutral") => neutral += 1,
                Outcome::Neutral => skipped += 1,
                Outcome::Unknown => unknown += 1,
            }
        }
        let mut results = [
            (failed, "failed", Outcome::Failure),
            (running, "running", Outcome::Running),
            (cancelled, "cancelled", Outcome::Interrupted),
            (unknown, "unknown", Outcome::Unknown),
            (skipped, "skipped", Outcome::Neutral),
            (neutral, "neutral", Outcome::Neutral),
            (passed, "passed", Outcome::Success),
        ]
        .into_iter()
        .filter(|(n, _, _)| *n > 0)
        .peekable();
        let Some(&(_, _, outcome)) = results.peek() else {
            return Self {
                title: "No checks reported",
                finished: 0,
                failed: 0,
                detail: "This repository hasn't reported any checks.".into(),
                outcome: Outcome::Neutral,
                first_failure: None,
            };
        };
        let mut detail = String::new();
        for (n, label, _) in results {
            if !detail.is_empty() {
                detail.push_str(" · ");
            }
            write!(detail, "{n} {label}").unwrap();
        }
        Self {
            title: "Checks",
            finished: passed + failed + cancelled + skipped + neutral,
            failed,
            detail,
            outcome,
            first_failure,
        }
    }
}

pub struct MergeReadiness {
    pub title: &'static str,
    pub detail: &'static str,
    pub outcome: Outcome,
    pub can_merge: bool,
    pub behind: bool,
}

impl MergeReadiness {
    pub fn new(details: &GitHubPullRequestDetails) -> Self {
        let (title, detail, outcome, can_merge) = if details.state == "MERGED" {
            (
                "Pull request merged",
                "The changes have been merged into the base branch.",
                Outcome::Success,
                false,
            )
        } else if details.state == "CLOSED" {
            (
                "Pull request closed",
                "This pull request is no longer open for merging.",
                Outcome::Neutral,
                false,
            )
        } else if details.pull_request.is_draft {
            (
                "This pull request is a draft",
                "Mark it ready for review on GitHub to enable merging.",
                Outcome::Neutral,
                false,
            )
        } else if details.mergeable == "CONFLICTING" || details.merge_state_status == "DIRTY" {
            (
                "Merge conflicts",
                "Resolve the conflicts before merging into the base branch.",
                Outcome::Failure,
                false,
            )
        } else if details.mergeable != "MERGEABLE" {
            (
                "Checking mergeability",
                "GitHub is calculating whether this branch can be merged.",
                Outcome::Running,
                false,
            )
        } else {
            match details.merge_state_status.as_str() {
                "CLEAN" | "HAS_HOOKS" => (
                    "Ready to merge",
                    "This branch can be merged automatically.",
                    Outcome::Success,
                    true,
                ),
                "BEHIND" => (
                    "Branch out of date",
                    "Update it with the latest changes from the base branch.",
                    Outcome::Interrupted,
                    true,
                ),
                "BLOCKED" => (
                    "Merge blocked",
                    "Required reviews or repository rules are not yet satisfied.",
                    Outcome::Interrupted,
                    false,
                ),
                "UNSTABLE" => (
                    "Merge available",
                    "Review the check results before merging this branch.",
                    Outcome::Interrupted,
                    true,
                ),
                _ => (
                    "Checking mergeability",
                    "GitHub hasn't reported a merge decision yet.",
                    Outcome::Running,
                    false,
                ),
            }
        };
        Self {
            title,
            detail,
            outcome,
            can_merge: can_merge && details.state == "OPEN",
            behind: details.state == "OPEN" && details.merge_state_status == "BEHIND",
        }
    }
}

use super::{gh_executable, github_command, Gh};
use std::{path::Path, time::Duration};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

/// A PR opened and merged during the turn can already be absent from the
/// open list. Check the recorded branch, excluding forks and past uses.
pub(crate) fn turn_pull_request(
    path: &Path,
    branch: &str,
    end_ms: u64,
    duration_ms: u64,
) -> Option<u64> {
    let gh = gh_executable();
    let project = gh.project(path).ok()?;
    let mut command = github_command(gh, project.path());
    command
        .args(["pr", "list", "--state=all", "--limit=10"])
        .arg(format!("--head={branch}"))
        .args([
            "--json",
            "number,headRefName,isCrossRepository,createdAt,closedAt",
        ]);
    let output = gh.output(command, Duration::from_secs(10)).ok()?;
    resolve(
        &output,
        branch,
        end_ms.checked_sub(duration_ms)? / 1000,
        end_ms / 1000,
    )
}

fn resolve(output: &[u8], branch: &str, start: u64, end: u64) -> Option<u64> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Candidate {
        number: u64,
        head_ref_name: String,
        is_cross_repository: bool,
        created_at: String,
        closed_at: Option<String>,
    }
    fn seconds(s: &str) -> Option<u64> {
        OffsetDateTime::parse(s, &Rfc3339)
            .ok()?
            .unix_timestamp()
            .try_into()
            .ok()
    }
    let prs: Vec<Candidate> = serde_json::from_slice(output).ok()?;
    if prs.len() >= 10 {
        return None; // The branch lookup may have been truncated.
    }
    let mut number = None;
    for pr in prs {
        if pr.is_cross_repository || pr.head_ref_name != branch || seconds(&pr.created_at)? > end {
            continue;
        }
        if let Some(closed) = pr.closed_at {
            if seconds(&closed)? < start {
                continue;
            }
        }
        if number.replace(pr.number).is_some() {
            return None;
        }
    }
    number
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accepts_a_pr_closed_during_the_turn_but_not_reuse_or_ambiguity() {
        let pr = |n, branch, fork, created, closed: Option<&str>| {
            json!({
                "number": n, "headRefName": branch, "isCrossRepository":fork,
                "createdAt":created, "closedAt":closed
            })
        };
        let before = "1970-01-01T00:00:01Z";
        let during = "1970-01-01T00:00:05Z";
        let after = "1970-01-01T00:00:09Z";
        let mut prs = vec![
            pr(1, "topic", false, before, Some(before)),
            pr(2, "topic", true, before, None),
            pr(3, "other", false, before, None),
            pr(4, "topic", false, after, None),
        ];
        let lookup = |prs: &[_]| resolve(&serde_json::to_vec(prs).unwrap(), "topic", 3, 7);
        assert_eq!(lookup(&prs), None);
        prs.push(pr(5, "topic", false, during, Some(during)));
        assert_eq!(lookup(&prs), Some(5));
        prs.push(pr(6, "topic", false, during, None));
        assert_eq!(lookup(&prs), None);
    }
}

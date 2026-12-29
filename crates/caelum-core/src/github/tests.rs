mod redirects;

use super::pull_request::{
    merge_request, query_details, query_pull_request, update_branch_request,
};
use super::{cache, GitHubError, PullRequestUrl};
use caelum_protocol::{GitHubMergeMethod, GitHubPullRequest};
use std::{
    env, fs, io,
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

const TEST_TIMEOUT: Duration = Duration::from_secs(10);

struct Fixture(PathBuf);
impl Fixture {
    fn new(script: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = env::temp_dir().join(format!(
            "caelum-gh-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        let executable = path.join("gh");
        crate::test_support::write_executable(&executable, format!("#!/bin/sh\n{script}\n"));
        Self(path.canonicalize().unwrap())
    }
    fn query(&self, branch: &str) -> Result<Option<GitHubPullRequest>, GitHubError> {
        query_pull_request(&self.0.join("gh"), &self.0, branch, TEST_TIMEOUT)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn queries_only_open_prs_in_the_project_with_literal_branch_arguments() {
    let fixture = Fixture::new(
        r#"
printf '%s\n' "$@" > arguments
pwd > directory
printf '%s' "$GH_PROMPT_DISABLED" > no-prompts
printf '%s' '[{"number":40,"title":"Session UI","url":"https://github.com/example/repo/pull/40","isDraft":true,"baseRefName":"feature/previous","headRefName":"feature/session","author":{"login":"contributor"},"reviewDecision":"CHANGES_REQUESTED","createdAt":"2026-09-27T10:00:00Z","updatedAt":"2026-09-30T10:00:00Z","additions":10,"deletions":2,"statusCheckRollup":[]}]'
"#,
    );
    let pr = fixture.query("feat/$(touch unexpected)").unwrap().unwrap();
    assert_eq!(pr.number, 40);
    assert!(pr.is_draft);
    assert_eq!(pr.base_ref_name, "feature/previous");
    assert_eq!(pr.review_decision.as_deref(), Some("CHANGES_REQUESTED"));
    let summary = pr.summary.unwrap();
    assert_eq!(summary.additions, 10);
    assert_eq!(summary.author.unwrap().login, "contributor");
    assert_eq!(summary.created_at, "2026-09-27T10:00:00Z");
    assert_eq!(summary.head_ref_name, "feature/session");
    assert_eq!(fs::read_to_string(fixture.0.join("arguments")).unwrap(), "pr\nlist\n--state=open\n--limit=2\n--head=feat/$(touch unexpected)\n--json\nnumber,title,url,isDraft,baseRefName,headRefName,author,reviewDecision,createdAt,updatedAt,additions,deletions,statusCheckRollup\n");
    assert_eq!(
        fs::read_to_string(fixture.0.join("directory"))
            .unwrap()
            .trim(),
        fixture.0.to_str().unwrap()
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("no-prompts")).unwrap(),
        "1"
    );
    assert!(!fixture.0.join("unexpected").exists());
}

#[test]
fn empty_results_are_distinct_from_unavailable_or_invalid_lookups() {
    let empty = Fixture::new("printf '[]'");
    assert_eq!(empty.query("main").unwrap(), None);
    assert_eq!(empty.query("").unwrap(), None);
    let failure = Fixture::new("printf 'Authentication required' >&2\nexit 1");
    assert!(matches!(
        failure.query("main"),
        Err(GitHubError::Command(_))
    ));
    let invalid = Fixture::new("printf 'invalid'");
    assert!(matches!(
        invalid.query("main"),
        Err(GitHubError::Response(_))
    ));
    assert!(matches!(
        query_pull_request(
            &empty.0.join("missing"),
            &empty.0,
            "main",
            Duration::from_secs(1)
        ),
        Err(GitHubError::Io(_))
    ));
}

#[test]
fn ambiguous_branch_matches_are_not_silently_assigned_to_a_session() {
    let fixture = Fixture::new(
        r#"printf '%s' '[{"number":1,"title":"One","url":"https://github.com/example/repo/pull/1","isDraft":false},{"number":2,"title":"Two","url":"https://github.com/example/repo/pull/2","isDraft":false}]'"#,
    );
    assert!(
        matches!(fixture.query("feature/shared"), Err(GitHubError::Command(message)) if message.contains("ambiguous"))
    );
}

#[test]
fn hung_github_processes_are_terminated_and_reaped() {
    let fixture = Fixture::new("echo $$ > pid\nexec sleep 30");
    let start = Instant::now();
    let result = query_pull_request(
        &fixture.0.join("gh"),
        &fixture.0,
        "main",
        Duration::from_secs(3),
    );
    assert!(
        matches!(result, Err(GitHubError::Io(error)) if error.kind() == io::ErrorKind::TimedOut)
    );
    assert!(start.elapsed() < Duration::from_secs(8));
    let pid = fs::read_to_string(fixture.0.join("pid")).unwrap();
    assert!(!Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success());
}

fn details_response(url: &str) -> String {
    serde_json::json!({
            "number": 43, "title": "Worktrees", "url": url, "isDraft": false,
            "body": "## Description\nIndependent checkouts", "state": "MERGED",
            "author": { "login": "contributor" }, "headRefName": "feature/worktrees",
            "labels": [{"name": "desktop", "color": "abc123"}],
            "baseRefName": "main", "additions": 128, "deletions": 42, "changedFiles": 6,
            "headRefOid": "abcdefabcdefabcdefabcdefabcdefabcdefabcd",
            "baseRefOid": "1111111111111111111111111111111111111111",
            "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN",
            "reviewDecision": "APPROVED",
            "statusCheckRollup": [
                { "__typename": "CheckRun", "name": "CI", "status": "COMPLETED", "conclusion": "SUCCESS", "detailsUrl": "https://github.com/example/repo/actions/runs/1", "startedAt": "2026-11-01T12:00:00Z", "completedAt": "2026-11-01T12:02:14Z" },
                { "__typename": "StatusContext", "context": "Deploy", "state": "PENDING", "targetUrl": "https://deploy.example.com/1" }
            ]
        }).to_string()
}

#[test]
fn details_use_the_canonical_url_and_support_both_check_types() {
    let url = "https://git.example.com/upstream/repo/pull/43";
    let fixture = Fixture::new(&format!(
        "printf '%s\\n' \"$@\" > arguments\npwd > directory\nprintf '%s' '{}'",
        details_response(url)
    ));
    let result = query_details(&fixture.0.join("gh"), &fixture.0, url, TEST_TIMEOUT).unwrap();
    assert_eq!(result.state, "MERGED");
    assert_eq!(result.additions, 128);
    assert_eq!(result.deletions, 42);
    assert_eq!(result.changed_files, 6);
    assert_eq!(result.labels[0].name, "desktop");
    assert_eq!(result.merge_state_status, "CLEAN");
    assert_eq!(
        result.base_ref_oid,
        "1111111111111111111111111111111111111111"
    );
    assert_eq!(
        result.head_ref_oid,
        "abcdefabcdefabcdefabcdefabcdefabcdefabcd"
    );
    let serialized = serde_json::to_value(&result).unwrap();
    assert_eq!(
        serialized["statusCheckRollup"][0]["detailsUrl"],
        "https://github.com/example/repo/actions/runs/1"
    );
    assert_eq!(
        serialized["statusCheckRollup"][1]["targetUrl"],
        "https://deploy.example.com/1"
    );
    assert_eq!(
        serialized["statusCheckRollup"][0]["startedAt"],
        "2026-11-01T12:00:00Z"
    );
    assert_eq!(
        serialized["statusCheckRollup"][0]["completedAt"],
        "2026-11-01T12:02:14Z"
    );
    assert_eq!(result.author.unwrap().login, "contributor");
    assert_eq!(result.status_check_rollup.unwrap().len(), 2);
    let args = fs::read_to_string(fixture.0.join("arguments")).unwrap();
    assert!(args.starts_with(&format!("pr\nview\n{url}\n--json\n")));
    assert!(args.contains("statusCheckRollup"));
    assert!(args.contains("baseRefOid"));
    assert_eq!(
        fs::read_to_string(fixture.0.join("directory"))
            .unwrap()
            .trim(),
        fixture.0.to_str().unwrap()
    );
}

#[test]
fn details_reject_invalid_targets_and_mismatched_repositories() {
    let fixture = Fixture::new(&format!(
        "printf '%s' '{}'",
        details_response("https://github.com/other/repo/pull/43")
    ));
    for url in [
        "--help",
        "43",
        "http://github.com/owner/repo/pull/43",
        "https://github.com/owner/repo/issues/43",
        "https://github.com/owner/repo/pull/0",
        "https://github.com/owner/repo/pull/43?x=1",
    ] {
        assert!(matches!(
            query_details(
                &fixture.0.join("missing"),
                &fixture.0,
                url,
                Duration::from_secs(1)
            ),
            Err(GitHubError::InvalidUrl)
        ));
    }
    assert!(matches!(
        query_details(
            &fixture.0.join("gh"),
            &fixture.0,
            "https://github.com/owner/repo/pull/43",
            TEST_TIMEOUT
        ),
        Err(GitHubError::Command(_))
    ));
}

#[test]
fn details_preserve_missing_metadata_and_report_failures() {
    let missing: caelum_protocol::GitHubStatusCheck = serde_json::from_value(serde_json::json!({
        "__typename": "CheckRun", "name": "Queued", "status": "QUEUED", "completedAt": null
    }))
    .unwrap();
    assert!(matches!(
        missing,
        caelum_protocol::GitHubStatusCheck::CheckRun {
            started_at: None,
            completed_at: None,
            ..
        }
    ));
    let url = "https://github.com/owner/repo/pull/43";
    let mut response: serde_json::Value = serde_json::from_str(&details_response(url)).unwrap();
    response["author"] = serde_json::Value::Null;
    response["statusCheckRollup"] = serde_json::Value::Null;
    response["reviewDecision"] = serde_json::Value::Null;
    let fixture = Fixture::new(&format!("printf '%s' '{response}'"));
    let details = query_details(&fixture.0.join("gh"), &fixture.0, url, TEST_TIMEOUT).unwrap();
    assert!(details.author.is_none());
    assert!(details.status_check_rollup.is_none());
    let failed = Fixture::new("printf 'Authentication required' >&2\nexit 1");
    assert!(
        matches!(query_details(&failed.0.join("gh"), &failed.0, url, TEST_TIMEOUT), Err(GitHubError::Command(message)) if message.contains("Authentication required"))
    );
    let invalid = Fixture::new("printf '{}'");
    assert!(matches!(
        query_details(&invalid.0.join("gh"), &invalid.0, url, TEST_TIMEOUT),
        Err(GitHubError::Response(_))
    ));
}

#[test]
fn oversized_github_responses_are_reported_explicitly() {
    let fixture = Fixture::new("head -c 1100000 /dev/zero");
    assert!(
        matches!(fixture.query("main"), Err(GitHubError::Io(error)) if error.to_string().contains("exceeds 1 MiB"))
    );
}

#[test]
fn merge_targets_the_canonical_repository_and_exact_head_for_each_method() {
    let fixture = Fixture::new(
        r#"
printf '%s\n' "$@" > arguments
pwd > directory
printf '%s' "$GH_PROMPT_DISABLED" > no-prompts
printf '%s' '{"merged":true,"message":"Pull Request successfully merged"}'
"#,
    );
    let sha = "abcdefabcdefabcdefabcdefabcdefabcdefabcd";
    for (method, name) in [
        (GitHubMergeMethod::Merge, "merge"),
        (GitHubMergeMethod::Squash, "squash"),
        (GitHubMergeMethod::Rebase, "rebase"),
    ] {
        merge_request(
            &fixture.0.join("gh"),
            &fixture.0,
            "https://git.example.com/upstream/repo/pull/43",
            method,
            sha,
            TEST_TIMEOUT,
        )
        .unwrap();
        assert_eq!(fs::read_to_string(fixture.0.join("arguments")).unwrap(), format!("api\n--hostname\ngit.example.com\n--method\nPUT\nrepos/upstream/repo/pulls/43/merge\n-f\nmerge_method={name}\n-f\nsha={sha}\n"));
    }
    assert_eq!(
        fs::read_to_string(fixture.0.join("directory"))
            .unwrap()
            .trim(),
        fixture.0.to_str().unwrap()
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("no-prompts")).unwrap(),
        "1"
    );
}

#[test]
fn merge_rejects_invalid_targets_heads_and_methods_before_execution() {
    let fixture = Fixture::new("exit 99");
    let executable = fixture.0.join("missing");
    let url = "https://github.com/owner/repo/pull/43";
    assert!(matches!(
        merge_request(
            &executable,
            &fixture.0,
            "--help",
            GitHubMergeMethod::Merge,
            &"a".repeat(40),
            Duration::from_secs(1)
        ),
        Err(GitHubError::InvalidUrl)
    ));
    for sha in ["", "HEAD", "--help", "$(touch unexpected)", &"z".repeat(40)] {
        assert!(matches!(
            merge_request(
                &executable,
                &fixture.0,
                url,
                GitHubMergeMethod::Merge,
                sha,
                Duration::from_secs(1)
            ),
            Err(GitHubError::InvalidHead)
        ));
    }
    assert!(serde_json::from_str::<GitHubMergeMethod>("\"admin\"").is_err());
    assert!(!fixture.0.join("unexpected").exists());
}

#[test]
fn merge_requires_confirmation_and_preserves_github_rejection_messages() {
    for script in [
        "printf '%s' '{\"merged\":false,\"message\":\"Required checks have not passed\"}'",
        "printf '%s' 'Head branch was modified (HTTP 409)' >&2\nexit 1",
        "printf '%s' 'Merge method is not allowed (HTTP 405)' >&2\nexit 1",
    ] {
        let fixture = Fixture::new(script);
        let result = merge_request(
            &fixture.0.join("gh"),
            &fixture.0,
            "https://github.com/owner/repo/pull/43",
            GitHubMergeMethod::Squash,
            &"a".repeat(40),
            TEST_TIMEOUT,
        );
        assert!(matches!(result, Err(GitHubError::Command(message)) if !message.is_empty()));
    }
    let fixture = Fixture::new("printf '{}'");
    assert!(matches!(
        merge_request(
            &fixture.0.join("gh"),
            &fixture.0,
            "https://github.com/owner/repo/pull/43",
            GitHubMergeMethod::Merge,
            &"a".repeat(40),
            TEST_TIMEOUT
        ),
        Err(GitHubError::Response(_))
    ));
}

#[test]
fn branch_update_targets_the_canonical_repository_and_displayed_head() {
    let fixture = Fixture::new(
        r#"
printf '%s\n' "$@" > arguments
pwd > directory
printf '%s' "$GH_PROMPT_DISABLED" > no-prompts
printf '%s' '{"message":"Updating pull request branch.","url":"https://git.example.com/upstream/repo/pull/43"}'
"#,
    );
    let sha = "abcdefabcdefabcdefabcdefabcdefabcdefabcd";
    update_branch_request(
        &fixture.0.join("gh"),
        &fixture.0,
        "https://git.example.com/upstream/repo/pull/43",
        sha,
        TEST_TIMEOUT,
    )
    .unwrap();
    assert_eq!(fs::read_to_string(fixture.0.join("arguments")).unwrap(), format!("api\n--hostname\ngit.example.com\n--method\nPUT\nrepos/upstream/repo/pulls/43/update-branch\n-f\nexpected_head_sha={sha}\n"));
    assert_eq!(
        fs::read_to_string(fixture.0.join("directory"))
            .unwrap()
            .trim(),
        fixture.0.to_str().unwrap()
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("no-prompts")).unwrap(),
        "1"
    );
}

#[test]
fn branch_update_rejects_invalid_targets_and_heads_before_execution() {
    let fixture = Fixture::new("exit 99");
    let executable = fixture.0.join("missing");
    assert!(matches!(
        update_branch_request(
            &executable,
            &fixture.0,
            "--help",
            &"a".repeat(40),
            Duration::from_secs(1)
        ),
        Err(GitHubError::InvalidUrl)
    ));
    for sha in ["", "HEAD", "--help", "$(touch unexpected)", &"z".repeat(40)] {
        assert!(matches!(
            update_branch_request(
                &executable,
                &fixture.0,
                "https://github.com/owner/repo/pull/43",
                sha,
                Duration::from_secs(1)
            ),
            Err(GitHubError::InvalidHead)
        ));
    }
    assert!(!fixture.0.join("unexpected").exists());
}

#[test]
fn branch_update_preserves_permission_conflict_and_stale_head_errors() {
    for message in [
        "Write access required (HTTP 403)",
        "Merge conflict (HTTP 422)",
        "Head branch was modified (HTTP 422)",
    ] {
        let fixture = Fixture::new(&format!("printf '%s' '{message}' >&2\nexit 1"));
        let result = update_branch_request(
            &fixture.0.join("gh"),
            &fixture.0,
            "https://github.com/owner/repo/pull/43",
            &"a".repeat(40),
            TEST_TIMEOUT,
        );
        assert!(matches!(result, Err(GitHubError::Command(error)) if error == message));
    }
}

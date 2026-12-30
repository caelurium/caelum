use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{json, Value};

use super::{
    gh::{timestamp_ms, Client},
    query, repository, Occurrence, Trigger, MAX_PAGES, PAGE_SIZE,
};
use crate::test_support::write_executable;

const HEAD_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HEAD_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const OLD: &str = "2026-12-04T19:00:00Z";
const WATERMARK: &str = "2026-12-04T20:00:00Z";
const T1: &str = "2026-12-04T20:01:00Z";
const T2: &str = "2026-12-04T20:02:00Z";

struct Fixture {
    _directory: tempfile::TempDir,
    root: PathBuf,
    client: Client,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        write_executable(
            &root.join("gh"),
            r#"#!/bin/sh
printf '%s\n' "$@" >> gh-args.txt
name=
next=
for arg in "$@"; do
  case "$arg" in
    *graphql*) name=graphql ;;
    *issues/events*) name=issues ;;
    *pulls/comments*) name=comments ;;
    cursor=*) next=1 ;;
  esac
done
if test -f fail; then printf 'authentication required\n' >&2; exit 1; fi
if test -f invalid; then printf 'not json'; exit 0; fi
if test -z "$name"; then printf 'unexpected gh call\n' >&2; exit 9; fi
page=
for arg in "$@"; do
  case "$arg" in
    *page=*) page=${arg##*page=}; page=${page%%&*} ;;
  esac
done
if test "$name" = graphql && test -n "$next" && test -f graphql-2.json; then
  file=graphql-2.json
elif test -n "$page" && test -f "$name-$page.json"; then
  file="$name-$page.json"
else
  file="$name.json"
fi
if test ! -f "$file"; then printf 'missing response %s\n' "$file" >&2; exit 1; fi
cat "$file"
"#,
        );
        let client = Client::new(root.join("gh"));
        Self {
            _directory: directory,
            root,
            client,
        }
    }

    fn respond(&self, name: &str, value: &Value) {
        fs::write(
            self.root.join(format!("{name}.json")),
            serde_json::to_vec(value).unwrap(),
        )
        .unwrap();
    }

    fn raw(&self, name: &str, value: &str) {
        fs::write(self.root.join(format!("{name}.json")), value).unwrap();
    }

    fn fail(&self) {
        fs::write(self.root.join("fail"), "").unwrap();
    }

    fn args(&self) -> String {
        fs::read_to_string(self.root.join("gh-args.txt")).unwrap_or_default()
    }

    fn query(&self, trigger: &Trigger, since_ms: i64) -> Result<Vec<Occurrence>, String> {
        query(&self.client, &self.root, "example/repo", trigger, since_ms)
    }
}

fn ms(timestamp: &str) -> i64 {
    timestamp_ms(&json!(timestamp), "test timestamp").unwrap()
}

fn check_run(id: Option<u64>, name: &str, conclusion: &str, completed: &str) -> Value {
    json!({
        "__typename": "CheckRun",
        "databaseId": id,
        "name": name,
        "status": "COMPLETED",
        "conclusion": conclusion,
        "completedAt": completed
    })
}

fn status_context(context: &str, state: &str, created: &str) -> Value {
    json!({
        "__typename": "StatusContext",
        "context": context,
        "state": state,
        "createdAt": created
    })
}

fn pull_request(number: u64, head: &str, contexts: Vec<Value>, more: bool) -> Value {
    json!({
        "number": number,
        "headRefOid": head,
        "statusCheckRollup": {
            "contexts": {
                "nodes": contexts,
                "pageInfo": {"hasNextPage": more}
            }
        }
    })
}

fn graphql_page(nodes: Vec<Value>, has_next: bool, cursor: Option<&str>) -> Value {
    json!({
        "data": {
            "repository": {
                "pullRequests": {
                    "nodes": nodes,
                    "pageInfo": {"hasNextPage": has_next, "endCursor": cursor}
                }
            }
        }
    })
}

fn labeled_event(id: u64, number: u64, label: &str, created: &str) -> Value {
    json!({
        "id": id,
        "event": "labeled",
        "created_at": created,
        "label": {"name": label},
        "issue": {"number": number}
    })
}

fn review_comment(id: u64, number: u64, commit: Value, created: &str) -> Value {
    json!({
        "id": id,
        "created_at": created,
        "commit_id": commit,
        "original_commit_id": null,
        "pull_request_url": format!("https://api.github.com/repos/example/repo/pulls/{number}"),
        "path": "src/lib.rs",
        "user": {"login": "alice"}
    })
}

#[test]
fn manual_and_cron_triggers_do_not_query_github() {
    assert!(super::poll(Path::new("/missing"), &Trigger::Manual, 0)
        .unwrap()
        .is_empty());
    assert!(
        super::poll(Path::new("/missing"), &Trigger::Cron("0 * * * *".into()), 0)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn failed_checks_use_stable_keys_and_the_pull_request_head() {
    let fixture = Fixture::new();
    fixture.respond(
        "graphql",
        &graphql_page(
            vec![
                pull_request(
                    7,
                    HEAD_A,
                    vec![
                        check_run(Some(10), "CI", "FAILURE", WATERMARK),
                        check_run(Some(11), "Lint", "SUCCESS", T1),
                        check_run(Some(12), "Tests", "FAILURE", T2),
                        status_context("deploy", "FAILURE", T2),
                        check_run(Some(13), "Timeout", "TIMED_OUT", T2),
                    ],
                    false,
                ),
                pull_request(8, HEAD_B, Vec::new(), false),
            ],
            false,
            None,
        ),
    );

    let first = fixture
        .query(&Trigger::CheckFailure, ms(WATERMARK))
        .unwrap();
    assert_eq!(first.len(), 3);
    assert!(first.windows(2).all(|pair| pair[0].at_ms <= pair[1].at_ms));
    assert!(first
        .iter()
        .all(|event| event.base_oid.as_deref() == Some(HEAD_A)));
    assert!(first
        .iter()
        .any(|event| event.key == format!("check-failure:example/repo:7:{HEAD_A}:12")));
    assert!(first
        .iter()
        .any(|event| event.context.contains("Failed check \"Tests\" on PR #7")));
    assert!(first
        .iter()
        .any(|event| event.context.contains("Failed status \"deploy\" on PR #7")));

    let second = fixture
        .query(&Trigger::CheckFailure, ms(WATERMARK))
        .unwrap();
    let keys = |events: &[Occurrence]| {
        events
            .iter()
            .map(|event| event.key.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&first), keys(&second));
    assert!(fixture.args().contains("owner=example"));
    assert!(fixture.args().contains("repo=repo"));
}

#[test]
fn duplicate_event_keys_keep_the_latest_occurrence() {
    let fixture = Fixture::new();
    fixture.respond(
        "graphql",
        &graphql_page(
            vec![pull_request(
                7,
                HEAD_A,
                vec![
                    check_run(Some(10), "CI", "FAILURE", T1),
                    check_run(Some(10), "CI", "FAILURE", T2),
                ],
                false,
            )],
            false,
            None,
        ),
    );
    let events = fixture
        .query(&Trigger::CheckFailure, ms(WATERMARK))
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].at_ms, ms(T2));
}

#[test]
fn check_pagination_is_complete_or_fails_without_truncating() {
    let fixture = Fixture::new();
    fixture.respond(
        "graphql",
        &graphql_page(
            vec![pull_request(
                7,
                HEAD_A,
                vec![check_run(Some(1), "CI", "FAILURE", T1)],
                false,
            )],
            true,
            Some("next"),
        ),
    );
    fixture.respond(
        "graphql-2",
        &graphql_page(
            vec![pull_request(
                8,
                HEAD_B,
                vec![check_run(Some(2), "CI", "FAILURE", T2)],
                false,
            )],
            false,
            None,
        ),
    );
    let events = fixture
        .query(&Trigger::CheckFailure, ms(WATERMARK))
        .unwrap();
    assert_eq!(events.len(), 2);
    assert!(events
        .iter()
        .any(|event| event.base_oid.as_deref() == Some(HEAD_A)));
    assert!(events
        .iter()
        .any(|event| event.base_oid.as_deref() == Some(HEAD_B)));

    let fixture = Fixture::new();
    fixture.respond(
        "graphql",
        &graphql_page(
            vec![pull_request(
                7,
                HEAD_A,
                vec![check_run(None, "CI", "FAILURE", T1)],
                true,
            )],
            false,
            None,
        ),
    );
    let error = fixture
        .query(&Trigger::CheckFailure, ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains("more than 100 checks"));
}

#[test]
fn oversized_event_sets_fail_instead_of_truncating() {
    let fixture = Fixture::new();
    let pull_requests = (0..11)
        .map(|pull| {
            let checks = (0..PAGE_SIZE)
                .map(|check| {
                    check_run(
                        Some((pull * PAGE_SIZE + check) as u64 + 1),
                        "CI",
                        "FAILURE",
                        T1,
                    )
                })
                .collect();
            pull_request(pull as u64 + 1, HEAD_A, checks, false)
        })
        .collect();
    fixture.respond("graphql", &graphql_page(pull_requests, false, None));
    let error = fixture
        .query(&Trigger::CheckFailure, ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains("more than 1000 automation events"));
}

#[test]
fn graphql_failures_and_repeated_cursors_are_reported() {
    let fixture = Fixture::new();
    fixture.respond(
        "graphql",
        &json!({"errors": [{"message": "rate limit exceeded"}]}),
    );
    let error = fixture
        .query(&Trigger::CheckFailure, ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains("rate limit exceeded"));

    let fixture = Fixture::new();
    fixture.respond("graphql", &graphql_page(Vec::new(), true, Some("same")));
    fixture.respond("graphql-2", &graphql_page(Vec::new(), true, Some("same")));
    let error = fixture
        .query(&Trigger::CheckFailure, ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains("repeated pull request cursor"));
}

#[test]
fn review_comments_use_comment_ids_and_precise_commit_oids() {
    let fixture = Fixture::new();
    fixture.respond(
        "comments",
        &json!([
            review_comment(100, 7, json!(HEAD_A), T2),
            {
                "id": 102,
                "created_at": T1,
                "commit_id": null,
                "original_commit_id": "c".repeat(64),
                "pull_request_url": "https://api.github.com/repos/example/repo/pulls/9",
                "path": "src/main.rs",
                "user": {"login": "bob"}
            },
            review_comment(101, 7, json!(HEAD_B), WATERMARK)
        ]),
    );
    let events = fixture
        .query(&Trigger::ReviewComment, ms(WATERMARK))
        .unwrap();
    assert_eq!(events.len(), 2);
    let long_oid = "c".repeat(64);
    assert!(events.iter().any(|event| {
        event.key == "review-comment:example/repo:100" && event.base_oid.as_deref() == Some(HEAD_A)
    }));
    assert!(events.iter().any(|event| {
        event.key == "review-comment:example/repo:102"
            && event.base_oid.as_deref() == Some(long_oid.as_str())
    }));
    assert!(events
        .iter()
        .all(|event| event.context.contains("Review comment on PR #")));
    assert!(fixture
        .args()
        .contains("pulls/comments?sort=created&direction=desc&per_page=100&page=1"));
}

#[test]
fn review_comments_fail_closed_without_a_precise_commit_or_matching_repository() {
    let fixture = Fixture::new();
    fixture.respond(
        "comments",
        &json!([review_comment(100, 7, json!("HEAD"), T2)]),
    );
    let error = fixture
        .query(&Trigger::ReviewComment, ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains("invalid commit"));

    let fixture = Fixture::new();
    fixture.respond(
        "comments",
        &json!([{
            "id": 100,
            "created_at": T2,
            "commit_id": HEAD_A,
            "pull_request_url": "https://api.github.com/repos/other/repo/pulls/7",
            "path": "src/lib.rs",
            "user": {"login": "alice"}
        }]),
    );
    let error = fixture
        .query(&Trigger::ReviewComment, ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains("another repository"));
}

#[test]
fn review_comment_pages_stop_at_the_watermark_and_fail_on_limits() {
    let fixture = Fixture::new();
    let mut comments = Vec::new();
    for index in 0..PAGE_SIZE {
        let created = if index == PAGE_SIZE - 1 {
            WATERMARK
        } else {
            T1
        };
        comments.push(review_comment(index as u64 + 1, 7, json!(HEAD_A), created));
    }
    fixture.respond("comments", &json!(comments));
    let events = fixture
        .query(&Trigger::ReviewComment, ms(WATERMARK))
        .unwrap();
    assert_eq!(events.len(), PAGE_SIZE - 1);
    assert!(!fixture.args().contains("page=2"));

    let fixture = Fixture::new();
    let comments: Vec<_> = (0..PAGE_SIZE)
        .map(|index| review_comment(index as u64 + 1, 7, json!(HEAD_A), T2))
        .collect();
    fixture.respond("comments", &json!(comments));
    let error = fixture
        .query(&Trigger::ReviewComment, ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains(&format!("more than {MAX_PAGES} pages")));
}

#[test]
fn review_comment_since_filter_uses_strictly_earlier_utc_second_and_boundaries() {
    for (since_ms, expected) in [
        (ms(WATERMARK) + 999, Some("2026-12-04T19:59:59Z")),
        (ms(WATERMARK) + 1_000, Some("2026-12-04T20:00:00Z")),
        (999, None),
        (1_000, Some("1970-01-01T00:00:00Z")),
        (2_000, Some("1970-01-01T00:00:01Z")),
        (253_402_300_800_999, Some("9999-12-31T23:59:59Z")),
        (253_402_300_801_000, None),
        (-1, None),
        (i64::MIN, None),
        (i64::MAX, None),
    ] {
        let fixture = Fixture::new();
        fixture.respond("comments", &json!([]));
        fixture.query(&Trigger::ReviewComment, since_ms).unwrap();
        let args = fixture.args();
        match expected {
            Some(since) => assert!(
                args.contains(&format!("&since={since}")),
                "{since_ms}: {args}"
            ),
            None => assert!(!args.contains("since="), "{since_ms}: {args}"),
        }
    }
}

#[test]
fn review_comment_pages_apply_since_and_stop_at_old_edits() {
    let fixture = Fixture::new();
    let comments: Vec<_> = (0..PAGE_SIZE)
        .map(|index| review_comment(index as u64 + 1, 7, json!(HEAD_A), T1))
        .collect();
    fixture.respond("comments", &json!(comments));
    fixture.respond(
        "comments-2",
        &json!([review_comment(999, 7, json!(HEAD_A), OLD)]),
    );
    let events = fixture
        .query(&Trigger::ReviewComment, ms(WATERMARK))
        .unwrap();
    assert_eq!(events.len(), PAGE_SIZE);
    let args = fixture.args();
    let endpoints: Vec<_> = args
        .lines()
        .filter(|line| line.contains("pulls/comments"))
        .collect();
    assert_eq!(endpoints.len(), 2);
    assert!(endpoints
        .iter()
        .all(|endpoint| { endpoint.contains("&since=2026-12-04T19:59:59Z") }));
    assert!(endpoints[1].ends_with("&page=2&since=2026-12-04T19:59:59Z"));
}

#[test]
fn unordered_review_comment_pages_fail_instead_of_dropping_events() {
    let fixture = Fixture::new();
    fixture.respond(
        "comments",
        &json!([
            review_comment(1, 7, json!(HEAD_A), OLD),
            review_comment(2, 7, json!(HEAD_A), T1)
        ]),
    );
    let error = fixture
        .query(&Trigger::ReviewComment, ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains("unexpected order"));
}

#[test]
fn labeled_issues_match_the_exact_label_and_ignore_pull_requests() {
    let fixture = Fixture::new();
    fixture.respond(
        "issues",
        &json!([
            labeled_event(1, 5, "ready", T2),
            labeled_event(2, 6, "ready-extra", T2),
            {
                "id": 3,
                "event": "labeled",
                "created_at": T2,
                "label": {"name": "ready"},
                "issue": {"number": 7, "pull_request": {}}
            },
            {
                "id": 4,
                "event": "labeled",
                "created_at": T2,
                "label": {"name": "ready"},
                "issue": {"number": 8, "pull_request": true}
            },
            {
                "id": 5,
                "event": "unlabeled",
                "created_at": T2,
                "label": {"name": "ready"},
                "issue": {"number": 9}
            },
            labeled_event(6, 10, "ready", WATERMARK),
        ]),
    );
    let events = fixture
        .query(&Trigger::IssueLabeled("ready".into()), ms(WATERMARK))
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].key, "issue-labeled:example/repo:1:ready");
    assert_eq!(events[0].base_oid, None);
    assert!(events[0].context.contains("Issue #5 labeled \"ready\""));
    assert!(fixture.args().contains("issues/events?per_page=100&page=1"));
}

#[test]
fn issue_event_pages_stop_at_the_watermark_and_fail_on_limits() {
    let fixture = Fixture::new();
    let mut events = Vec::new();
    for index in 0..PAGE_SIZE {
        let created = if index == PAGE_SIZE - 1 {
            WATERMARK
        } else {
            T1
        };
        events.push(labeled_event(index as u64 + 1, 5, "other", created));
    }
    fixture.respond("issues", &json!(events));
    let result = fixture
        .query(&Trigger::IssueLabeled("ready".into()), ms(WATERMARK))
        .unwrap();
    assert!(result.is_empty());
    assert!(!fixture.args().contains("page=2"));

    let fixture = Fixture::new();
    let events: Vec<_> = (0..PAGE_SIZE)
        .map(|index| labeled_event(index as u64 + 1, 5, "other", T2))
        .collect();
    fixture.respond("issues", &json!(events));
    let error = fixture
        .query(&Trigger::IssueLabeled("ready".into()), ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains(&format!("more than {MAX_PAGES} pages")));
}

#[test]
fn unordered_issue_event_pages_fail_instead_of_dropping_events() {
    let fixture = Fixture::new();
    fixture.respond(
        "issues",
        &json!([
            labeled_event(1, 5, "ready", OLD),
            labeled_event(2, 5, "ready", T1)
        ]),
    );
    let error = fixture
        .query(&Trigger::IssueLabeled("ready".into()), ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains("unexpected order"));
}

#[test]
fn transport_and_parse_failures_are_reported() {
    let fixture = Fixture::new();
    fixture.fail();
    let error = fixture
        .query(&Trigger::ReviewComment, ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains("authentication required"));

    let fixture = Fixture::new();
    fixture.raw("comments", "not json");
    let error = fixture
        .query(&Trigger::ReviewComment, ms(WATERMARK))
        .unwrap_err();
    assert!(error.contains("invalid automation data"));
}

#[test]
fn repository_requires_a_valid_github_origin() {
    let directory = tempfile::tempdir().unwrap();
    assert!(repository(directory.path()).is_err());
    assert!(Command::new("git")
        .args(["init", "--quiet"])
        .arg(directory.path())
        .status()
        .unwrap()
        .success());
    let remote = |url: &str| {
        Command::new("git")
            .arg("-C")
            .arg(directory.path())
            .args(["remote", "add", "origin", url])
            .status()
            .unwrap()
    };
    assert!(remote("https://github.com/Example/Repo.git").success());
    assert_eq!(repository(directory.path()).unwrap(), "Example/Repo");
    assert!(Command::new("git")
        .arg("-C")
        .arg(directory.path())
        .args([
            "remote",
            "set-url",
            "origin",
            "https://gitlab.com/example/repo.git"
        ])
        .status()
        .unwrap()
        .success());
    assert!(repository(directory.path()).is_err());
}

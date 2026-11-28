use super::*;
use crate::test_support::write_executable;

#[test]
fn captures_issue_discussion_and_pr_reviews_with_room_left_after_a_long_body() {
    let dir = tempfile::tempdir().unwrap();
    let gh = dir.path().join("gh");
    for (kind, noun) in [("issues", "issue"), ("pull", "pr")] {
        let data = serde_json::json!({
            "title": "Readable title", "state": "OPEN", "body": "é".repeat(8000),
            "labels": [{"name": "bug"}], "comments": [{"author":{"login":"sam"}, "body":"Reproduced"}],
            "reviews": if noun == "pr" { vec![serde_json::json!({"author":{"login":"lee"}, "state":"APPROVED","body":"Ship it"})] } else { vec![] }
        });
        write_executable(
            &gh,
            format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > args\ncat <<'JSON'\n{data}\nJSON\n"),
        );
        let link = Link::parse(&format!("https://github.com/example/repo/{kind}/7")).unwrap();
        let a = link.query(&gh, dir.path()).unwrap();
        assert!(a.path.contains("example/repo#7 · Readable title"));
        assert!(a.truncated);
        assert!(a.content.contains("Labels: bug"));
        assert!(a.content.contains("Reproduced"));
        assert_eq!(a.content.contains("APPROVED: Ship it"), noun == "pr");
        assert!(std::fs::read_to_string(dir.path().join("args"))
            .unwrap()
            .starts_with(&format!(
                "{noun}\nview\n7\n--repo\ngithub.com/example/repo\n"
            )));
    }
}

#[test]
fn ci_job_snapshot_selects_the_failure_and_keeps_the_tail_of_large_logs() {
    let dir = tempfile::tempdir().unwrap();
    let gh = dir.path().join("gh");
    write_executable(
        &gh,
        r#"#!/bin/sh
case " $* " in
  *" --json "*) echo '{"name":"CI","status":"completed","conclusion":"failure","jobs":[{"databaseId":2,"name":"other job","status":"completed","conclusion":"success"},{"databaseId":3,"name":"unit","conclusion":"failure","steps":[{"name":"Run tests","number":2,"conclusion":"failure"}]}]}' ;;
  *" --log-failed --job 3 "*) echo "early marker"; head -c 1100000 /dev/zero | tr '\0' x; echo "final error" ;;
  *) exit 1 ;;
esac
"#,
    );
    let link = Link::parse("https://github.com/example/repo/actions/runs/1/job/3").unwrap();
    let a = link.query(&gh, dir.path()).unwrap();
    assert!(a.truncated && a.content.len() <= 16 * 1024);
    assert!(a.content.contains("unit: failure"));
    assert!(a.content.contains("Step 2: Run tests (failure)"));
    assert!(a.content.contains("final error"));
    assert!(!a.content.contains("early marker") && !a.content.contains("other job"));
    let unknown = Link::parse("https://github.com/example/repo/actions/runs/1/job/4").unwrap();
    assert!(unknown.query(&gh, dir.path()).is_err());
}

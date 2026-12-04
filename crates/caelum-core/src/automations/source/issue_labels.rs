use std::path::Path;

use serde_json::Value;

use super::{
    gh::{positive_id, text, timestamp_ms, Client},
    Occurrence, MAX_PAGES, PAGE_SIZE,
};

const FILTER: &str = "map({id: .id, event: .event, created_at: .created_at, label: .label.name, issue: {number: .issue.number, pull_request: ((.issue.pull_request // null) != null)}})";

pub(super) fn poll(
    client: &Client,
    project: &Path,
    repository: &str,
    label: &str,
    since_ms: i64,
) -> Result<Vec<Occurrence>, String> {
    let mut occurrences = Vec::new();
    let mut previous_oldest = i64::MAX;
    for page in 1..=MAX_PAGES {
        let endpoint = format!("repos/{repository}/issues/events?per_page={PAGE_SIZE}&page={page}");
        let events: Vec<Value> = client.get_json(project, &endpoint, FILTER)?;
        if events.len() > PAGE_SIZE {
            return Err("GitHub returned an oversized issue event page".into());
        }
        if events.is_empty() {
            return Ok(occurrences);
        }
        let mut times = Vec::with_capacity(events.len());
        let mut reached_watermark = false;
        for event in &events {
            let at_ms = timestamp_ms(
                event
                    .get("created_at")
                    .ok_or_else(|| "GitHub returned an incomplete issue event".to_owned())?,
                "issue event creation time",
            )?;
            times.push(at_ms);
            if at_ms <= since_ms {
                reached_watermark = true;
                continue;
            }
            if event.get("event").and_then(Value::as_str) != Some("labeled")
                || label_name(event) != Some(label)
                || is_pull_request(event)
            {
                continue;
            }
            let number = positive_id(
                event
                    .pointer("/issue/number")
                    .ok_or_else(|| "GitHub returned an incomplete labeled issue".to_owned())?,
                "issue number",
            )?;
            let id = positive_id(
                event
                    .get("id")
                    .ok_or_else(|| "GitHub returned an incomplete labeled issue".to_owned())?,
                "issue event ID",
            )?;
            let safe_label = text(label, 120);
            occurrences.push(Occurrence {
                key: format!("issue-labeled:{repository}:{id}:{safe_label}"),
                at_ms,
                context: format!(
                    "Issue #{number} labeled \"{safe_label}\" (https://github.com/{repository}/issues/{number})"
                ),
                repository: Some(repository.to_owned()),
                pull_request: None,
                base_oid: None,
            });
        }
        check_descending(&times, previous_oldest)?;
        previous_oldest = *times.last().expect("non-empty issue event page");
        if reached_watermark || events.len() < PAGE_SIZE {
            return Ok(occurrences);
        }
    }
    Err(format!(
        "GitHub returned more than {MAX_PAGES} pages of issue events; refusing to return a partial event set"
    ))
}

fn check_descending(times: &[i64], previous_oldest: i64) -> Result<(), String> {
    if times.windows(2).any(|pair| pair[0] < pair[1]) {
        return Err("GitHub returned issue events in an unexpected order".into());
    }
    if times
        .first()
        .is_some_and(|newest| *newest > previous_oldest)
    {
        return Err("GitHub returned issue event pages in an unexpected order".into());
    }
    Ok(())
}

fn label_name(event: &Value) -> Option<&str> {
    event.get("label").and_then(|label| {
        label
            .as_str()
            .or_else(|| label.get("name").and_then(Value::as_str))
    })
}

fn is_pull_request(event: &Value) -> bool {
    matches!(
        event.pointer("/issue/pull_request"),
        Some(Value::Bool(true)) | Some(Value::Object(_))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn recognizes_both_rest_and_compact_pull_request_issue_shapes() {
        assert!(is_pull_request(&json!({"issue": {"pull_request": {}}})));
        assert!(is_pull_request(&json!({"issue": {"pull_request": true}})));
        assert!(!is_pull_request(&json!({"issue": {"pull_request": null}})));
        assert!(!is_pull_request(&json!({"issue": {"pull_request": false}})));
        assert!(!is_pull_request(&json!({"issue": {"number": 1}})));
    }

    #[test]
    fn label_names_accept_full_and_compacted_events() {
        assert_eq!(
            label_name(&json!({"label": {"name": "ready"}})),
            Some("ready")
        );
        assert_eq!(label_name(&json!({"label": "ready"})), Some("ready"));
        assert_eq!(label_name(&json!({"label": null})), None);
    }
}

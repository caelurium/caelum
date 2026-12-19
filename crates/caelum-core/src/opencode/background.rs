use super::{OpenCodeError, OpenCodeProvider};
use reqwest::Method;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct BackgroundTask {
    pub name: String,
    pub running: bool,
    pub next: Option<u64>,
    pub last: Option<u64>,
    pub outcome: Option<String>,
    pub expires: Option<u64>,
}

impl OpenCodeProvider {
    pub fn background_tasks(
        &self,
        path: impl AsRef<Path>,
        id: &str,
    ) -> Result<Vec<BackgroundTask>, OpenCodeError> {
        let project = self.project(path)?;
        let server = self.server(&project)?;
        self.session_metadata(&server, &project, id)?;
        let query = ("sessionID", id.to_owned());
        let schedules = server.request_json(
            Method::GET,
            "/api/experimental/automation",
            std::slice::from_ref(&query),
            None,
        );
        let jobs = server.request_json(
            Method::GET,
            "/api/experimental/job",
            &[query, ("status", "running".into())],
            None,
        );
        let mut tasks = Vec::new();
        for response in [schedules, jobs] {
            // Older servers may expose just one of these experimental routes.
            if matches!(response, Err(OpenCodeError::HttpStatus { status: 404, .. })) {
                continue;
            }
            let response = response?;
            let items = response["data"].as_array().ok_or_else(|| {
                OpenCodeError::Protocol("background response has no data array".into())
            })?;
            tasks.extend(items.iter().filter_map(|item| task(item, id)));
        }
        tasks.sort_by_key(|t| (!t.running, t.next.unwrap_or(u64::MAX)));
        Ok(tasks)
    }
}

fn task(item: &Value, owner: &str) -> Option<BackgroundTask> {
    if item["sessionID"] != owner {
        return None;
    }
    if let Some(kind) = item["kind"].as_str() {
        // Shells and subagents have dedicated live controls.
        if item["status"] != "running" || matches!(kind, "shell" | "subagent") {
            return None;
        }
        return Some(BackgroundTask {
            name: item["title"].as_str().unwrap_or(kind).into(),
            running: true,
            ..Default::default()
        });
    }
    let running = item["running"] == true;
    if !running && item["status"] != "active" {
        return None;
    }
    Some(BackgroundTask {
        name: item["name"].as_str()?.into(),
        running,
        next: item["nextDueAt"].as_u64(),
        last: item["lastRunAt"].as_u64(),
        outcome: item["lastOutcome"].as_str().map(String::from),
        expires: item["expires"].as_u64(),
    })
}

#[test]
fn watches_belong_to_the_creator_and_retire_when_inactive() {
    let mut watch = serde_json::json!({"sessionID":"s", "name":"Merge watch",
        "status":"active", "nextDueAt":90000, "lastRunAt":30000, "lastOutcome":"failed"});
    assert!(task(&watch, "other").is_none());
    let active = task(&watch, "s").unwrap();
    assert_eq!(active.next, Some(90000));
    assert_eq!(active.outcome.as_deref(), Some("failed"));
    for state in ["paused", "done"] {
        watch["status"] = state.into();
        assert!(task(&watch, "s").is_none());
    }
    watch["running"] = true.into();
    assert!(task(&watch, "s").unwrap().running);
}

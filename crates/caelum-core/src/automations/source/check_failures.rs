use std::path::Path;

use serde_json::Value;

use super::{
    gh::{graphql_errors, oid, positive_id, text, timestamp_ms, value, Client},
    Occurrence, MAX_PAGES, PAGE_SIZE,
};

const QUERY: &str = r#"
query($owner: String!, $repo: String!, $cursor: String) {
  repository(owner: $owner, name: $repo) {
    pullRequests(states: OPEN, first: 100, after: $cursor, orderBy: { field: UPDATED_AT, direction: DESC }) {
      nodes {
        number
        headRefOid
        statusCheckRollup {
          contexts(first: 100) {
            nodes {
              __typename
              ... on CheckRun {
                databaseId
                name
                conclusion
                completedAt
              }
              ... on StatusContext {
                context
                state
                createdAt
              }
            }
            pageInfo { hasNextPage }
          }
        }
      }
      pageInfo { hasNextPage endCursor }
    }
  }
}
"#;

pub(super) fn poll(
    client: &Client,
    project: &Path,
    repository: &str,
    since_ms: i64,
) -> Result<Vec<Occurrence>, String> {
    let (owner, name) = repository
        .split_once('/')
        .ok_or_else(|| "The project GitHub origin is not an owner/repository".to_owned())?;
    let mut occurrences = Vec::new();
    let mut cursor: Option<String> = None;
    for page in 1..=MAX_PAGES {
        let mut arguments = vec![
            "graphql".to_owned(),
            "-f".to_owned(),
            format!("query={QUERY}"),
            "-f".to_owned(),
            format!("owner={owner}"),
            "-f".to_owned(),
            format!("repo={name}"),
        ];
        if let Some(cursor) = &cursor {
            if cursor.len() > 4_096 {
                return Err("GitHub returned an invalid pull request cursor".into());
            }
            arguments.push("-f".to_owned());
            arguments.push(format!("cursor={cursor}"));
        }
        let response: Value = serde_json::from_slice(&client.api(project, &arguments)?)
            .map_err(|error| format!("GitHub returned invalid check data: {error}"))?;
        graphql_errors(&response)?;
        let pull_requests = response
            .pointer("/data/repository/pullRequests")
            .filter(|value| value.is_object())
            .ok_or_else(|| "GitHub returned incomplete pull request data".to_owned())?;
        let nodes = pull_requests
            .get("nodes")
            .and_then(Value::as_array)
            .ok_or_else(|| "GitHub returned incomplete pull request data".to_owned())?;
        if nodes.len() > PAGE_SIZE {
            return Err("GitHub returned an oversized pull request page".into());
        }
        for pull_request in nodes {
            occurrences.extend(pull_request_occurrences(
                repository,
                pull_request,
                since_ms,
            )?);
        }
        let has_next = pull_requests
            .pointer("/pageInfo/hasNextPage")
            .and_then(Value::as_bool)
            .ok_or_else(|| "GitHub returned incomplete pull request data".to_owned())?;
        if !has_next {
            return Ok(occurrences);
        }
        let next = pull_requests
            .pointer("/pageInfo/endCursor")
            .and_then(Value::as_str)
            .filter(|cursor| !cursor.is_empty())
            .ok_or_else(|| "GitHub returned an invalid pull request cursor".to_owned())?;
        if cursor.as_deref() == Some(next) {
            return Err("GitHub returned a repeated pull request cursor".into());
        }
        if page == MAX_PAGES {
            return Err(format!(
                "GitHub returned more than {MAX_PAGES} pages of open pull requests; refusing to return a partial event set"
            ));
        }
        cursor = Some(next.to_owned());
    }
    Ok(occurrences)
}

fn pull_request_occurrences(
    repository: &str,
    pull_request: &Value,
    since_ms: i64,
) -> Result<Vec<Occurrence>, String> {
    let number = positive_id(value(pull_request, "number")?, "pull request number")?;
    let rollup = pull_request
        .get("statusCheckRollup")
        .filter(|rollup| !rollup.is_null());
    let Some(rollup) = rollup else {
        return Ok(Vec::new());
    };
    let contexts = rollup
        .get("contexts")
        .filter(|contexts| !contexts.is_null())
        .ok_or_else(|| "GitHub returned incomplete check contexts".to_owned())?;
    let nodes = contexts
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "GitHub returned incomplete check contexts".to_owned())?;
    if nodes.len() > PAGE_SIZE {
        return Err("GitHub returned an oversized check context page".into());
    }
    match contexts
        .pointer("/pageInfo/hasNextPage")
        .and_then(Value::as_bool)
    {
        Some(false) => {}
        Some(true) => {
            return Err(format!(
                "Pull request #{number} has more than {PAGE_SIZE} checks; refusing to return a partial event set"
            ))
        }
        None => return Err("GitHub returned incomplete check contexts".into()),
    }
    let head = oid(value(pull_request, "headRefOid")?).ok_or_else(|| {
        format!("GitHub returned an invalid head commit for pull request #{number}")
    })?;
    let url = format!("https://github.com/{repository}/pull/{number}");
    let mut occurrences = Vec::new();
    for node in nodes {
        let kind = node
            .get("__typename")
            .and_then(Value::as_str)
            .ok_or_else(|| "GitHub returned a check without a type".to_owned())?;
        match kind {
            "CheckRun" => {
                let conclusion = node
                    .get("conclusion")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !matches!(
                    conclusion,
                    "ACTION_REQUIRED" | "FAILURE" | "STARTUP_FAILURE" | "TIMED_OUT"
                ) {
                    continue;
                }
                let at_ms = timestamp_ms(value(node, "completedAt")?, "check run completion time")?;
                if at_ms <= since_ms {
                    continue;
                }
                let name = text(
                    node.get("name").and_then(Value::as_str).unwrap_or_default(),
                    120,
                );
                let name = if name.is_empty() { "unnamed" } else { &name };
                let key = match node.get("databaseId").and_then(Value::as_u64) {
                    Some(id) if id > 0 => {
                        format!("check-failure:{repository}:{number}:{head}:{id}")
                    }
                    _ => format!("check-failure:{repository}:{number}:{head}:{name}:{at_ms}"),
                };
                occurrences.push(Occurrence {
                    key,
                    at_ms,
                    context: format!("Failed check \"{name}\" on PR #{number} ({url})"),
                    repository: Some(repository.to_owned()),
                    pull_request: Some(number),
                    base_oid: Some(head.clone()),
                });
            }
            "StatusContext" => {
                let state = node
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !matches!(state, "ERROR" | "FAILURE") {
                    continue;
                }
                let at_ms =
                    timestamp_ms(value(node, "createdAt")?, "status context creation time")?;
                if at_ms <= since_ms {
                    continue;
                }
                let name = text(
                    node.get("context")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                    120,
                );
                let name = if name.is_empty() { "unnamed" } else { &name };
                occurrences.push(Occurrence {
                    key: format!(
                        "check-failure:{repository}:{number}:{head}:status:{name}:{at_ms}"
                    ),
                    at_ms,
                    context: format!("Failed status \"{name}\" on PR #{number} ({url})"),
                    repository: Some(repository.to_owned()),
                    pull_request: Some(number),
                    base_oid: Some(head.clone()),
                });
            }
            other => {
                return Err(format!(
                    "GitHub returned an unsupported check type: {}",
                    text(other, 40)
                ))
            }
        }
    }
    Ok(occurrences)
}

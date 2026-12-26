use super::{CodexConnection, CodexError, CodexProvider};
use crate::projects::Project;
use caelum_protocol::{CodexSessionList, CodexThreadInfo};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path, sync::Arc};

#[derive(PartialEq, Eq)]
pub(super) enum ThreadList {
    Active,
    Archived,
    WithSubagents,
}

impl CodexProvider {
    /// Return recent Codex threads whose working directory is this project.
    pub fn list_sessions(
        &self,
        project_path: impl AsRef<Path>,
    ) -> Result<CodexSessionList, CodexError> {
        let project = self.project(project_path)?;
        let connection = self.connection(&project)?;
        Self::list_sessions_on(&project, &connection, ThreadList::Active)
    }

    /// Return archived Codex threads whose working directory is this project.
    pub fn list_archived_sessions(
        &self,
        project_path: impl AsRef<Path>,
    ) -> Result<CodexSessionList, CodexError> {
        let project = self.project(project_path)?;
        let connection = self.connection(&project)?;
        Self::list_sessions_on(&project, &connection, ThreadList::Archived)
    }

    pub(super) fn list_sessions_on(
        project: &Project,
        connection: &CodexConnection,
        list: ThreadList,
    ) -> Result<CodexSessionList, CodexError> {
        let mut cursor = Value::Null;
        let mut seen_cursors = HashSet::new();
        let mut threads = Vec::new();
        // Children participate in ownership, reconnect and idle checks, but
        // are discovered in their parent's transcript, never as sidebar roots.
        let mut sources = vec!["appServer", "cli", "vscode"];
        if list == ThreadList::WithSubagents {
            sources.extend(["subAgent", "subAgentThreadSpawn"]);
        }

        for _ in 0..100 {
            let response = connection.request(
                "thread/list",
                json!({
                    "cursor": cursor,
                    "limit": 100,
                    "sortKey": "updated_at",
                    "archived": list == ThreadList::Archived,
                    "cwd": project.path().to_string_lossy(),
                    "sourceKinds": sources
                }),
            )?;
            let data = response
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    CodexError::Protocol("thread/list response has no data array".into())
                })?;
            for value in data {
                if (project.is_remote() || value.get("cwd").is_some())
                    && !in_checkout(value, project)
                {
                    continue;
                }
                if list != ThreadList::WithSubagents && is_subagent(value) {
                    continue;
                }
                if let Some(thread) = thread_info(value) {
                    connection.remember_thread(&thread.id);
                    threads.push(thread);
                }
            }

            let Some(next) = response.get("nextCursor").filter(|value| !value.is_null()) else {
                break;
            };
            let Some(next_cursor) = next.as_str() else {
                return Err(CodexError::Protocol(
                    "thread/list returned a non-string cursor".into(),
                ));
            };
            if !seen_cursors.insert(next_cursor.to_owned()) {
                return Err(CodexError::Protocol(
                    "thread/list returned a repeated cursor".into(),
                ));
            }
            cursor = Value::String(next_cursor.to_owned());
        }

        Ok(CodexSessionList {
            project: project.info(),
            threads,
        })
    }

    pub(super) fn connection_for_thread(
        &self,
        project: &Project,
        thread_id: &str,
    ) -> Result<Arc<CodexConnection>, CodexError> {
        let connection = self.connection(project)?;
        if !connection.owns_thread(thread_id) {
            Self::list_sessions_on(project, &connection, ThreadList::WithSubagents)?;
        }
        if !connection.owns_thread(thread_id) {
            // A freshly spawned child can be readable before the list index catches up.
            let thread = connection.owned_thread(project, thread_id, false)?;
            if !is_subagent(&thread) || !thread["cwd"].is_string() {
                return Err(CodexError::ThreadNotInProject);
            }
            connection.remember_thread(thread_id);
        }
        Ok(connection)
    }
}

impl CodexConnection {
    pub(super) fn owned_thread(
        &self,
        project: &Project,
        id: &str,
        idle: bool,
    ) -> Result<Value, CodexError> {
        let mut value = self.request("thread/read", json!({"threadId":id}))?;
        let thread = value
            .get_mut("thread")
            .map(Value::take)
            .ok_or(CodexError::ThreadNotInProject)?;
        if id.is_empty() || thread["id"].as_str() != Some(id) || !in_checkout(&thread, project) {
            return Err(CodexError::ThreadNotInProject);
        }
        if idle
            && !matches!(
                thread.pointer("/status/type").and_then(Value::as_str),
                Some("idle" | "notLoaded" | "systemError")
            )
        {
            return Err(CodexError::Protocol(
                "Wait for the source thread to be idle.".into(),
            ));
        }
        Ok(thread)
    }
}

fn is_subagent(thread: &Value) -> bool {
    thread["parentThreadId"].is_string() || !thread["source"]["subAgent"].is_null()
}

pub(super) fn in_checkout(thread: &Value, project: &Project) -> bool {
    match thread.get("cwd") {
        Some(Value::String(dir)) => project.matches(dir),
        None | Some(Value::Null) => project.is_remote(),
        _ => false,
    }
}

pub(super) fn thread_info(value: &Value) -> Option<CodexThreadInfo> {
    Some(CodexThreadInfo {
        is_working: value.pointer("/status/type").and_then(Value::as_str) == Some("active"),
        id: value.get("id")?.as_str()?.to_owned(),
        name: value.get("name").and_then(Value::as_str).map(str::to_owned),
        preview: value
            .get("preview")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        updated_at: value.get("updatedAt").and_then(Value::as_u64),
    })
}

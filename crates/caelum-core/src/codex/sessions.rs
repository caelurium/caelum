use super::{CodexConnection, CodexError, CodexProvider, ThreadList, PROVIDER_NAME};
use crate::{
    application::{CodexPermissions, HistoryAction, Options},
    projects::Project,
};
use caelum_protocol::{
    CodexSessionInfo, CodexSessionList, CodexThreadInfo, LineChanges, ProviderChoice,
    ProviderChoices, ProviderModelChoice, SessionDetails, SessionHistoryPage,
};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

pub(super) fn is_subagent(thread: &Value) -> bool {
    thread["parentThreadId"].is_string() || !thread["source"]["subAgent"].is_null()
}

impl CodexProvider {
    pub(crate) fn side_command(
        &self,
        path: &str,
        id: &str,
    ) -> Result<std::process::Command, String> {
        let project = self.project(path).map_err(|e| e.to_string())?;
        self.connection(&project)
            .and_then(|c| c.owned_thread(&project, id, false))
            .map_err(|e| e.to_string())?;
        if let Some(vm) = &self.inner.remote {
            return vm.side_codex(path);
        }
        let exe = match &self.inner.executable {
            Some(e) => e.clone(),
            None => super::find_codex_executable().map_err(|e| e.to_string())?,
        };
        let mut command = std::process::Command::new(&exe);
        command
            .args(["app-server", "--listen", "stdio://"])
            .env("PATH", crate::executable::path(&exe))
            .current_dir(path);
        Ok(command)
    }

    pub(crate) fn fork_session(
        &self,
        path: &str,
        source: &str,
        turn: &str,
        before: bool,
    ) -> Result<CodexSessionInfo, CodexError> {
        let project = self.project(path)?;
        let connection = self.connection(&project)?;

        connection.require_action(if before {
            HistoryAction::Edit
        } else {
            HistoryAction::Fork
        })?;
        if source.trim().is_empty() || turn.trim().is_empty() {
            return Err(CodexError::InvalidThreadId);
        }
        connection.owned_thread(&project, source, true)?;
        let boundary = if before { "beforeTurnId" } else { "lastTurnId" };
        let result = connection.request(
            "thread/fork",
            json!({"threadId":source,(boundary):turn,"excludeTurns":true,"cwd":project.path()}),
        )?;
        let child = &result["thread"];
        let thread = thread_info(child)
            .filter(|t| {
                !t.id.is_empty()
                    && t.id != source
                    && in_checkout(child, &project)
                    && child["forkedFromId"].as_str() == Some(source)
            })
            .ok_or_else(|| {
                CodexError::Protocol(
                    "Codex returned an unexpected fork identity or checkout.".into(),
                )
            })?;
        connection.remember_thread(&thread.id);
        Ok(CodexSessionInfo {
            project: project.info(),
            thread,
            effort: result["reasoningEffort"].as_str().map(str::to_owned),
            model: result["model"].as_str().map(str::to_owned),
        })
    }

    pub(crate) fn rename(&self, path: &str, id: &str, title: &str) -> Result<(), CodexError> {
        let project = self.project(path)?;
        let connection = self.connection(&project)?;
        connection.owned_thread(&project, id, false)?;
        connection.request("thread/name/set", json!({"threadId":id,"name":title}))?;
        Ok(())
    }

    pub(crate) fn rewind(
        &self,
        path: &str,
        id: &str,
        before: &str,
        tip: &str,
    ) -> Result<(), CodexError> {
        let project = self.project(path)?;
        let connection = self.connection(&project)?;
        connection.require_action(HistoryAction::Rewind)?;
        connection.owned_thread(&project, id, true)?;
        let latest = connection.request(
            "thread/turns/list",
            json!({"threadId":id,"limit":1,"sortDirection":"desc","itemsView":"full"}),
        )?;
        if latest.pointer("/data/0/id").and_then(Value::as_str) != Some(tip) {
            return Err(CodexError::Protocol(
                "History changed. Reopen /rewind to review the new boundary.".into(),
            ));
        }
        let response = connection.request(
            "thread/revert",
            json!({"threadId":id,"beforeTurnId":before}),
        )?;
        if response["thread"]["id"].as_str() != Some(id)
            || !in_checkout(&response["thread"], &project)
        {
            return Err(CodexError::ThreadNotInProject);
        }
        Ok(())
    }

    pub(crate) fn verify_export_owner(&self, path: &str, id: &str) -> Result<(), CodexError> {
        let project = self.project(path)?;
        self.connection(&project)?
            .owned_thread(&project, id, true)
            .map(drop)
    }

    pub(crate) fn check_history_action(
        &self,
        path: &str,
        id: &str,
        action: crate::application::HistoryAction,
    ) -> Result<(), CodexError> {
        let project = self.project(path)?;
        let connection = self.connection(&project)?;
        connection.require_action(action)?;
        let thread = connection.owned_thread(&project, id, true)?;
        if action == HistoryAction::Rewind
            && thread["historyMode"]
                .as_str()
                .is_some_and(|mode| mode != "paginated")
        {
            return Err(CodexError::Protocol("This Codex thread does not use paginated history. Use /fork to keep an earlier conversation instead.".into()));
        }
        Ok(())
    }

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

    pub fn start_session(
        &self,
        project_path: impl AsRef<Path>,
    ) -> Result<CodexSessionInfo, CodexError> {
        self.start_session_with_model(project_path, None)
    }

    pub fn choices(&self, project_path: impl AsRef<Path>) -> Result<ProviderChoices, CodexError> {
        let project = self.project(project_path)?;
        let connection = self.connection(&project)?;
        let mut models = Vec::new();
        let mut default_model = None;
        let mut cursor: Option<String> = None;
        let mut seen = HashSet::new();
        loop {
            let response =
                connection.request("model/list", json!({ "limit": 100, "cursor": cursor }))?;
            let data = response
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(|| CodexError::Protocol("model/list has no data array".into()))?;
            models.extend(data.iter().filter_map(|model| {
                let id = model["model"].as_str()?;
                if model["isDefault"] == true {
                    default_model = Some(id.to_owned());
                }
                Some(ProviderModelChoice {
                    id: id.to_owned(),
                    name: model["displayName"].as_str()?.to_owned(),
                    provider: None,
                    context_window: [
                        "contextWindow",
                        "context_window",
                        "modelContextWindow",
                        "model_context_window",
                        "maxContextTokens",
                        "max_context_tokens",
                    ]
                    .into_iter()
                    .find_map(|key| model[key].as_u64().filter(|&n| n > 0)),
                    efforts: model
                        .get("supportedReasoningEfforts")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|effort| {
                            let id = effort.get("reasoningEffort")?.as_str()?.to_owned();
                            Some(ProviderChoice {
                                name: id.clone(),
                                id,
                            })
                        })
                        .collect(),
                    default_effort: model
                        .get("defaultReasoningEffort")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                })
            }));
            cursor = response
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::to_owned);
            match &cursor {
                Some(next) if seen.insert(next.clone()) => {}
                Some(_) => return Err(CodexError::Protocol("model/list repeated cursor".into())),
                None => break,
            }
        }

        if let Ok(config) = connection.request(
            "config/read",
            json!({ "cwd": project.path().to_string_lossy(), "includeLayers": false }),
        ) {
            if let Some(model) = config.pointer("/config/model").and_then(Value::as_str) {
                default_model = Some(model.to_owned());
            }
            // Some app-server versions only expose the configured model's window.
            if let Some(model) = models
                .iter_mut()
                .find(|m| Some(&m.id) == default_model.as_ref() && m.context_window.is_none())
            {
                model.context_window = config["config"]["model_context_window"]
                    .as_u64()
                    .filter(|&n| n > 0);
            }
        }
        Ok(ProviderChoices {
            models,
            agents: Vec::new(),
            subagents: Vec::new(),
            default_model,
        })
    }

    pub fn start_session_with_model(
        &self,
        project_path: impl AsRef<Path>,
        model: Option<&str>,
    ) -> Result<CodexSessionInfo, CodexError> {
        self.start_session_with_options(project_path, model, None)
    }

    pub fn start_session_with_options(
        &self,
        project_path: impl AsRef<Path>,
        model: Option<&str>,
        permissions: Option<CodexPermissions>,
    ) -> Result<CodexSessionInfo, CodexError> {
        let project = self.project(project_path)?;
        let connection = self.connection(&project)?;
        let policy = permissions.unwrap_or_default();
        let mut params = json!({
            "cwd": project.path().to_string_lossy(),
            "approvalPolicy": policy.approval_policy(),
            "sandbox": policy.sandbox(),
            "serviceName": "caelum",
            "model": model
        });
        if connection
            .version
            .get()
            .is_some_and(|v| *v >= semver::Version::new(0, 148, 0))
        {
            params["historyMode"] = "paginated".into();
        }
        let response = connection.request("thread/start", params)?;
        if project.is_remote() && !in_checkout(&response["thread"], &project) {
            return Err(CodexError::ThreadNotInProject);
        }
        let thread = response
            .get("thread")
            .and_then(thread_info)
            .ok_or_else(|| CodexError::Protocol("thread/start response has no thread".into()))?;
        connection.remember_thread(&thread.id);
        Ok(CodexSessionInfo {
            project: project.info(),
            thread,
            effort: response
                .get("reasoningEffort")
                .and_then(Value::as_str)
                .map(str::to_owned),
            model: response
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }

    pub fn resume_session(
        &self,
        project_path: impl AsRef<Path>,
        thread_id: &str,
    ) -> Result<CodexSessionInfo, CodexError> {
        if thread_id.trim().is_empty() {
            return Err(CodexError::InvalidThreadId);
        }
        let project = self.project(project_path)?;
        let connection = self.connection_for_thread(&project, thread_id)?;
        let response = connection.request(
            "thread/resume",
            json!({ "threadId": thread_id, "excludeTurns": true }),
        )?;
        if response.pointer("/thread/id").and_then(Value::as_str) != Some(thread_id)
            || project.is_remote() && !in_checkout(&response["thread"], &project)
        {
            return Err(CodexError::ThreadNotInProject);
        }
        let thread = response
            .get("thread")
            .and_then(thread_info)
            .ok_or_else(|| CodexError::Protocol("thread/resume response has no thread".into()))?;
        connection.remember_thread(&thread.id);
        Ok(CodexSessionInfo {
            project: project.info(),
            thread,
            effort: response
                .get("reasoningEffort")
                .and_then(Value::as_str)
                .map(str::to_owned),
            model: response
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }

    pub fn session_history(
        &self,
        project_path: impl AsRef<Path>,
        thread_id: &str,
        cursor: Option<&str>,
    ) -> Result<SessionHistoryPage, CodexError> {
        if thread_id.trim().is_empty() {
            return Err(CodexError::InvalidThreadId);
        }
        let project = self.project(project_path)?;
        let connection = self.connection_for_thread(&project, thread_id)?;
        let response = connection.request(
            "thread/turns/list",
            json!({ "threadId": thread_id, "limit": 30, "sortDirection": "desc", "itemsView": "full", "cursor": cursor }),
        )?;
        let data = response
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| CodexError::Protocol("thread/turns/list has no data array".into()))?;
        Ok(SessionHistoryPage {
            agent: None,
            model: None,
            effort: None,
            is_working: cursor.is_none().then(|| {
                data.first().is_some_and(|turn| {
                    turn.get("status").and_then(Value::as_str) == Some("inProgress")
                })
            }),
            data: data.iter().rev().cloned().collect(),
            next_cursor: serde_json::from_value(response["nextCursor"].clone()).map_err(|_| {
                CodexError::Protocol("thread/turns/list returned an invalid cursor".into())
            })?,
        })
    }

    /// Submit one text prompt. The call returns once Codex accepts the turn;
    /// later output is delivered through `subscribe`.
    pub fn send_prompt(
        &self,
        project_path: impl AsRef<Path>,
        thread_id: &str,
        prompt: &str,
    ) -> Result<(), CodexError> {
        self.send_prompt_with_options(project_path, thread_id, prompt, None, None)
    }

    pub fn send_prompt_with_options(
        &self,
        project_path: impl AsRef<Path>,
        thread_id: &str,
        prompt: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<(), CodexError> {
        self.send_prompt_with_permissions(project_path, thread_id, prompt, model, effort, None)
    }

    pub fn send_prompt_with_permissions(
        &self,
        project_path: impl AsRef<Path>,
        thread_id: &str,
        prompt: &str,
        model: Option<&str>,
        effort: Option<&str>,
        permissions: Option<CodexPermissions>,
    ) -> Result<(), CodexError> {
        self.start_prompt(
            project_path,
            thread_id,
            prompt,
            &Options {
                model: model.map(str::to_owned),
                effort: effort.map(str::to_owned),
                permissions,
                ..Default::default()
            },
            None,
        )
        .map(|_| ())
    }

    pub(crate) fn start_prompt(
        &self,
        project_path: impl AsRef<Path>,
        thread_id: &str,
        prompt: &str,
        options: &Options,
        projects: Option<&[crate::application::Binding]>,
    ) -> Result<Option<String>, CodexError> {
        if thread_id.trim().is_empty() {
            return Err(CodexError::InvalidThreadId);
        }
        if prompt.trim().is_empty() {
            return Err(CodexError::EmptyPrompt);
        }
        let (prompt, images) = crate::application::provider_prompt(prompt);
        let mut input = Vec::new();
        if !prompt.is_empty() {
            input.push(json!({"type":"text","text":prompt}));
        }
        input.extend(
            images
                .iter()
                .map(|a| json!({"type":"image","url":a.content})),
        );
        let mut params = json!({
            "threadId": thread_id,
            "model": options.model,
            "effort": options.effort,
            "input": input
        });
        super::sandbox::configure(
            &mut params,
            project_path.as_ref(),
            self.inner.remote.as_deref(),
            options,
            projects,
        )?;
        let project = self.project(project_path)?;
        let connection = self.connection_for_thread(&project, thread_id)?;
        connection.queue_turn(thread_id);
        match connection.request("turn/start", params) {
            Ok(result) => Ok(connection.complete_turn_start(thread_id, &result)),
            Err(error) => {
                connection.remove_pending_turn(thread_id);
                Err(error)
            }
        }
    }

    pub fn session_details(
        &self,
        project_path: impl AsRef<Path>,
        thread_id: &str,
    ) -> Result<SessionDetails, CodexError> {
        let project = self.project(project_path)?;
        let connection = self.connection_for_thread(&project, thread_id)?;
        let response = connection.request("thread/read", json!({ "threadId": thread_id }))?;
        let branch = response
            .pointer("/thread/gitInfo/branch")
            .and_then(Value::as_str)
            .map(str::to_owned);

        let response = connection.request("thread/turns/list", json!({ "threadId": thread_id, "limit": 1, "sortDirection": "desc", "itemsView": "full" })).ok();
        let changes = response
            .as_ref()
            .and_then(|response| response.pointer("/data/0/items"))
            .and_then(Value::as_array)
            .map(|items| {
                let mut total = LineChanges::default();
                for item in items.iter().filter(|item| {
                    item.get("type").and_then(Value::as_str) == Some("fileChange")
                        && item.get("status").and_then(Value::as_str) == Some("completed")
                }) {
                    for change in item
                        .get("changes")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let counts = file_change_lines(change);
                        total.additions += counts.additions;
                        total.deletions += counts.deletions;
                    }
                }
                total
            });
        Ok(SessionDetails {
            branch,
            branches: Vec::new(),
            branch_is_current: false,
            changes,
        })
    }

    pub fn set_session_archived(
        &self,
        project_path: impl AsRef<Path>,
        thread_id: &str,
        archived: bool,
    ) -> Result<(), CodexError> {
        if thread_id.trim().is_empty() {
            return Err(CodexError::InvalidThreadId);
        }
        let project = self.project(project_path)?;
        let connection = self.connection(&project)?;
        let response = connection.request("thread/read", json!({ "threadId": thread_id }))?;
        let cwd = response
            .pointer("/thread/cwd")
            .and_then(Value::as_str)
            .ok_or(CodexError::ThreadNotInProject)?;
        if !project.matches(cwd) {
            return Err(CodexError::ThreadNotInProject);
        }
        if archived
            && response
                .pointer("/thread/status/type")
                .and_then(Value::as_str)
                == Some("active")
        {
            return Err(CodexError::Protocol(
                "stop the running turn before archiving this session".into(),
            ));
        }
        connection.request(
            if archived {
                "thread/archive"
            } else {
                "thread/unarchive"
            },
            json!({ "threadId": thread_id }),
        )?;
        if archived {
            self.inner.questions.clear(
                PROVIDER_NAME,
                &project.path().to_string_lossy(),
                Some(thread_id),
            );
        }
        Ok(())
    }

    pub fn delete_session(
        &self,
        project_path: impl AsRef<Path>,
        thread_id: &str,
    ) -> Result<(), CodexError> {
        if thread_id.trim().is_empty() {
            return Err(CodexError::InvalidThreadId);
        }
        let project = self.project(project_path)?;
        let connection = self.connection(&project)?;
        let response = connection.request("thread/read", json!({ "threadId": thread_id }))?;
        let cwd = response
            .pointer("/thread/cwd")
            .and_then(Value::as_str)
            .ok_or(CodexError::ThreadNotInProject)?;
        if !project.matches(cwd) {
            return Err(CodexError::ThreadNotInProject);
        }
        if response
            .pointer("/thread/status/type")
            .and_then(Value::as_str)
            == Some("active")
        {
            return Err(CodexError::Protocol(
                "stop the running turn before deleting this session".into(),
            ));
        }
        if !Self::list_sessions_on(&project, &connection, ThreadList::Archived)?
            .threads
            .iter()
            .any(|thread| thread.id == thread_id)
        {
            return Err(CodexError::Protocol(
                "only archived Codex sessions can be deleted".into(),
            ));
        }
        connection.request("thread/delete", json!({ "threadId": thread_id }))?;
        self.inner.questions.clear(
            PROVIDER_NAME,
            &project.path().to_string_lossy(),
            Some(thread_id),
        );
        Ok(())
    }

    pub fn cancel_turn(
        &self,
        project_path: impl AsRef<Path>,
        thread_id: &str,
    ) -> Result<(), CodexError> {
        if thread_id.trim().is_empty() {
            return Err(CodexError::InvalidThreadId);
        }
        let project = self.project(project_path)?;
        let connection = self.connection_for_thread(&project, thread_id)?;
        connection.interrupt_turn(thread_id)?;
        self.inner.questions.clear(
            PROVIDER_NAME,
            &project.path().to_string_lossy(),
            Some(thread_id),
        );
        Ok(())
    }
}

fn thread_info(value: &Value) -> Option<CodexThreadInfo> {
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

fn in_checkout(thread: &Value, project: &Project) -> bool {
    match thread.get("cwd") {
        Some(Value::String(dir)) => project.matches(dir),
        None | Some(Value::Null) => project.is_remote(),
        _ => false,
    }
}

impl CodexConnection {
    fn require_action(&self, action: HistoryAction) -> Result<(), CodexError> {
        let (minor, operation) = match action {
            HistoryAction::Fork => (143, "Forking at a chosen turn"),
            HistoryAction::Edit => (145, "Edit in a branch"),
            HistoryAction::Rewind => (148, "Rewinding to a turn"),
        };
        let minimum = semver::Version::new(0, minor, 0);
        if self.version.get().is_some_and(|v| v >= &minimum) {
            Ok(())
        } else {
            Err(CodexError::Protocol(format!(
                "{operation} requires Codex CLI {minimum} or newer."
            )))
        }
    }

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

pub(super) fn file_change_lines(change: &Value) -> LineChanges {
    let diff = change.get("diff").and_then(Value::as_str).unwrap_or("");
    let mut counts = LineChanges::default();
    let mut in_hunk = false;
    let mut unified = false;
    for line in diff.lines() {
        if line.starts_with("@@ ") {
            in_hunk = true;
            unified = true;
        } else if line.starts_with("diff ") {
            in_hunk = false;
        } else if in_hunk {
            if line.starts_with('+') {
                counts.additions += 1;
            }
            if line.starts_with('-') {
                counts.deletions += 1;
            }
        }
    }
    if !unified {
        match change.pointer("/kind/type").and_then(Value::as_str) {
            Some("add") => counts.additions = diff.lines().count() as u64,
            Some("delete") => counts.deletions = diff.lines().count() as u64,
            _ => {}
        }
    }
    counts
}

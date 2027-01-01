use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
};

use caelum_protocol::{AntigravityEvent, PermissionRequest};
use serde_json::{json, Value};

use super::{
    lock, process,
    progress::{ProgressEffect, SessionProgressTracker, REACTIVE_SETTLE_DELAY},
    protocol, questions, AcpConnection, AntigravityError, AntigravityProvider, Connection,
    EventSubscribers, PendingCall, PendingRequests, ReaderContext, SessionRoute, SessionRoutes,
    APPROVAL_TIMEOUT, PROVIDER_NAME, REQUEST_TIMEOUT,
};
use crate::{approvals::ApprovalBroker, json_lines::JsonLines, questions::QuestionBroker};

impl AntigravityProvider {
    /// Whether the Antigravity CLI executable is available on this machine.
    pub fn is_installed(&self) -> bool {
        self.executable().is_ok_and(|path| {
            crate::executable::executable(&path)
                || (path.components().count() == 1
                    && path
                        .to_str()
                        .is_some_and(|name| crate::executable::find(name).is_some()))
        })
    }

    pub(super) fn connection(
        &self,
        project: &crate::projects::Project,
    ) -> Result<Arc<AcpConnection>, AntigravityError> {
        if let Some(existing) = self.live_connection()? {
            return Ok(existing);
        }
        // One ACP startup at a time protects the shared OAuth credential store.
        let _guard = lock(&self.inner.connect_lock);
        if let Some(existing) = self.live_connection()? {
            return Ok(existing);
        }
        let connection = spawn_connection(self.executable()?, project.path(), &self.inner)?;
        let mut slot = lock(&self.inner.connection);
        if matches!(*slot, Connection::Closed) {
            drop(slot);
            connection.close(&self.inner.processes);
            return Err(AntigravityError::ConnectionClosed);
        }
        // Shutdown must be able to interrupt an unresponsive initialize RPC.
        *slot = Connection::Starting(connection.clone());
        drop(slot);
        let initialized = connection.request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {},
                "clientInfo": {"name":"caelum", "version":env!("CARGO_PKG_VERSION")},
            }),
        );
        let mut slot = lock(&self.inner.connection);
        if matches!(*slot, Connection::Closed) {
            return Err(AntigravityError::ConnectionClosed);
        }
        if let Err(error) = initialized {
            *slot = Connection::Vacant;
            drop(slot);
            connection.close(&self.inner.processes);
            return Err(error);
        }
        *slot = Connection::Connected(connection.clone());
        Ok(connection)
    }

    fn live_connection(&self) -> Result<Option<Arc<AcpConnection>>, AntigravityError> {
        match &*lock(&self.inner.connection) {
            Connection::Closed => Err(AntigravityError::ConnectionClosed),
            Connection::Connected(connection) if connection.alive.load(Ordering::Acquire) => {
                Ok(Some(connection.clone()))
            }
            Connection::Vacant | Connection::Starting(_) | Connection::Connected(_) => Ok(None),
        }
    }

    pub(super) fn executable(&self) -> Result<PathBuf, AntigravityError> {
        if let Some(path) = &self.inner.executable {
            return Ok(path.clone());
        }
        // Unit tests must opt into a fixture explicitly; never start the
        // developer's signed-in CLI just because it is installed on PATH.
        if cfg!(test) {
            return Err(AntigravityError::Launch(
                "No Antigravity test executable".into(),
            ));
        }
        if let Some(env_path) = std::env::var_os("CAELUM_ANTIGRAVITY_BIN") {
            let path = PathBuf::from(env_path);
            if !path.as_os_str().is_empty() {
                return Ok(path);
            }
        }
        crate::executable::find("agy").ok_or_else(|| {
            AntigravityError::Launch(
                "Could not find `agy` on PATH. Install Antigravity CLI or set CAELUM_ANTIGRAVITY_BIN."
                    .into(),
            )
        })
    }
}

pub(super) enum ReplyRoute {
    New(SessionRoute),
    Load(String, SessionRoute),
    Other,
}

impl AcpConnection {
    pub(super) fn request(&self, method: &str, params: Value) -> Result<Value, AntigravityError> {
        self.request_routed(method, params, ReplyRoute::Other)
    }

    pub(super) fn request_routed(
        &self,
        method: &str,
        params: Value,
        route: ReplyRoute,
    ) -> Result<Value, AntigravityError> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(AntigravityError::ConnectionClosed);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let id_key = id.to_string();
        let (sender, receiver) = mpsc::channel();
        lock(&self.pending).insert(id_key.clone(), PendingCall::Reply { sender, route });
        if let Err(error) = self
            .writer
            .send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
        {
            lock(&self.pending).remove(&id_key);
            return Err(AntigravityError::Transport(error));
        }

        match receiver.recv_timeout(REQUEST_TIMEOUT) {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(message)) => Err(AntigravityError::Rpc(message)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                lock(&self.pending).remove(&id_key);
                Err(AntigravityError::RequestTimedOut(method.to_owned()))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(AntigravityError::ConnectionClosed),
        }
    }

    pub(super) fn send_prompt(
        &self,
        request: u64,
        session_id: &str,
        params: Value,
    ) -> Result<(), AntigravityError> {
        send_prompt_parts(
            &self.writer,
            &self.pending,
            request,
            &self.alive,
            session_id,
            params,
        )
    }

    pub(super) fn notify(&self, method: &str, params: Value) -> Result<(), AntigravityError> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(AntigravityError::ConnectionClosed);
        }
        self.writer
            .send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
            .map_err(AntigravityError::Transport)
    }
}

pub(super) fn send_prompt_parts(
    writer: &JsonLines,
    pending: &PendingRequests,
    request: u64,
    alive: &Arc<AtomicBool>,
    session_id: &str,
    params: Value,
) -> Result<(), AntigravityError> {
    if !alive.load(Ordering::Acquire) {
        return Err(AntigravityError::ConnectionClosed);
    }
    let id_key = request.to_string();
    lock(pending).insert(
        id_key.clone(),
        PendingCall::Prompt {
            session_id: session_id.to_owned(),
            request,
        },
    );
    if let Err(error) = writer.send(
        &json!({ "jsonrpc": "2.0", "id": request, "method": "session/prompt", "params": params }),
    ) {
        lock(pending).remove(&id_key);
        return Err(AntigravityError::Transport(error));
    }
    Ok(())
}

fn spawn_connection(
    executable: PathBuf,
    project_path: &Path,
    inner: &super::ProviderInner,
) -> Result<Arc<AcpConnection>, AntigravityError> {
    let (process, launch_dir, stdin, stdout) =
        process::Process::launch(&executable, &inner.processes)?;

    let writer = JsonLines::new(stdin);
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let next_id = Arc::new(AtomicU64::new(1));
    let alive = Arc::new(AtomicBool::new(true));
    let progress = Arc::new(Mutex::new(SessionProgressTracker::default()));
    let replays = Arc::new(Mutex::new(HashMap::new()));
    let commands = Arc::new(super::catalogue::Commands::default());
    let session_titles = Arc::new(Mutex::new(HashMap::new()));
    let session_routes = SessionRoutes::default();
    let transcripts = Arc::new(Mutex::new(super::titles::TranscriptStore::default()));

    let connection = Arc::new(AcpConnection {
        process,
        _launch_dir: launch_dir,
        writer: writer.clone(),
        pending: pending.clone(),
        next_id: next_id.clone(),
        alive: alive.clone(),
        workers: Mutex::default(),
        progress: progress.clone(),
        replays: replays.clone(),
        choices: Mutex::default(),
        tier: Arc::new(Mutex::new(None)),
        commands: commands.clone(),
        session_titles: session_titles.clone(),
        session_routes: session_routes.clone(),
        session_changes: Mutex::new(HashMap::new()),
        transcripts: transcripts.clone(),
    });

    spawn_reader(
        stdout,
        ReaderContext {
            processes: Arc::downgrade(&inner.processes),
            process,
            pending,
            writer,
            next_id,
            alive,
            subscribers: inner.subscribers.clone(),
            approvals: inner.approvals.clone(),
            questions: inner.questions.clone(),
            default_project: project_path.to_path_buf(),
            progress,
            replays,
            commands,
            metadata: inner.metadata.clone(),
            session_titles,
            session_routes,
            transcripts,
        },
    );

    Ok(connection)
}

fn resolve_project(
    session_routes: &SessionRoutes,
    session_id: Option<&str>,
    default_project: &str,
) -> String {
    session_id
        .and_then(|sid| lock(session_routes).get(sid).map(|r| r.project.clone()))
        .unwrap_or_else(|| default_project.to_owned())
}

fn spawn_reader(stdout: std::process::ChildStdout, context: ReaderContext) {
    thread::spawn(move || {
        let ReaderContext {
            processes,
            process,
            pending,
            writer,
            next_id,
            alive,
            subscribers,
            approvals,
            questions,
            default_project,
            progress,
            replays,
            commands,
            metadata,
            session_titles,
            session_routes,
            transcripts,
        } = context;
        let default_project = default_project.to_string_lossy().into_owned();
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            let line = match line {
                Ok(line) => line,
                Err(_) => break,
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            let has_method = message.get("method").and_then(Value::as_str).is_some();
            let has_id = message.get("id").is_some_and(|id| !id.is_null());

            if has_id && !has_method {
                let id_key = id_to_key(&message["id"]);
                let call = lock(&pending).remove(&id_key);
                let result = if let Some(error) = message.get("error").filter(|e| !e.is_null()) {
                    Err(error["message"]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| error.to_string()))
                } else {
                    Ok(message.get("result").cloned().unwrap_or(Value::Null))
                };
                match call {
                    Some(PendingCall::Reply { sender, route }) => {
                        // The very next line can already be a live notification.
                        match (route, &result) {
                            (ReplyRoute::New(route), Ok(reply)) => {
                                if let Some(id) =
                                    reply["sessionId"].as_str().filter(|id| !id.is_empty())
                                {
                                    lock(&session_routes).insert(id.into(), route);
                                }
                            }
                            (ReplyRoute::Load(id, route), reply) => {
                                lock(&replays).remove(&id);
                                if reply.as_ref().is_ok_and(|r| {
                                    r.is_object() && r.get("sessionId").is_none_or(|sid| sid == &id)
                                }) {
                                    lock(&session_routes).insert(id, route);
                                }
                            }
                            _ => {}
                        }
                        let _ = sender.send(result);
                    }
                    Some(PendingCall::Prompt {
                        session_id,
                        request,
                    }) => {
                        let usage = result.as_ref().ok().and_then(|r| r.get("usage")).cloned();
                        let mut current = lock(&progress);
                        let Some(effect) = current.on_prompt_replied(&session_id, request, result)
                        else {
                            continue;
                        };
                        let project =
                            resolve_project(&session_routes, Some(&session_id), &default_project);
                        if let Some(usage) = usage {
                            publish_event(
                                &subscribers,
                                AntigravityEvent {
                                    project_path: project.clone(),
                                    session_id: Some(session_id.clone()),
                                    method: "antigravity/turnUsage".into(),
                                    params: json!({"usage":usage}),
                                },
                            );
                        }
                        dispatch_progress_effect(
                            &project,
                            effect,
                            &subscribers,
                            &progress,
                            &questions,
                        );
                    }
                    None => {}
                }
                continue;
            }

            if has_method && has_id {
                let method = message["method"].as_str().unwrap_or_default().to_owned();
                let id = message["id"].clone();
                let params = message.get("params").cloned().unwrap_or(Value::Null);
                let route = params["sessionId"]
                    .as_str()
                    .and_then(|sid| lock(&session_routes).get(sid).cloned());
                let Some(route) = route else {
                    let _ = writer.send(&json!({"jsonrpc":"2.0","id":id,
                        "error":{"code":-32602,"message":"Unknown Antigravity session"}}));
                    continue;
                };
                handle_server_request(&writer, &approvals, &route, id, &method, params);
                continue;
            }

            if has_method {
                let method = message["method"].as_str().unwrap_or_default();
                let params = message.get("params").cloned().unwrap_or(Value::Null);
                if method == "session/update" {
                    let update = &params["update"];
                    let Some(sid) = params["sessionId"].as_str() else {
                        continue;
                    };
                    // Never attribute a late update from a closed probe to
                    // the first project that started this shared transport.
                    let Some(project) = lock(&session_routes).get(sid).map(|r| r.project.clone())
                    else {
                        continue;
                    };
                    let kind = update["sessionUpdate"].as_str();
                    if kind == Some("session_info_update") {
                        if let Some(title) = update["title"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            lock(&session_titles).insert(sid.to_owned(), title.to_owned());
                        }
                    }
                    // Command updates describe the live worker even if
                    // advertised before the session/load response.
                    if kind != Some("available_commands_update") {
                        if let Some(replay) = lock(&replays).get(sid) {
                            let _ = replay.send(update.clone());
                            continue;
                        }
                    }
                    match kind {
                        Some("available_commands_update") => commands.update(&project, update),
                        Some("current_mode_update" | "config_option_update") => {
                            let mut store = lock(&metadata);
                            let mut options = store.options(Path::new(&project), sid);
                            protocol::update_options(&mut options, update);
                            let _ = store.set_options(Path::new(&project), sid, &options);
                        }
                        _ => {}
                    }
                    handle_session_update(
                        &project,
                        &params,
                        &writer,
                        &pending,
                        &next_id,
                        &alive,
                        &questions,
                        &subscribers,
                        &progress,
                        &transcripts,
                    );
                }
            }
        }

        let mut affected_projects: HashSet<String> = lock(&session_routes)
            .values()
            .map(|r| r.project.clone())
            .collect();
        affected_projects.insert(default_project.clone());
        for project in &affected_projects {
            questions.clear(PROVIDER_NAME, project, None);
            approvals.dismiss_project(PROVIDER_NAME, project);
        }
        if alive.swap(false, Ordering::AcqRel) {
            if let Some(processes) = processes.upgrade() {
                process.terminate(&processes);
            }
        }
        let remaining: Vec<_> = lock(&pending).drain().map(|(_, call)| call).collect();
        for call in remaining {
            match call {
                PendingCall::Reply { sender, .. } => {
                    let _ = sender.send(Err("Antigravity ACP connection closed".into()));
                }
                PendingCall::Prompt {
                    session_id,
                    request,
                } => {
                    let Some(effect) = lock(&progress).on_prompt_replied(
                        &session_id,
                        request,
                        Err("Antigravity ACP connection closed".into()),
                    ) else {
                        continue;
                    };
                    debug_assert!(matches!(effect, ProgressEffect::TurnCompleted { .. }));
                    let project =
                        resolve_project(&session_routes, Some(&session_id), &default_project);
                    publish_event(
                        &subscribers,
                        AntigravityEvent {
                            project_path: project,
                            session_id: Some(session_id),
                            method: "antigravity/turnCompleted".into(),
                            params: json!({
                                "stopReason": "disconnected",
                                "error": "Antigravity ACP connection closed",
                            }),
                        },
                    );
                }
            }
        }
        let disconnected_effects = lock(&progress).on_disconnected();
        for effect in disconnected_effects {
            let sid = match &effect {
                ProgressEffect::TurnYielded { session_id }
                | ProgressEffect::ScheduleSettle { session_id, .. }
                | ProgressEffect::TurnCompleted { session_id, .. } => Some(session_id.as_str()),
            };
            let project = resolve_project(&session_routes, sid, &default_project);
            dispatch_progress_effect(&project, effect, &subscribers, &progress, &questions);
        }
        for project in affected_projects {
            publish_event(
                &subscribers,
                AntigravityEvent {
                    project_path: project,
                    session_id: None,
                    method: "antigravity/processExited".into(),
                    params: Value::Null,
                },
            );
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn handle_session_update(
    project: &str,
    params: &Value,
    writer: &JsonLines,
    pending: &PendingRequests,
    next_id: &Arc<AtomicU64>,
    alive: &Arc<AtomicBool>,
    questions: &QuestionBroker,
    subscribers: &EventSubscribers,
    progress: &Arc<Mutex<SessionProgressTracker>>,
    transcripts: &Arc<Mutex<super::titles::TranscriptStore>>,
) {
    let session_id = params["sessionId"].as_str().map(str::to_owned);
    let update = &params["update"];
    let kind = update["sessionUpdate"].as_str().unwrap_or_default();

    if kind == "agent_message_chunk"
        && session_id
            .as_deref()
            .is_some_and(|sid| questions.has_awaiting(PROVIDER_NAME, project, sid))
    {
        return;
    }

    if matches!(kind, "user_message_chunk" | "agent_message_chunk") {
        if let Some(sid) = session_id.as_deref() {
            let text = protocol::chunk_text(update);
            if !text.is_empty() {
                lock(transcripts).record_chunk(sid, kind == "user_message_chunk", &text);
            }
        }
    }

    if matches!(kind, "tool_call" | "tool_call_update") && questions::is_ask_question(update) {
        if let (Some(sid), Some(tool_id)) = (
            session_id.as_deref(),
            update["toolCallId"].as_str().filter(|s| !s.is_empty()),
        ) {
            match update["status"].as_str() {
                Some("pending") => {
                    questions::register_from_update(
                        questions,
                        questions::QuestionReplyContext {
                            project_path: project.to_owned(),
                            session_id: sid.to_owned(),
                            writer: writer.clone(),
                            pending: pending.clone(),
                            next_id: next_id.clone(),
                            alive: alive.clone(),
                            progress: progress.clone(),
                            subscribers: subscribers.clone(),
                        },
                        update,
                    );
                }
                Some("completed" | "failed" | "cancelled" | "interrupted" | "error") => {
                    questions.dismiss(PROVIDER_NAME, project, sid, tool_id);
                }
                _ => {}
            }
        }
    }

    let effect = session_id
        .as_deref()
        .and_then(|sid| lock(progress).on_session_update(sid, kind, update));

    if !kind.is_empty() {
        publish_event(
            subscribers,
            AntigravityEvent {
                project_path: project.to_owned(),
                session_id,
                method: kind.to_owned(),
                params: update.clone(),
            },
        );
    }

    if let Some(effect) = effect {
        dispatch_progress_effect(project, effect, subscribers, progress, questions);
    }
}

pub(super) fn dispatch_progress_effect(
    project: &str,
    effect: ProgressEffect,
    subscribers: &EventSubscribers,
    progress: &Arc<Mutex<SessionProgressTracker>>,
    questions: &QuestionBroker,
) {
    match effect {
        ProgressEffect::TurnYielded { session_id } => {
            publish_event(
                subscribers,
                AntigravityEvent {
                    project_path: project.to_owned(),
                    session_id: Some(session_id.clone()),
                    method: "antigravity/turnYielded".into(),
                    params: json!({ "sessionId": session_id }),
                },
            );
        }
        ProgressEffect::TurnCompleted {
            session_id,
            stop_reason,
            error,
        } => {
            let awaiting_question =
                error.is_none() && questions.has_pending(PROVIDER_NAME, project, &session_id);
            let mut params = match error {
                Some(error) => json!({
                    "sessionId": session_id,
                    "stopReason": stop_reason,
                    "error": error,
                }),
                None => json!({
                    "sessionId": session_id,
                    "stopReason": stop_reason,
                }),
            };
            if awaiting_question {
                params["awaitingQuestion"] = json!(true);
            }
            publish_event(
                subscribers,
                AntigravityEvent {
                    project_path: project.to_owned(),
                    session_id: Some(session_id),
                    method: "antigravity/turnCompleted".into(),
                    params,
                },
            );
        }
        ProgressEffect::ScheduleSettle {
            session_id,
            generation,
        } => {
            let project = project.to_owned();
            let subscribers = subscribers.clone();
            let progress = progress.clone();
            let questions = questions.clone();
            thread::spawn(move || {
                thread::sleep(REACTIVE_SETTLE_DELAY);
                let completed = lock(&progress).on_settle_timer(&session_id, generation);
                if let Some(effect) = completed {
                    dispatch_progress_effect(&project, effect, &subscribers, &progress, &questions);
                }
            });
        }
    }
}

fn handle_server_request(
    writer: &JsonLines,
    approvals: &ApprovalBroker,
    route: &SessionRoute,
    id: Value,
    method: &str,
    params: Value,
) {
    if method != "session/request_permission" {
        let _ = writer.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not supported: {method}") }
        }));
        return;
    }

    if route.caelum_mcp {
        if let Some(option) = protocol::caelum_mcp_option(&params) {
            reply_permission(writer, id, Some(option));
            return;
        }
    }
    let request_id = id_to_key(&id);
    let session_id = params["sessionId"].as_str().map(str::to_owned);
    let tool = &params["toolCall"];
    let summary = tool["title"]
        .as_str()
        .or_else(|| tool["name"].as_str())
        .unwrap_or("Approve Antigravity action")
        .to_owned();
    let description = if !tool["rawInput"].is_null() {
        serde_json::to_string_pretty(&tool["rawInput"]).unwrap_or_else(|_| summary.clone())
    } else {
        summary.clone()
    };
    // Register in wire order so EOF cannot dismiss requests before they exist.
    let waiter = approvals.request(PermissionRequest {
        provider: PROVIDER_NAME.into(),
        project_path: route.project.clone(),
        session_id,
        request_id,
        summary,
        description,
        provider_details: params.clone(),
    });
    let writer = writer.clone();
    thread::spawn(move || {
        let option = waiter
            .ok()
            .and_then(|w| w.decision(APPROVAL_TIMEOUT))
            .and_then(|decision| protocol::permission_option(&params, decision));
        reply_permission(&writer, id, option);
    });
}

fn reply_permission(writer: &JsonLines, id: Value, option: Option<&str>) {
    let outcome = match option {
        Some(id) => json!({ "outcome": "selected", "optionId": id }),
        None => json!({ "outcome": "cancelled" }),
    };
    let _ = writer.send(&json!({"jsonrpc":"2.0", "id":id, "result":{"outcome":outcome}}));
}

pub(super) fn publish_event(subscribers: &EventSubscribers, event: AntigravityEvent) {
    lock(subscribers).retain(|subscriber| subscriber.send(event.clone()).is_ok());
}

fn id_to_key(id: &Value) -> String {
    match id {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

impl super::AntigravityProvider {
    pub(crate) fn side_command(
        &self,
        path: &str,
        id: &str,
    ) -> Result<std::process::Command, String> {
        let project = crate::projects::Project::open(path).map_err(|e| e.to_string())?;
        let c = self.connection(&project).map_err(|e| e.to_string())?;
        self.verify_session_owned(&c, &project, id)
            .map_err(|e| e.to_string())?;
        let exe = self.executable().map_err(|e| e.to_string())?;
        let mut cmd = std::process::Command::new(&exe);
        cmd.args([
            "acp",
            "--stdio",
            "--sandbox",
            "--include-default-customizations=false",
        ])
        .env("PATH", crate::executable::path(&exe));
        Ok(cmd)
    }
}

use std::{
    collections::HashSet,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
};

use caelum_protocol::{AntigravityEvent, PermissionRequest};
use serde_json::{json, Map, Value};

use super::{
    lock, process,
    progress::{ProgressEffect, SessionProgressTracker, REACTIVE_SETTLE_DELAY},
    protocol, questions, AcpConnection, AntigravityError, AntigravityProvider, Connection,
    EventSubscribers, PendingCall, ReaderContext, APPROVAL_TIMEOUT, PROVIDER_NAME, REQUEST_TIMEOUT,
};
use crate::{json_lines::JsonLines, questions::QuestionBroker};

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
    New(String),
    Load(String),
    Other,
}

impl AcpConnection {
    pub(super) fn request(&self, method: &str, params: Value) -> Result<Value, AntigravityError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();
        let route = match method {
            "session/new" => ReplyRoute::New(params["cwd"].as_str().unwrap().into()),
            "session/load" => ReplyRoute::Load(params["sessionId"].as_str().unwrap().into()),
            _ => ReplyRoute::Other,
        };
        self.send_request(id, method, params, PendingCall::Reply { sender, route })?;

        match receiver.recv_timeout(REQUEST_TIMEOUT) {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(message)) => Err(AntigravityError::Rpc(message)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                lock(&self.pending).remove(&id.to_string());
                Err(AntigravityError::RequestTimedOut(method.to_owned()))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(AntigravityError::ConnectionClosed),
        }
    }

    pub(super) fn send_request(
        &self,
        id: u64,
        method: &str,
        params: Value,
        call: PendingCall,
    ) -> Result<(), AntigravityError> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(AntigravityError::ConnectionClosed);
        }
        lock(&self.pending).insert(id.to_string(), call);
        let mut message = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        message["params"] = params;
        if let Err(error) = self.writer.send(&message) {
            lock(&self.pending).remove(&id.to_string());
            return Err(AntigravityError::Transport(error));
        }
        Ok(())
    }

    pub(super) fn notify(&self, method: &str, params: Value) -> Result<(), AntigravityError> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(AntigravityError::ConnectionClosed);
        }
        let mut message = json!({ "jsonrpc": "2.0", "method": method });
        message["params"] = params;
        self.writer
            .send(&message)
            .map_err(AntigravityError::Transport)
    }
}

fn spawn_connection(
    executable: PathBuf,
    project_path: &Path,
    inner: &super::ProviderInner,
) -> Result<Arc<AcpConnection>, AntigravityError> {
    let (process, launch_dir, stdin, stdout) =
        process::Process::launch(&executable, &inner.processes)?;

    let connection = Arc::new(AcpConnection {
        process,
        _launch_dir: launch_dir,
        writer: JsonLines::new(stdin),
        pending: Mutex::default(),
        next_id: AtomicU64::new(1),
        alive: AtomicBool::new(true),
        subscribers: inner.subscribers.clone(),
        workers: Mutex::default(),
        progress: Arc::default(),
        replays: Mutex::default(),
        choices: Mutex::default(),
        tier: Mutex::default(),
        commands: Default::default(),
        session_titles: Mutex::default(),
        session_projects: Mutex::default(),
        session_changes: Mutex::default(),
        transcripts: Mutex::default(),
    });

    let reader = ReaderContext {
        processes: Arc::downgrade(&inner.processes),
        connection: connection.clone(),
        approvals: inner.approvals.clone(),
        questions: inner.questions.clone(),
        default_project: project_path.to_string_lossy().into_owned(),
        metadata: inner.metadata.clone(),
    };
    thread::spawn(move || reader.run(BufReader::new(stdout)));

    Ok(connection)
}

impl ReaderContext {
    fn run(&self, mut reader: impl BufRead) {
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(Value::Object(message)) = serde_json::from_str(trimmed) {
                self.receive(message);
            }
        }
        self.disconnected();
    }

    fn receive(&self, mut message: Map<String, Value>) {
        let method = message.remove("method");
        let id = message.remove("id").filter(|id| !id.is_null());
        match (method.as_ref().and_then(Value::as_str), id) {
            (None, Some(id)) => self.reply(id, message),
            (Some(method), Some(id)) => {
                self.server_request(id, method, message.remove("params").unwrap_or_default());
            }
            (Some("session/update"), None) => {
                if let Some(Value::Object(params)) = message.remove("params") {
                    self.session_update(params);
                }
            }
            _ => {}
        }
    }

    fn reply(&self, id: Value, mut message: Map<String, Value>) {
        let connection = &self.connection;
        let key = match id {
            Value::String(key) => key,
            _ => id.to_string(),
        };
        let Some(call) = lock(&connection.pending).remove(&key) else {
            return;
        };
        let result = if let Some(error) = message.get("error").filter(|e| !e.is_null()) {
            Err(error["message"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| error.to_string()))
        } else {
            Ok(message.remove("result").unwrap_or_default())
        };
        match call {
            PendingCall::Reply { sender, route } => {
                // The very next line can already be a live notification.
                match (route, &result) {
                    (ReplyRoute::New(project), Ok(reply)) => {
                        if let Some(id) = reply["sessionId"].as_str() {
                            lock(&connection.session_projects).insert(id.into(), project);
                        }
                    }
                    (ReplyRoute::Load(id), _) => {
                        lock(&connection.replays).remove(&id);
                    }
                    _ => {}
                }
                let _ = sender.send(result);
            }
            PendingCall::Prompt {
                session_id,
                request,
            } => {
                self.prompt_replied(session_id, request, result);
            }
        }
    }

    fn prompt_replied(&self, session_id: String, request: u64, mut result: Result<Value, String>) {
        let usage = result
            .as_mut()
            .ok()
            .and_then(|r| r.get_mut("usage"))
            .map(Value::take);
        let mut current = lock(&self.connection.progress);
        let Some(effect) = current.on_prompt_replied(&session_id, request, result) else {
            return;
        };
        let project = self.resolve_project(&session_id);
        if let Some(usage) = usage {
            let mut params = json!({});
            params["usage"] = usage;
            publish_event(
                &self.connection.subscribers,
                AntigravityEvent {
                    project_path: project.clone(),
                    session_id: Some(session_id),
                    method: "antigravity/turnUsage".into(),
                    params,
                },
            );
        }
        self.dispatch(&project, effect);
    }

    fn resolve_project(&self, session_id: &str) -> String {
        lock(&self.connection.session_projects)
            .get(session_id)
            .cloned()
            .unwrap_or_else(|| self.default_project.clone())
    }

    fn dispatch(&self, project: &str, effect: ProgressEffect) {
        dispatch_progress_effect(
            project,
            effect,
            &self.connection.subscribers,
            &self.connection.progress,
            &self.questions,
        );
    }

    fn disconnected(&self) {
        let connection = &self.connection;
        let mut affected_projects: HashSet<String> = lock(&connection.session_projects)
            .values()
            .cloned()
            .collect();
        affected_projects.insert(self.default_project.clone());
        for project in &affected_projects {
            self.questions.clear(PROVIDER_NAME, project, None);
            self.approvals.dismiss_project(PROVIDER_NAME, project);
        }
        if connection.alive.swap(false, Ordering::AcqRel) {
            if let Some(processes) = self.processes.upgrade() {
                connection.process.terminate(&processes);
            }
        }
        let remaining = std::mem::take(&mut *lock(&connection.pending));
        for call in remaining.into_values() {
            match call {
                PendingCall::Reply { sender, .. } => {
                    let _ = sender.send(Err("Antigravity ACP connection closed".into()));
                }
                PendingCall::Prompt {
                    session_id,
                    request,
                } => {
                    let Some(effect) = lock(&connection.progress).on_prompt_replied(
                        &session_id,
                        request,
                        Err("Antigravity ACP connection closed".into()),
                    ) else {
                        continue;
                    };
                    debug_assert!(matches!(effect, ProgressEffect::TurnCompleted { .. }));
                    publish_event(
                        &connection.subscribers,
                        AntigravityEvent {
                            project_path: self.resolve_project(&session_id),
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
        let disconnected_effects = lock(&connection.progress).on_disconnected();
        for effect in disconnected_effects {
            let sid = match &effect {
                ProgressEffect::TurnYielded { session_id }
                | ProgressEffect::ScheduleSettle { session_id, .. }
                | ProgressEffect::TurnCompleted { session_id, .. } => session_id,
            };
            let project = self.resolve_project(sid);
            self.dispatch(&project, effect);
        }
        for project in affected_projects {
            publish_event(
                &connection.subscribers,
                AntigravityEvent {
                    project_path: project,
                    session_id: None,
                    method: "antigravity/processExited".into(),
                    params: Value::Null,
                },
            );
        }
    }

    fn session_update(&self, mut params: Map<String, Value>) {
        let Some(Value::String(session_id)) = params.remove("sessionId") else {
            return;
        };
        // Never attribute a late update from a closed probe to the first
        // project that started this shared transport.
        let connection = &self.connection;
        let Some(project) = lock(&connection.session_projects).get(&session_id).cloned() else {
            return;
        };
        let update = params.remove("update").unwrap_or_default();
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        if kind == "session_info_update" {
            if let Some(title) = update["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                lock(&connection.session_titles).insert(session_id.clone(), title.to_owned());
            }
        }
        // Command updates describe the live worker even before session/load replies.
        if kind == "available_commands_update" {
            connection.commands.update(&project, &update);
        } else if let Some(replay) = lock(&connection.replays).get(&session_id) {
            let _ = replay.send(update);
            return;
        }

        match kind {
            "" => return,
            "current_mode_update" | "config_option_update" => {
                let mut store = lock(&self.metadata);
                let path = Path::new(&project);
                let mut options = store.options(path, &session_id);
                protocol::update_options(&mut options, &update);
                let _ = store.set_options(path, &session_id, &options);
            }
            "user_message_chunk" | "agent_message_chunk" => {
                let is_user = kind == "user_message_chunk";
                if !is_user
                    && self
                        .questions
                        .has_awaiting(PROVIDER_NAME, &project, &session_id)
                {
                    return;
                }
                let text = protocol::chunk_text_ref(&update);
                if !text.is_empty() {
                    lock(&connection.transcripts).record_chunk(&session_id, is_user, text);
                }
            }
            "tool_call" | "tool_call_update" if questions::is_ask_question(&update) => {
                self.question_update(&project, &session_id, &update);
            }
            _ => {}
        }

        let follow_up = lock(&connection.progress)
            .on_session_update(&session_id, kind, &update)
            .map(|effect| (project.clone(), effect));
        publish_event(
            &connection.subscribers,
            AntigravityEvent {
                project_path: project,
                session_id: Some(session_id),
                method: kind.to_owned(),
                params: update,
            },
        );
        if let Some((project, effect)) = follow_up {
            self.dispatch(&project, effect);
        }
    }

    fn question_update(&self, project: &str, session_id: &str, update: &Value) {
        let Some(tool_id) = update["toolCallId"].as_str().filter(|id| !id.is_empty()) else {
            return;
        };
        match update["status"].as_str() {
            Some("pending") => questions::register_from_update(
                &self.questions,
                &self.connection,
                project,
                session_id,
                update,
            ),
            Some("completed" | "failed" | "cancelled" | "interrupted" | "error") => {
                self.questions
                    .dismiss(PROVIDER_NAME, project, session_id, tool_id);
            }
            _ => {}
        }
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
            let params = json!({ "sessionId": session_id });
            publish_event(
                subscribers,
                AntigravityEvent {
                    project_path: project.to_owned(),
                    session_id: Some(session_id),
                    method: "antigravity/turnYielded".into(),
                    params,
                },
            );
        }
        ProgressEffect::TurnCompleted {
            session_id,
            stop_reason,
            error,
        } => {
            let mut params = json!({ "sessionId": session_id, "stopReason": stop_reason });
            if let Some(error) = error {
                params["error"] = Value::String(error);
            } else if questions.has_pending(PROVIDER_NAME, project, &session_id) {
                params["awaitingQuestion"] = Value::Bool(true);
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

impl ReaderContext {
    fn server_request(&self, id: Value, method: &str, params: Value) {
        let writer = &self.connection.writer;
        let session_id = params["sessionId"].as_str();
        let project =
            session_id.and_then(|id| lock(&self.connection.session_projects).get(id).cloned());
        let Some(project) = project else {
            let _ = writer.send(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32602, "message": "Unknown Antigravity session" }
            }));
            return;
        };
        if method != "session/request_permission" {
            let _ = writer.send(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not supported: {method}") }
            }));
            return;
        }

        let request_id = id
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| id.to_string());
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
        let waiter = self.approvals.request(PermissionRequest {
            provider: PROVIDER_NAME.into(),
            project_path: project,
            session_id: session_id.map(str::to_owned),
            request_id,
            summary,
            description,
            provider_details: params.clone(),
        });
        let writer = writer.clone();
        thread::spawn(move || {
            let outcome = waiter
                .ok()
                .and_then(|w| w.decision(APPROVAL_TIMEOUT))
                .and_then(|decision| protocol::permission_option(&params, decision))
                .map(|option_id| json!({ "outcome": "selected", "optionId": option_id }))
                .unwrap_or_else(|| json!({ "outcome": "cancelled" }));
            let _ = writer.send(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "outcome": outcome }
            }));
        });
    }
}

pub(super) fn publish_event(subscribers: &EventSubscribers, event: AntigravityEvent) {
    let mut subscribers = lock(subscribers);
    if let Some(last) = subscribers.pop() {
        subscribers.retain(|subscriber| subscriber.send(event.clone()).is_ok());
        if last.send(event).is_ok() {
            subscribers.push(last);
        }
    }
}

impl AntigravityProvider {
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

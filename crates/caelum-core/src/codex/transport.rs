use std::{
    collections::{HashMap, VecDeque},
    io,
    path::Path,
    sync::{atomic::Ordering, mpsc, Mutex},
    thread,
};

use caelum_protocol::CodexEvent;
use serde_json::{json, Value};

use super::requests::{handle_server_request, request_question};
use super::{
    id_key, project_key, request_id_string, CodexConnection, CodexError, EventSubscribers, Project,
    ReaderContext, PROVIDER_NAME, REQUEST_TIMEOUT,
};

impl CodexConnection {
    pub(super) fn queue_turn(&self, thread_id: &str) {
        self.pending_turns
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push_back(thread_id.to_owned());
    }

    pub(super) fn complete_turn_start(&self, thread_id: &str, result: &Value) -> Option<String> {
        let turn_id = result
            .get("turn")
            .and_then(|turn| turn.get("id"))
            .and_then(Value::as_str);
        let mut pending = self.pending_turns.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(index) = pending
            .iter()
            .position(|pending_id| pending_id == thread_id)
        {
            pending.remove(index);
        }
        if let Some(turn_id) = turn_id {
            self.turn_threads
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(turn_id.to_owned(), thread_id.to_owned());
        }
        turn_id.map(str::to_owned)
    }

    pub(super) fn remove_pending_turn(&self, thread_id: &str) {
        let mut pending = self.pending_turns.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(index) = pending
            .iter()
            .position(|pending_id| pending_id == thread_id)
        {
            pending.remove(index);
        }
    }

    pub(super) fn remember_thread(&self, thread_id: &str) {
        self.thread_ids
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(thread_id.to_owned());
    }

    pub(super) fn owns_thread(&self, thread_id: &str) -> bool {
        self.thread_ids
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(thread_id)
    }

    pub(super) fn request(&self, method: &str, params: Value) -> Result<Value, CodexError> {
        self.request_timeout(method, params, REQUEST_TIMEOUT)
    }

    pub(super) fn request_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: std::time::Duration,
    ) -> Result<Value, CodexError> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(CodexError::ConnectionClosed);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let id_key = id.to_string();
        let (sender, receiver) = mpsc::channel();
        self.pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(
                id_key.clone(),
                super::PendingRequest {
                    reply: sender,
                    observe_thread: if method == "thread/resume"
                        || (method == "thread/turns/list" && params["cursor"].is_null())
                    {
                        params["threadId"].as_str().map(str::to_owned)
                    } else {
                        None
                    },
                },
            );
        if let Err(error) = write_message(
            &self.writer,
            &json!({ "method": method, "id": id, "params": params }),
        ) {
            self.pending
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&id_key);
            return Err(CodexError::Transport(error));
        }

        match receiver.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.pending
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&id_key);
                Err(CodexError::RequestTimedOut(method.to_owned()))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(CodexError::ConnectionClosed),
        }
    }

    fn receive_response(
        &self,
        project: &Project,
        subscribers: &EventSubscribers,
        key: &str,
        mut message: Value,
    ) {
        let Some(request) = self
            .pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(key)
        else {
            return;
        };
        let response = if let Some(error) = message.get("error") {
            Err(error["message"]
                .as_str()
                .unwrap_or("Codex app-server returned an RPC error")
                .to_owned())
        } else if let Some(result) = message.get_mut("result") {
            Ok(result.take())
        } else {
            Err("Codex app-server response contained neither result nor error".into())
        };
        if !project.is_remote() {
            if let (Some(id), Ok(result)) = (request.observe_thread, &response) {
                self.observe_thread(project, subscribers, &id, result);
            }
        }
        let _ = request.reply.send(response.map_err(CodexError::Rpc));
    }

    // A resume has no turn/started. Apply metadata and the newest history page in
    // wire order, before replayed requests, deltas or a completion can race them.
    fn observe_thread(
        &self,
        project: &Project,
        subscribers: &EventSubscribers,
        id: &str,
        result: &Value,
    ) {
        let thread = &result["thread"];
        if thread["id"] == id
            && thread["status"]["type"] == "active"
            && super::threads::in_checkout(thread, project)
        {
            publish_event(
                subscribers,
                codex_event(
                    project.path(),
                    "thread/status/changed",
                    json!({"threadId": id, "status": thread["status"]}),
                    None,
                ),
            );
        }
        let turn = &result["data"][0];
        if turn["status"] == "inProgress" && self.owns_thread(id) {
            if let Some(turn_id) = turn["id"].as_str() {
                self.turn_threads
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(turn_id.to_owned(), id.to_owned());
            }
        }
    }

    pub(super) fn interrupt_turn(&self, thread_id: &str) -> Result<(), CodexError> {
        let response = self.request(
            "thread/turns/list",
            json!({ "threadId": thread_id, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded" }),
        );
        let turn_id =
            match response {
                Ok(ref response) => {
                    let data = response["data"].as_array().ok_or_else(|| {
                        CodexError::Protocol("thread/turns/list has no data array".into())
                    })?;
                    match data.first() {
                        Some(turn) if turn["status"] == "inProgress" => {
                            Some(turn["id"].as_str().filter(|id| !id.is_empty()).ok_or_else(
                                || CodexError::Protocol("active Codex turn has no ID".into()),
                            )?)
                        }
                        _ => None,
                    }
                }
                Err(CodexError::Rpc(message))
                    if message == "list_turns is not supported yet"
                        || message.ends_with("unavailable before first user message") =>
                {
                    // Codex uses an empty turn ID to interrupt before it records the first turn.
                    Some("")
                }
                Err(error) => return Err(error),
            };
        if let Some(turn_id) = turn_id {
            match self.request(
                "turn/interrupt",
                json!({ "threadId": thread_id, "turnId": turn_id }),
            ) {
                Ok(_) => {}
                Err(CodexError::Rpc(message)) if message == "no active turn to interrupt" => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub(super) fn notify(&self, method: &str, params: Value) -> Result<(), CodexError> {
        write_message(&self.writer, &json!({ "method": method, "params": params }))
            .map_err(CodexError::Transport)
    }
}

pub(super) type Messages = Box<dyn Iterator<Item = io::Result<String>> + Send>;
pub(super) struct Writer {
    pub tx: tokio::sync::mpsc::Sender<super::websocket::Outgoing>,
    pub stop: tokio::sync::watch::Sender<bool>,
    pub live: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

pub(super) fn spawn_reader(reader: Messages, context: ReaderContext) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let ReaderContext {
            connection,
            subscribers,
            approvals,
            questions,
            project,
        } = context;
        let project_path = project.path().to_owned();
        let writer = &connection.writer;
        let alive = &connection.alive;
        let mut transport_error = None;
        for message in reader {
            if !alive.load(Ordering::Acquire) {
                break;
            }
            let line = match message {
                Ok(line) => line,
                Err(error) => {
                    let message = error.to_string();
                    publish_event(
                        &subscribers,
                        codex_event(
                            &project_path,
                            "codex/transportError",
                            json!({ "message": message }),
                            None,
                        ),
                    );
                    transport_error = Some(message);
                    break;
                }
            };

            let message: Value = match serde_json::from_str(line.trim_end()) {
                Ok(message) => message,
                Err(error) => {
                    publish_event(
                        &subscribers,
                        codex_event(
                            &project_path,
                            "codex/protocolError",
                            json!({ "message": error.to_string() }),
                            None,
                        ),
                    );
                    continue;
                }
            };

            // Codex broadcasts some lifecycle notifications to every socket,
            // even those that have not subscribed to the affected thread.
            if !project.is_remote() && message.get("method").is_some() {
                let params = &message["params"];
                if let Some(cwd) = params["thread"]["cwd"].as_str() {
                    if !project.matches(cwd) {
                        continue;
                    }
                } else if let Some(id) = params["threadId"]
                    .as_str()
                    .or(params["thread"]["id"].as_str())
                {
                    if !connection.owns_thread(id) {
                        continue;
                    }
                }
            }
            if let Some(id) = message.get("id") {
                if let Some(method) = message.get("method").and_then(Value::as_str) {
                    if method == "item/tool/requestUserInput" {
                        let result = request_question(
                            id,
                            &message["params"],
                            writer,
                            alive,
                            &questions,
                            &project_path,
                        );
                        if let Err(error) = result {
                            let _ = write_message(
                                writer,
                                &json!({ "id": id, "error": { "code": -32602, "message": error } }),
                            );
                        }
                    } else {
                        handle_server_request(
                            method,
                            id.clone(),
                            message.get("params").cloned().unwrap_or(Value::Null),
                            writer,
                            &approvals,
                            &project_path,
                        );
                    }
                    publish_event(
                        &subscribers,
                        codex_event(
                            &project_path,
                            method,
                            message.get("params").cloned().unwrap_or(Value::Null),
                            Some(id.clone()),
                        ),
                    );
                    continue;
                }
                connection.receive_response(&project, &subscribers, &id_key(id), message);
                continue;
            }

            if let Some(method) = message.get("method").and_then(Value::as_str) {
                let mut params = message.get("params").cloned().unwrap_or(Value::Null);
                if method == "serverRequest/resolved" {
                    if let Some(request_id) = params.get("requestId") {
                        if let Some(session_id) = params.get("threadId").and_then(Value::as_str) {
                            questions.dismiss(
                                PROVIDER_NAME,
                                &project_path.to_string_lossy(),
                                session_id,
                                &request_id.to_string(),
                            );
                        }
                        if let Ok(request_id) = request_id_string(request_id) {
                            let opaque_id = format!("{}:{request_id}", project_key(&project_path));
                            approvals.dismiss(
                                PROVIDER_NAME,
                                &project_path.to_string_lossy(),
                                &opaque_id,
                            );
                        }
                    }
                }
                associate_turn_event(
                    method,
                    &mut params,
                    &connection.pending_turns,
                    &connection.turn_threads,
                );
                if matches!(
                    method,
                    "turn/completed" | "thread/closed" | "thread/archived"
                ) {
                    if let Some(session_id) = params.get("threadId").and_then(Value::as_str) {
                        questions.clear(
                            PROVIDER_NAME,
                            &project_path.to_string_lossy(),
                            Some(session_id),
                        );
                    }
                }
                publish_event(
                    &subscribers,
                    codex_event(&project_path, method, params, None),
                );
            }
        }

        questions.clear(PROVIDER_NAME, &project_path.to_string_lossy(), None);
        if !project.is_remote() {
            approvals.dismiss_project(PROVIDER_NAME, &project_path.to_string_lossy());
        }
        let disconnected = alive.swap(false, Ordering::AcqRel);
        let pending =
            std::mem::take(&mut *connection.pending.lock().unwrap_or_else(|p| p.into_inner()));
        for request in pending.into_values() {
            let error = match &transport_error {
                Some(message) => CodexError::Transport(message.clone()),
                None => CodexError::ConnectionClosed,
            };
            let _ = request.reply.send(Err(error));
        }
        if disconnected || project.is_remote() {
            publish_event(
                &subscribers,
                codex_event(&project_path, "codex/processExited", Value::Null, None),
            );
        }
    })
}

fn associate_turn_event(
    method: &str,
    params: &mut Value,
    pending_turns: &Mutex<VecDeque<String>>,
    turn_threads: &Mutex<HashMap<String, String>>,
) {
    // A rejoining client gets item replay without the original turn/started.
    if method == "item/started" {
        if let (Some(turn), Some(thread)) = (params["turnId"].as_str(), params["threadId"].as_str())
        {
            turn_threads
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(turn.to_owned(), thread.to_owned());
        }
    }
    if !matches!(method, "turn/started" | "turn/completed") {
        return;
    }
    let Some(params) = params.as_object_mut() else {
        return;
    };
    let turn_id = params
        .get("turn")
        .and_then(|turn| turn.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let event_thread_id = params
        .get("threadId")
        .and_then(Value::as_str)
        .map(str::to_owned);

    let associated_thread_id = event_thread_id.or_else(|| {
        let turn_id = turn_id.as_deref()?;
        if let Some(thread_id) = turn_threads
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(turn_id)
            .cloned()
        {
            return Some(thread_id);
        }
        if method == "turn/started" {
            return pending_turns
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .pop_front();
        }
        None
    });

    if let (Some(turn_id), Some(thread_id)) = (turn_id.as_deref(), associated_thread_id.as_deref())
    {
        turn_threads
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(turn_id.to_owned(), thread_id.to_owned());
        params.insert("threadId".into(), Value::String(thread_id.to_owned()));
    }
    if method == "turn/completed" {
        if let Some(turn_id) = turn_id {
            turn_threads
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&turn_id);
        }
    }
}

fn codex_event(
    project_path: &Path,
    method: &str,
    params: Value,
    request_id: Option<Value>,
) -> CodexEvent {
    CodexEvent {
        project_path: project_path.to_string_lossy().into_owned(),
        method: method.to_owned(),
        params,
        request_id,
    }
}

pub(super) fn write_message(writer: &Writer, message: &Value) -> Result<(), String> {
    if !writer.live.load(Ordering::Acquire) || *writer.stop.borrow() {
        return Err("Codex WebSocket closed.".into());
    }
    let (delivered, response) = mpsc::channel();
    writer
        .tx
        .try_send((message.to_string(), delivered))
        .map_err(|_| "Codex WebSocket is busy or closed.")?;
    match response.recv_timeout(REQUEST_TIMEOUT) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => Err("Codex WebSocket write timed out.".into()),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err("Codex WebSocket closed before the write was confirmed.".into())
        }
    }
}

pub(super) fn publish_event(subscribers: &EventSubscribers, event: CodexEvent) {
    subscribers
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .retain(|subscriber| subscriber.send(event.clone()).is_ok());
}

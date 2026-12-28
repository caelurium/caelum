use std::{
    io,
    path::Path,
    sync::{atomic::Ordering, mpsc},
    thread,
};

use caelum_protocol::CodexEvent;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Utf8Bytes;

use super::requests::{handle_server_request, request_question};
use super::{
    project_key, request_id_string, CodexConnection, CodexError, EventSubscribers, Project,
    ReaderContext, PROVIDER_NAME, REQUEST_TIMEOUT,
};

impl CodexConnection {
    pub(super) fn queue_turn(&self, thread_id: &str) {
        self.pending_turns
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push_back(thread_id.to_owned());
    }

    pub(super) fn complete_turn_start(
        &self,
        thread_id: &str,
        result: Result<Value, CodexError>,
    ) -> Result<Option<String>, CodexError> {
        let mut pending = self.pending_turns.lock().unwrap_or_else(|p| p.into_inner());
        let queued = pending
            .iter()
            .position(|pending_id| pending_id == thread_id)
            .and_then(|index| pending.remove(index));
        let Some(Value::String(id)) = result?.pointer_mut("/turn/id").map(Value::take) else {
            return Ok(None);
        };
        self.turn_threads
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.clone(), queued.unwrap_or_else(|| thread_id.to_owned()));
        Ok(Some(id))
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
        let (sender, receiver) = mpsc::channel();
        self.pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(
                id.to_string(),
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
        let mut message = json!({ "method": method, "id": id });
        message["params"] = params;
        if let Err(error) = write_message(&self.writer, &message) {
            self.pending
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&id.to_string());
            return Err(CodexError::Transport(error));
        }

        match receiver.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.pending
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .remove(&id.to_string());
                Err(CodexError::RequestTimedOut(method.to_owned()))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(CodexError::ConnectionClosed),
        }
    }

    fn receive_response(
        &self,
        project: &Project,
        subscribers: &EventSubscribers,
        id: Value,
        mut message: Value,
    ) {
        let key = match id {
            Value::String(key) => key,
            _ => id.to_string(),
        };
        let Some(request) = self
            .pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&key)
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

pub(super) type Messages = tokio::sync::mpsc::Receiver<io::Result<Utf8Bytes>>;
pub(super) struct Writer {
    pub tx: tokio::sync::mpsc::Sender<super::websocket::Outgoing>,
    pub stop: tokio::sync::watch::Sender<bool>,
    pub live: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

pub(super) fn spawn_reader(reader: Messages, context: ReaderContext) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let error = context.read(reader);
        context.disconnected(error);
    })
}

impl ReaderContext {
    fn read(&self, mut reader: Messages) -> Option<String> {
        while let Some(message) = reader.blocking_recv() {
            if !self.connection.alive.load(Ordering::Acquire) {
                break;
            }
            let line = match message {
                Ok(line) => line,
                Err(error) => {
                    let message = error.to_string();
                    self.publish_error("codex/transportError", &message);
                    return Some(message);
                }
            };
            match serde_json::from_str(line.trim_end()) {
                Ok(message) => self.receive(message),
                Err(error) => self.publish_error("codex/protocolError", &error.to_string()),
            }
        }
        None
    }

    fn publish_error(&self, method: &str, message: &str) {
        publish_event(
            &self.subscribers,
            codex_event(
                self.project.path(),
                method,
                json!({ "message": message }),
                None,
            ),
        );
    }

    // Codex broadcasts some lifecycle notifications to every socket,
    // even those that have not subscribed to the affected thread.
    fn accepts(&self, params: &Value) -> bool {
        if self.project.is_remote() {
            return true;
        }
        if let Some(cwd) = params["thread"]["cwd"].as_str() {
            return self.project.matches(cwd);
        }
        params["threadId"]
            .as_str()
            .or_else(|| params["thread"]["id"].as_str())
            .is_none_or(|id| self.connection.owns_thread(id))
    }

    fn receive(&self, mut message: Value) {
        let method = message.get_mut("method").map(Value::take);
        if method.is_some() && !self.accepts(&message["params"]) {
            return;
        }
        let id = message.get_mut("id").map(Value::take);
        let Some(Value::String(method)) = method else {
            if let Some(id) = id {
                self.connection
                    .receive_response(&self.project, &self.subscribers, id, message);
            }
            return;
        };
        let mut params = message
            .get_mut("params")
            .map(Value::take)
            .unwrap_or_default();
        if let Some(id) = &id {
            self.server_request(&method, id, &params);
        } else {
            self.notification(&method, &mut params);
        }
        publish_event(
            &self.subscribers,
            codex_event(self.project.path(), method, params, id),
        );
    }

    fn server_request(&self, method: &str, id: &Value, params: &Value) {
        let writer = &self.connection.writer;
        if method == "item/tool/requestUserInput" {
            if let Err(error) = request_question(
                id,
                params,
                writer,
                &self.connection.alive,
                &self.questions,
                self.project.path(),
            ) {
                let _ = write_message(
                    writer,
                    &json!({ "id": id, "error": { "code": -32602, "message": error } }),
                );
            }
        } else {
            handle_server_request(
                method,
                id.clone(),
                params,
                writer,
                &self.approvals,
                self.project.path(),
            );
        }
    }

    fn notification(&self, method: &str, params: &mut Value) {
        let path = self.project.path();
        if method == "serverRequest/resolved" {
            if let Some(request_id) = params.get("requestId") {
                if let Some(session_id) = params["threadId"].as_str() {
                    self.questions.dismiss(
                        PROVIDER_NAME,
                        &path.to_string_lossy(),
                        session_id,
                        &request_id.to_string(),
                    );
                }
                if let Ok(request_id) = request_id_string(request_id) {
                    let opaque_id = format!("{}:{request_id}", project_key(path));
                    self.approvals
                        .dismiss(PROVIDER_NAME, &path.to_string_lossy(), &opaque_id);
                }
            }
        }
        self.connection.associate_turn_event(method, params);
        if matches!(
            method,
            "turn/completed" | "thread/closed" | "thread/archived"
        ) {
            if let Some(session_id) = params["threadId"].as_str() {
                self.questions
                    .clear(PROVIDER_NAME, &path.to_string_lossy(), Some(session_id));
            }
        }
    }

    fn disconnected(&self, transport_error: Option<String>) {
        let path = self.project.path();
        self.questions
            .clear(PROVIDER_NAME, &path.to_string_lossy(), None);
        if !self.project.is_remote() {
            self.approvals
                .dismiss_project(PROVIDER_NAME, &path.to_string_lossy());
        }
        let disconnected = self.connection.alive.swap(false, Ordering::AcqRel);
        let pending = std::mem::take(
            &mut *self
                .connection
                .pending
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
        );
        for request in pending.into_values() {
            let error = match &transport_error {
                Some(message) => CodexError::Transport(message.clone()),
                None => CodexError::ConnectionClosed,
            };
            let _ = request.reply.send(Err(error));
        }
        if disconnected || self.project.is_remote() {
            publish_event(
                &self.subscribers,
                codex_event(path, "codex/processExited", Value::Null, None),
            );
        }
    }
}

impl CodexConnection {
    fn associate_turn_event(&self, method: &str, params: &mut Value) {
        let turn = match method {
            // A rejoining client gets item replay without the original turn/started.
            "item/started" => &params["turnId"],
            "turn/started" | "turn/completed" => &params["turn"]["id"],
            _ => return,
        };
        let Some(turn) = turn.as_str() else { return };
        let mut threads = self.turn_threads.lock().unwrap_or_else(|p| p.into_inner());
        if method == "turn/completed" {
            let thread = threads.remove(turn);
            if !params["threadId"].is_string() {
                if let Some(thread) = thread {
                    params["threadId"] = Value::String(thread);
                }
            }
        } else if let Some(thread) = params["threadId"].as_str() {
            if threads.get(turn).map(String::as_str) != Some(thread) {
                threads.insert(turn.to_owned(), thread.to_owned());
            }
        } else if method == "turn/started" {
            if let Some(thread) = threads.get(turn) {
                params["threadId"] = Value::String(thread.clone());
                return;
            }
            // Turn admission takes the pending lock before the association lock.
            drop(threads);
            let pending = self
                .pending_turns
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .pop_front();
            if let Some(thread) = pending {
                self.turn_threads
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(turn.to_owned(), thread.clone());
                params["threadId"] = Value::String(thread);
            }
        }
    }
}

fn codex_event(
    project_path: &Path,
    method: impl Into<String>,
    params: Value,
    request_id: Option<Value>,
) -> CodexEvent {
    CodexEvent {
        project_path: project_path.to_string_lossy().into_owned(),
        method: method.into(),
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
    let mut subscribers = subscribers.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(last) = subscribers.pop() {
        subscribers.retain(|subscriber| subscriber.send(event.clone()).is_ok());
        if last.send(event).is_ok() {
            subscribers.push(last);
        }
    }
}

use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::RecvTimeoutError,
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use reqwest::{blocking::Client, Method, Url};
use serde_json::Value;

use super::{
    events::spawn_event_listener,
    find_opencode_executable,
    questions::sync_questions,
    reserve_local_port,
    transport::{api_url, capture_server_password, decode_json_response},
    OpenCodeError, OpenCodeProvider, OpenCodeServer, SERVER_START_TIMEOUT,
};
use crate::{
    processes::{ProcessId, ProcessRegistry},
    projects::Project,
};

pub(super) const SERVER_PASSWORD_ENV: &str = "OPENCODE_SERVER_PASSWORD";
const SERVER_POLL_INTERVAL: Duration = Duration::from_millis(100);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// One checkout's connection attempt. The provider map is never locked during I/O.
#[derive(Default)]
pub(super) struct ServerSlot {
    state: Mutex<ServerState>,
    ready: Condvar,
}

#[derive(Default)]
enum ServerState {
    #[default]
    Empty,
    Connecting(Arc<AtomicBool>),
    Ready(Arc<OpenCodeServer>),
    Closed,
}

impl ServerSlot {
    pub(super) fn connect(
        &self,
        processes: &ProcessRegistry,
        connect: impl FnOnce(Arc<AtomicBool>) -> Result<Arc<OpenCodeServer>, OpenCodeError>,
    ) -> Result<Arc<OpenCodeServer>, OpenCodeError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match &*state {
                ServerState::Ready(server) if server.alive.load(Ordering::Acquire) => {
                    return Ok(server.clone());
                }
                ServerState::Connecting(_) => {
                    state = self.ready.wait(state).unwrap_or_else(|e| e.into_inner());
                }
                ServerState::Closed => return Err(OpenCodeError::Closed),
                _ => break,
            }
        }
        let alive = Arc::new(AtomicBool::new(true));
        let previous = std::mem::replace(&mut *state, ServerState::Connecting(alive.clone()));
        drop(state);
        if let ServerState::Ready(server) = previous {
            server.close(processes);
        }
        let result = connect(alive);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*state, ServerState::Closed) {
            drop(state);
            if let Ok(server) = result {
                server.close(processes);
            }
            return Err(OpenCodeError::Closed);
        }
        *state = match &result {
            Ok(server) => ServerState::Ready(server.clone()),
            Err(_) => ServerState::Empty,
        };
        self.ready.notify_all();
        result
    }

    /// Remove the location-less event fallback without opening or waiting for a checkout.
    pub(super) fn forget_session_if_connected(&self, id: &str) {
        if let ServerState::Ready(server) = &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            server.forget_session(id);
        }
    }

    pub(super) fn current(&self) -> Option<Arc<OpenCodeServer>> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while matches!(*state, ServerState::Connecting(_)) {
            state = self.ready.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        match &*state {
            ServerState::Ready(server) if server.alive.load(Ordering::Acquire) => {
                Some(server.clone())
            }
            _ => None,
        }
    }

    pub(super) fn close(&self, processes: &ProcessRegistry) {
        if let Some(server) = self.retire() {
            server.close(processes);
        }
    }

    /// Invalidate synchronously; process cleanup can run after releasing the map.
    pub(super) fn retire(&self) -> Option<Arc<OpenCodeServer>> {
        let previous = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *state, ServerState::Closed)
        };
        let server = match previous {
            ServerState::Connecting(alive) => {
                alive.store(false, Ordering::Release);
                None
            }
            ServerState::Ready(server) => {
                server.alive.store(false, Ordering::Release);
                Some(server)
            }
            _ => None,
        };
        self.ready.notify_all();
        server
    }
}

impl OpenCodeProvider {
    /// Attachment never starts a private fallback. Recheck the registration
    /// even when discovery already opened the checkout's event stream.
    pub(super) fn shared_server(
        &self,
        project: &Project,
    ) -> Result<Arc<OpenCodeServer>, OpenCodeError> {
        if project.is_remote() {
            return self.server(project);
        }
        let mut registered = self
            .inner
            .service_file
            .as_deref()
            .and_then(discover_service)
            .ok_or_else(|| {
                OpenCodeError::Protocol(
                    "OpenCode’s shared service is offline. Start OpenCode and retry.".into(),
                )
            })?;
        let slot = self.server_slot(project)?;
        let server = slot.connect(&self.inner.processes, |alive| {
            Arc::get_mut(&mut registered)
                .expect("fresh registration")
                .alive = alive;
            self.listen(&registered, project)?;
            Ok(registered.clone())
        })?;
        if server.registered_pid != registered.registered_pid
            || server.base_url != registered.base_url
            || server.password != registered.password
        {
            return Err(OpenCodeError::Protocol("This checkout is connected to a different OpenCode service. Reopen it before attaching.".into()));
        }
        Ok(server)
    }

    pub(super) fn server(&self, project: &Project) -> Result<Arc<OpenCodeServer>, OpenCodeError> {
        let slot = self.server_slot(project)?;
        slot.connect(&self.inner.processes, |alive| self.connect(project, alive))
    }

    fn server_slot(&self, project: &Project) -> Result<Arc<ServerSlot>, OpenCodeError> {
        Ok(self
            .inner
            .lock_servers()
            .as_mut()
            .ok_or(OpenCodeError::Closed)?
            .entry(project.path().to_path_buf())
            .or_default()
            .clone())
    }

    fn connect(
        &self,
        project: &Project,
        alive: Arc<AtomicBool>,
    ) -> Result<Arc<OpenCodeServer>, OpenCodeError> {
        let _trace = crate::diagnostics::next("connection", "checkout", 0).map(|mark| mark.span());
        if !alive.load(Ordering::Acquire) {
            return Err(OpenCodeError::Closed);
        }
        if let Some(vm) = &self.inner.remote {
            let (port, password) = vm
                .opencode_endpoint()
                .map_err(OpenCodeError::RemoteService)?;
            let mut server =
                OpenCodeServer::new(None, format!("http://127.0.0.1:{port}"), Some(password))?;
            server.attachment = Some(vm.live.clone());
            server.alive = alive;
            let server = Arc::new(server);
            self.listen(&server, project)?;
            vm.opencode_used.store(true, Ordering::Release);
            return Ok(server);
        }
        if let Some(mut server) = self
            .inner
            .service_file
            .as_deref()
            .and_then(discover_service)
        {
            Arc::get_mut(&mut server)
                .expect("newly discovered server")
                .alive = alive;
            self.listen(&server, project)?;
            return Ok(server);
        }

        let server = self.start_local(project.path(), alive)?;
        self.listen(&server, project)?;
        Ok(server)
    }

    /// Session metadata lives in OpenCode's store even after a checkout is
    /// removed. Never start a listener or recreate the directory for this.
    pub(super) fn with_archive_server(
        &self,
        path: &Path,
        archive: impl FnOnce(&OpenCodeServer) -> Result<(), OpenCodeError>,
    ) -> Result<(), OpenCodeError> {
        let slot = self
            .inner
            .lock_servers()
            .as_ref()
            .ok_or(OpenCodeError::Closed)?
            .get(path)
            .cloned();
        if let Some(server) = slot.and_then(|s| s.current()).or_else(|| {
            self.inner
                .service_file
                .as_deref()
                .and_then(discover_service)
        }) {
            return archive(&server);
        }
        // An owned server needs a real cwd. Keep it isolated from other projects.
        let cwd = tempfile::tempdir().map_err(|e| OpenCodeError::Request(e.to_string()))?;
        let server = self.start_local(cwd.path(), Arc::new(AtomicBool::new(true)))?;
        let result = archive(&server);
        server.close(&self.inner.processes);
        result
    }

    fn start_local(
        &self,
        cwd: &Path,
        alive: Arc<AtomicBool>,
    ) -> Result<Arc<OpenCodeServer>, OpenCodeError> {
        let executable = match self.inner.executable.as_deref() {
            Some(path) if crate::executable::executable(path) => path.to_path_buf(),
            Some(path) => return Err(OpenCodeError::ExecutableNotFound(path.to_path_buf())),
            None => find_opencode_executable()?,
        };
        let port = reserve_local_port()?;
        let startup_deadline = Instant::now() + SERVER_START_TIMEOUT;
        let port_string = port.to_string();
        let configured_password = env::var(SERVER_PASSWORD_ENV)
            .ok()
            .filter(|password| !password.is_empty());
        let mut command = Command::new(&executable);
        command
            .env("PATH", crate::executable::path(&executable))
            .args(["serve", "--hostname", "127.0.0.1", "--port", &port_string])
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(if configured_password.is_some() {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|source| OpenCodeError::StartServer {
                executable: executable.clone(),
                source,
            })?;
        let password_receiver = child.stdout.take().map(capture_server_password);
        let process_id = self.inner.processes.register(child)?;
        let password = match configured_password {
            Some(password) => password,
            None => {
                let timeout = startup_deadline.saturating_duration_since(Instant::now());
                password_receiver
                    .ok_or(RecvTimeoutError::Disconnected)
                    .and_then(|receiver| receiver.recv_timeout(timeout))
                    .map_err(|error| {
                        let _ = self.inner.processes.terminate(process_id);
                        match error {
                            RecvTimeoutError::Timeout => OpenCodeError::ServerHandshakeTimeout,
                            RecvTimeoutError::Disconnected => OpenCodeError::ServerHandshakeFailed,
                        }
                    })?
            }
        };
        let mut server = OpenCodeServer::new(
            Some(process_id),
            format!("http://127.0.0.1:{port}"),
            Some(password),
        )
        .inspect_err(|_| {
            let _ = self.inner.processes.terminate(process_id);
        })?;
        server.alive = alive;
        let server = Arc::new(server);

        let query = [("directory", cwd.to_string_lossy().into_owned())];
        loop {
            if !server.alive.load(Ordering::Acquire) {
                server.close(&self.inner.processes);
                return Err(OpenCodeError::Closed);
            }
            let readiness = match server.request_json(Method::GET, "/api/session", &query, None) {
                Ok(response) if response.get("data").and_then(Value::as_array).is_some() => Ok(()),
                Ok(_) => Err(OpenCodeError::Protocol(
                    "session list response has no data array".to_owned(),
                )),
                Err(error) => Err(error),
            };
            match readiness {
                Ok(()) => break,
                Err(OpenCodeError::AuthenticationRequired) => {
                    let _ = self.inner.processes.terminate(process_id);
                    return Err(OpenCodeError::AuthenticationRequired);
                }
                Err(error) if Instant::now() >= startup_deadline => {
                    let _ = self.inner.processes.terminate(process_id);
                    return Err(OpenCodeError::ServerNotReady(error.to_string()));
                }
                Err(_) => thread::sleep(SERVER_POLL_INTERVAL),
            }
        }

        Ok(server)
    }

    fn listen(&self, server: &Arc<OpenCodeServer>, project: &Project) -> Result<(), OpenCodeError> {
        let result = if self.inner.lock_servers().is_none() || !server.alive.load(Ordering::Acquire)
        {
            Err(OpenCodeError::Closed)
        } else {
            spawn_event_listener(
                Arc::clone(server),
                project.path().to_path_buf(),
                self.inner.approvals.clone(),
                self.inner.questions.clone(),
                Arc::clone(&self.inner.subscribers),
            )
        };
        let result = result.and_then(|()| self.sync_input(server, project));
        if result.is_err() {
            server.close(&self.inner.processes);
        }
        result
    }

    fn sync_input(
        &self,
        server: &Arc<OpenCodeServer>,
        project: &Project,
    ) -> Result<(), OpenCodeError> {
        let forms = sync_questions(server, &self.inner.questions, project.path());
        if project.is_remote() {
            forms?;
            self.recover_permissions(server, project, None)?;
        }
        Ok(())
    }
}

impl OpenCodeServer {
    pub(super) fn new(
        process_id: Option<ProcessId>,
        base_url: String,
        password: Option<String>,
    ) -> Result<Self, OpenCodeError> {
        let builder = || {
            Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_secs(1))
                .redirect(reqwest::redirect::Policy::none())
        };
        Ok(Self {
            registered_pid: None,
            attachment: None,
            process_id,
            base_url,
            client: builder()
                .timeout(REQUEST_TIMEOUT)
                .build()
                .map_err(|error| OpenCodeError::Request(error.to_string()))?,
            event_client: builder()
                .build()
                .map_err(|error| OpenCodeError::Request(error.to_string()))?,
            password,
            alive: Arc::new(AtomicBool::new(true)),
            orchestrator_checked: AtomicBool::new(false),
            prices: Mutex::default(),
            session_ids: Mutex::new(HashSet::new()),
            pending_permission_ids: Mutex::new(HashSet::new()),
            permission_revision: Mutex::default(),
        })
    }

    pub(super) fn authenticate(
        &self,
        request: reqwest::blocking::RequestBuilder,
    ) -> reqwest::blocking::RequestBuilder {
        match &self.password {
            Some(password) => request.basic_auth("opencode", Some(password)),
            None => request,
        }
    }

    pub(super) fn close(&self, processes: &ProcessRegistry) {
        self.alive.store(false, Ordering::Release);
        if let Some(id) = self.process_id {
            let _ = processes.terminate(id);
        }
    }

    pub(super) fn request_json(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<Value, OpenCodeError> {
        if self.attachment.as_ref().is_some_and(|live| {
            !live.load(Ordering::Acquire) || !self.alive.load(Ordering::Acquire)
        }) {
            return Err(OpenCodeError::Closed);
        }
        let trace = crate::diagnostics::http(&method, path);
        let url = api_url(&self.base_url, path, query)?;
        let mut request = self.authenticate(self.client.request(method, url));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request
            .send()
            .map_err(|error| OpenCodeError::Request(error.to_string()))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .map_err(|error| OpenCodeError::Request(error.to_string()))?;
        let result = decode_json_response(status, &bytes);
        if let Some(trace) = trace {
            trace.finish(
                if result.is_ok() { "ok" } else { "error" },
                bytes.len() as u64,
            );
        }
        result
    }

    pub(super) fn remember_session(&self, session_id: &str) {
        self.session_ids
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(session_id.to_owned());
    }

    pub(super) fn forget_session(&self, session_id: &str) {
        self.session_ids
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(session_id);
    }

    pub(super) fn active_sessions(&self) -> Result<HashSet<String>, OpenCodeError> {
        let response = self.request_json(Method::GET, "/api/session/active", &[], None)?;
        let active = response
            .get("data")
            .and_then(Value::as_object)
            .ok_or_else(|| OpenCodeError::Protocol("active sessions has no data map".into()))?;
        Ok(active.keys().cloned().collect())
    }

    pub(super) fn owns_session(&self, session_id: &str) -> bool {
        self.session_ids
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(session_id)
    }
}

pub(super) fn service_file() -> Option<PathBuf> {
    env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .map(|state| state.join("opencode/service.json"))
}

pub(super) fn discover_service(file: &Path) -> Option<Arc<OpenCodeServer>> {
    let registration: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let url = Url::parse(registration.get("url")?.as_str()?).ok()?;
    let host = url.host_str()?;
    let local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !local || !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let mut server = OpenCodeServer::new(
        None,
        url.to_string(),
        registration
            .get("password")
            .and_then(Value::as_str)
            .map(str::to_owned),
    )
    .ok()?;
    let trace = crate::diagnostics::http(&Method::GET, "/api/info");
    let response = server
        .authenticate(
            server
                .client
                .get(api_url(&server.base_url, "/api/info", &[]).ok()?),
        )
        .timeout(Duration::from_secs(2))
        .send()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let info: Value = response.json().ok()?;
    if let Some(trace) = trace {
        trace.finish("ok", 0);
    }
    let version = info.get("version")?.as_str()?;
    if info.get("pid")?.as_u64()? != registration.get("pid")?.as_u64()?
        || !version.starts_with("2.")
        || registration
            .get("version")
            .and_then(Value::as_str)
            .is_some_and(|registered| registered != version)
    {
        return None;
    }
    server.registered_pid = info["pid"].as_u64();
    Some(Arc::new(server))
}

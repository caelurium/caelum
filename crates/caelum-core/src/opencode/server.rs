use std::{
    collections::HashSet,
    env, fs, io,
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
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
    transport::{api_url, decode_json_response},
    OpenCodeError, OpenCodeProvider, OpenCodeServer, SERVER_START_TIMEOUT,
};
use crate::projects::Project;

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
        *state = ServerState::Connecting(alive.clone());
        drop(state);
        let result = connect(alive);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*state, ServerState::Closed) {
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

    pub(super) fn close(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match std::mem::replace(&mut *state, ServerState::Closed) {
            ServerState::Connecting(alive) => alive.store(false, Ordering::Release),
            ServerState::Ready(server) => server.alive.store(false, Ordering::Release),
            _ => {}
        }
        self.ready.notify_all();
    }
}

impl OpenCodeProvider {
    /// Attachment is discovery-only. Recheck the registration even when
    /// discovery already opened the checkout's event stream.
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
        let server = slot.connect(|alive| {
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
        slot.connect(|alive| self.connect(project, alive))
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
                OpenCodeServer::new(format!("http://127.0.0.1:{port}"), Some(password))?;
            server.attachment = Some(vm.live.clone());
            server.alive = alive;
            let server = Arc::new(server);
            self.listen(&server, project)?;
            vm.opencode_used.store(true, Ordering::Release);
            return Ok(server);
        }
        let mut server = self.local_server()?;
        Arc::get_mut(&mut server)
            .expect("newly discovered server")
            .alive = alive;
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
        let server = match slot.and_then(|s| s.current()) {
            Some(server) => server,
            None => self.local_server()?,
        };
        archive(&server)
    }

    fn local_server(&self) -> Result<Arc<OpenCodeServer>, OpenCodeError> {
        let file = self.inner.service_file.as_deref().ok_or_else(|| {
            OpenCodeError::ServerNotReady("could not locate the OpenCode state directory".into())
        })?;
        if let Some(server) = discover_service(file) {
            return Ok(server);
        }
        let executable = match self.inner.executable.as_deref() {
            Some(path) if crate::executable::executable(path) => path.to_path_buf(),
            Some(path) => return Err(OpenCodeError::ExecutableNotFound(path.to_path_buf())),
            None => find_opencode_executable()?,
        };

        // OpenCode atomically replaces service.json, including stale registrations.
        // Lock a separate inode across checkouts and Caelum processes until the
        // service is healthy, never during checkout-specific initialization.
        let directory = file.parent().expect("service registration directory");
        let Some(lock) = startup_lock(directory).map_err(OpenCodeError::StartupLock)? else {
            // Wait for the winner's registration, not a turn to launch another
            // process if startup is slow or fails.
            return wait_for_service(file, None);
        };
        if self.inner.lock_servers().is_none() {
            return Err(OpenCodeError::Closed);
        }
        if let Some(server) = discover_service(file) {
            return Ok(server);
        }

        #[cfg(test)]
        let home = self
            .inner
            .test_home
            .as_ref()
            .ok_or(OpenCodeError::NotInstalled)?;
        let mut command = Command::new(&executable);
        #[cfg(test)]
        home.configure(&mut command);
        command
            .env("PATH", crate::executable::path(&executable))
            .args(["serve", "--service", "--hostname", "127.0.0.1"])
            .current_dir(directory)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|source| OpenCodeError::StartServer { executable, source })?;
        let result = wait_for_service(file, Some(&mut child));
        #[cfg(not(test))]
        {
            // A slow boot may outlive the readiness deadline. Keep retries from
            // launching more contenders while the child is still starting.
            let pending = result.is_err().then_some(lock);
            thread::spawn(move || {
                let _ = child.wait();
                drop(pending);
            });
        }
        #[cfg(test)]
        {
            home.track(child);
            drop(lock);
        }
        result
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
            server.alive.store(false, Ordering::Release);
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
    pub(super) fn new(base_url: String, password: Option<String>) -> Result<Self, OpenCodeError> {
        let builder = || {
            Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_secs(1))
                .redirect(reqwest::redirect::Policy::none())
        };
        Ok(Self {
            registered_pid: None,
            attachment: None,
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
            mcp_registered: Mutex::default(),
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

    pub(super) fn request_json(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<Value, OpenCodeError> {
        self.request_json_timeout(method, path, query, body, REQUEST_TIMEOUT)
    }

    pub(super) fn request_json_timeout(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<Value>,
        timeout: Duration,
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
            .timeout(timeout)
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

fn startup_lock(directory: &Path) -> io::Result<Option<fs::File>> {
    fs::create_dir_all(directory)?;
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(directory.join("caelum-start.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

fn wait_for_service(
    file: &Path,
    mut child: Option<&mut Child>,
) -> Result<Arc<OpenCodeServer>, OpenCodeError> {
    let deadline = Instant::now() + SERVER_START_TIMEOUT;
    loop {
        if let Some(server) = discover_service(file) {
            return Ok(server);
        }
        // A clean exit can mean another OpenCode client won the bind race.
        if let Some(child) = child.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) if !status.success() => {
                    return Err(OpenCodeError::ServerNotReady(format!(
                        "opencode serve --service exited with {status}"
                    )));
                }
                Err(error) => return Err(OpenCodeError::ServerNotReady(error.to_string())),
                _ => {}
            }
        }
        if Instant::now() >= deadline {
            return Err(OpenCodeError::ServerNotReady(
                "timed out waiting for a healthy registration. Check `opencode service status`."
                    .into(),
            ));
        }
        thread::sleep(SERVER_POLL_INTERVAL);
    }
}

pub(super) fn service_file() -> Option<PathBuf> {
    env::var_os("XDG_STATE_HOME")
        .filter(|path| !path.is_empty())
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

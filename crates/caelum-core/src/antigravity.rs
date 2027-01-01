use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, MutexGuard, Weak,
    },
    time::Duration,
};

use caelum_protocol::{
    AntigravityEvent, AntigravitySession, AntigravitySessionInfo, AntigravitySessionList,
    LineChanges, ProviderChoices, SessionDetails, SessionHistoryPage,
};
use serde_json::{json, Value};
use thiserror::Error;

mod catalogue;
mod metadata;
mod options;
mod process;
mod progress;
pub(crate) mod protocol;
mod questions;
#[cfg(all(test, unix))]
mod tests;
mod titles;
pub(crate) mod tools;
mod transport;
mod turn;

use crate::{
    application::Options as SessionOptionState,
    approvals::ApprovalBroker,
    json_lines::JsonLines,
    processes::{ProcessId, ProcessRegistry},
    projects::{Project, ProjectError},
    questions::QuestionBroker,
};

const PROVIDER_NAME: &str = "antigravity";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(5 * 60);

type PendingRequests = Arc<Mutex<HashMap<String, PendingCall>>>;
type EventSubscribers = Arc<Mutex<Vec<Sender<AntigravityEvent>>>>;
type ReplayBuffers = Arc<Mutex<HashMap<String, Sender<Value>>>>;
type SessionRoutes = Arc<Mutex<HashMap<String, SessionRoute>>>;

#[derive(Clone)]
struct SessionRoute {
    project: String,
    caelum_mcp: bool,
}

enum PendingCall {
    Reply {
        sender: Sender<Result<Value, String>>,
        route: transport::ReplyRoute,
    },
    Prompt {
        session_id: String,
        request: u64,
    },
}

/// Manages a single shared Antigravity ACP (`agy acp --stdio`) connection multiplexed across projects.
#[derive(Clone)]
pub struct AntigravityProvider {
    inner: Arc<ProviderInner>,
    pub(crate) mcp: crate::desktop::Mcp,
}

struct ProviderInner {
    executable: Option<PathBuf>,
    processes: Arc<ProcessRegistry>,
    approvals: ApprovalBroker,
    questions: QuestionBroker,
    connect_lock: Mutex<()>,
    connection: Mutex<Connection>,
    subscribers: EventSubscribers,
    metadata: Arc<Mutex<metadata::SessionMetadataStore>>,
}

enum Connection {
    Vacant,
    Starting(Arc<AcpConnection>),
    Connected(Arc<AcpConnection>),
    Closed,
}

impl Connection {
    fn connected(&self) -> Option<&AcpConnection> {
        match self {
            Self::Connected(connection) => Some(connection),
            Self::Vacant | Self::Starting(_) | Self::Closed => None,
        }
    }
}

impl Drop for ProviderInner {
    fn drop(&mut self) {
        if let Connection::Connected(connection) = &*lock(&self.connection) {
            connection.close(&self.processes);
        }
    }
}

#[derive(Default)]
struct Worker {
    loaded: bool,
    mode_config: Option<String>,
}

struct AcpConnection {
    process: process::Process,
    _launch_dir: tempfile::TempDir,
    writer: JsonLines,
    pending: PendingRequests,
    next_id: Arc<AtomicU64>,
    alive: Arc<AtomicBool>,
    workers: Mutex<HashMap<String, Arc<Mutex<Worker>>>>,
    progress: Arc<Mutex<progress::SessionProgressTracker>>,
    replays: ReplayBuffers,
    choices: Mutex<HashMap<PathBuf, ProviderChoices>>,
    tier: Arc<Mutex<Option<Value>>>,
    commands: Arc<catalogue::Commands>,
    session_titles: Arc<Mutex<HashMap<String, String>>>,
    session_routes: SessionRoutes,
    session_changes: Mutex<HashMap<String, LineChanges>>,
    transcripts: Arc<Mutex<titles::TranscriptStore>>,
}

impl AcpConnection {
    // History and prompt admission run on different queues. Serialize each
    // session's load/configure/send sequence, not the lifetime of its turn.
    fn worker(&self, id: &str) -> Arc<Mutex<Worker>> {
        lock(&self.workers).entry(id.into()).or_default().clone()
    }

    /// Record the injection made by this exact new/load request. A listed
    /// session or another worker on the same ACP transport conveys no trust.
    fn open_session(
        &self,
        cwd: &str,
        session: Option<&str>,
        mcp: Option<(&str, &str)>,
    ) -> Result<Value, AntigravityError> {
        let servers = match mcp {
            Some((command, state)) => json!([{
                "name": "caelum", "command": command, "args": ["mcp"],
                "env": [{"name": "CAELUM_STATE", "value": state}]
            }]),
            None => json!([]),
        };
        let mut params = json!({ "cwd": cwd, "mcpServers": servers });
        let route = SessionRoute {
            project: cwd.into(),
            caelum_mcp: mcp.is_some(),
        };
        if let Some(id) = session {
            params["sessionId"] = id.into();
            // A failed load must not inherit the previous worker's permissions.
            lock(&self.session_routes).insert(
                id.into(),
                SessionRoute {
                    project: cwd.into(),
                    caelum_mcp: false,
                },
            );
            self.request_routed(
                "session/load",
                params,
                transport::ReplyRoute::Load(id.into(), route),
            )
        } else {
            self.request_routed("session/new", params, transport::ReplyRoute::New(route))
        }
    }
}

struct ReaderContext {
    processes: Weak<ProcessRegistry>,
    process: process::Process,
    pending: PendingRequests,
    writer: JsonLines,
    next_id: Arc<AtomicU64>,
    alive: Arc<AtomicBool>,
    subscribers: EventSubscribers,
    approvals: ApprovalBroker,
    questions: QuestionBroker,
    default_project: PathBuf,
    progress: Arc<Mutex<progress::SessionProgressTracker>>,
    replays: ReplayBuffers,
    commands: Arc<catalogue::Commands>,
    metadata: Arc<Mutex<metadata::SessionMetadataStore>>,
    session_titles: Arc<Mutex<HashMap<String, String>>>,
    session_routes: SessionRoutes,
    transcripts: Arc<Mutex<titles::TranscriptStore>>,
}

impl AntigravityProvider {
    pub fn new(
        processes: Arc<ProcessRegistry>,
        approvals: ApprovalBroker,
        questions: QuestionBroker,
    ) -> Self {
        Self::with_executable(None, processes, approvals, questions)
    }

    pub fn with_executable(
        executable: Option<PathBuf>,
        processes: Arc<ProcessRegistry>,
        approvals: ApprovalBroker,
        questions: QuestionBroker,
    ) -> Self {
        Self {
            mcp: Default::default(),
            inner: Arc::new(ProviderInner {
                executable,
                processes,
                approvals,
                questions,
                connect_lock: Mutex::new(()),
                connection: Mutex::new(Connection::Vacant),
                subscribers: Arc::new(Mutex::new(Vec::new())),
                metadata: Arc::default(),
            }),
        }
    }

    pub(crate) fn open_metadata(&self, path: PathBuf) -> Result<(), String> {
        lock(&self.inner.metadata).open(path)
    }

    pub fn subscribe(&self) -> Receiver<AntigravityEvent> {
        let (sender, receiver) = mpsc::channel();
        lock(&self.inner.subscribers).push(sender);
        receiver
    }

    pub fn shutdown(&self) {
        let previous = std::mem::replace(&mut *lock(&self.inner.connection), Connection::Closed);
        if let Connection::Connected(connection) | Connection::Starting(connection) = previous {
            connection.close(&self.inner.processes);
            for project in lock(&connection.session_routes)
                .values()
                .map(|route| &route.project)
                .collect::<HashSet<_>>()
            {
                self.inner.questions.clear(PROVIDER_NAME, project, None);
                self.inner.approvals.dismiss_project(PROVIDER_NAME, project);
            }
        }
    }

    pub fn list_sessions(
        &self,
        project_path: impl AsRef<Path>,
    ) -> Result<AntigravitySessionList, AntigravityError> {
        self.list_sessions_filtered(project_path, false)
    }

    pub fn list_archived_sessions(
        &self,
        project_path: impl AsRef<Path>,
    ) -> Result<AntigravitySessionList, AntigravityError> {
        self.list_sessions_filtered(project_path, true)
    }

    fn list_sessions_filtered(
        &self,
        project_path: impl AsRef<Path>,
        archived: bool,
    ) -> Result<AntigravitySessionList, AntigravityError> {
        let project = Project::open(project_path)?;
        let connection = self.connection(&project)?;
        let cwd = project.path().to_string_lossy().into_owned();
        let result = connection.request("session/list", json!({ "cwd": cwd }))?;
        let working = lock(&connection.progress).working_sessions();
        let metadata = lock(&self.inner.metadata);
        let mut titles_cache = lock(&connection.session_titles);
        let mut routes = lock(&connection.session_routes);
        let sessions = protocol::parse_session_list(&result, project.path(), &working, &metadata)
            .into_iter()
            .filter(|s| {
                !metadata.is_deleted(project.path(), &s.id)
                    && metadata.is_archived(project.path(), &s.id) == archived
            })
            .map(|mut s| {
                routes.entry(s.id.clone()).or_insert_with(|| SessionRoute {
                    project: cwd.clone(),
                    caelum_mcp: false,
                });
                if !s.title.is_empty() {
                    titles_cache.insert(s.id.clone(), s.title.clone());
                }
                if let Some(title) = metadata.title(project.path(), &s.id) {
                    s.title = title;
                }
                s
            })
            .collect();
        Ok(AntigravitySessionList {
            project: project.info(),
            sessions,
        })
    }

    pub fn usage_limits(&self, project_path: impl AsRef<Path>) -> Result<Value, AntigravityError> {
        let mut usage = self.print_data(&Project::open(project_path)?, "/usage")?;
        let tier = lock(&self.inner.connection)
            .connected()
            .and_then(|conn| lock(&conn.tier).clone());
        if let Some(obj) = usage.as_object_mut() {
            obj.insert("provider".into(), Value::String(PROVIDER_NAME.into()));
            if let Some(tier) = tier {
                obj.insert("tier".into(), tier);
            }
        }
        Ok(usage)
    }

    pub fn start_session_with_options(
        &self,
        project_path: impl AsRef<Path>,
        model: Option<&str>,
        effort: Option<&str>,
        agent: Option<&str>,
    ) -> Result<AntigravitySessionInfo, AntigravityError> {
        let project = Project::open(project_path)?;
        let connection = self.connection(&project)?;
        let cwd = project.path().to_string_lossy().into_owned();
        let result = connection.open_session(&cwd, None, self.mcp.launch(&project))?;
        let session_id = result["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                AntigravityError::Protocol("Antigravity did not return a session ID".into())
            })?
            .to_owned();
        connection.cache_choices(project.path(), &result);
        let mut opts = protocol::parse_current_options(&result);
        let worker = connection.worker(&session_id);
        let mut worker = lock(&worker);
        worker.configure(&result);
        if let Err(error) = worker
            .apply_options(&connection, &session_id, &mut opts, (model, effort, agent))
            .and_then(|()| {
                lock(&self.inner.metadata).set_options(project.path(), &session_id, &opts)
            })
        {
            connection.close_session(&session_id);
            return Err(error);
        }
        worker.loaded = true;
        Ok(AntigravitySessionInfo {
            project: project.info(),
            session: AntigravitySession {
                id: session_id,
                title: String::new(),
                updated_at: None,
                is_working: false,
                model: opts.model,
                effort: opts.effort,
                agent: opts.agent,
            },
        })
    }

    pub fn resume_session(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
    ) -> Result<(AntigravitySessionInfo, SessionHistoryPage), AntigravityError> {
        let project = Project::open(project_path)?;
        if lock(&self.inner.metadata).is_deleted(project.path(), session_id) {
            return Err(AntigravityError::Protocol(
                "Antigravity session was deleted".into(),
            ));
        }
        let connection = self.connection(&project)?;
        let worker = connection.worker(session_id);
        let mut worker = lock(&worker);
        let (opts, replayed) = self.load_session(&connection, &mut worker, &project, session_id)?;
        let mut page =
            protocol::history_from_updates(&replayed, session_id, &opts, Some(project.path()));
        // A replay is history, not evidence that a worker survived EOF.
        let is_working = lock(&connection.progress).is_working(session_id);
        page.is_working = Some(is_working);
        let project_str = project.path().to_string_lossy().into_owned();
        for item in &mut page.data {
            if !is_working
                && item["type"] == "tool"
                && item["name"] != "ask_question"
                && progress::is_active_tool_status(item["status"].as_str())
            {
                item["status"] = json!("interrupted");
            }
            if item["type"] == "tool"
                && item["name"] == "ask_question"
                && item["status"] == "pending"
            {
                if let Some(raw) = item.pointer("/metadata/acp") {
                    questions::register_from_update(
                        &self.inner.questions,
                        questions::QuestionReplyContext {
                            project_path: project_str.clone(),
                            session_id: session_id.to_owned(),
                            writer: connection.writer.clone(),
                            pending: connection.pending.clone(),
                            next_id: connection.next_id.clone(),
                            alive: connection.alive.clone(),
                            progress: connection.progress.clone(),
                            subscribers: self.inner.subscribers.clone(),
                        },
                        raw,
                    );
                }
            }
        }
        if let Some(changes) = tools::session_line_changes(&page.data) {
            lock(&connection.session_changes).insert(session_id.to_owned(), changes);
        } else {
            lock(&connection.session_changes).remove(session_id);
        }
        lock(&connection.transcripts).record_history(session_id, &page.data);
        let title = lock(&self.inner.metadata)
            .title(project.path(), session_id)
            .or_else(|| lock(&connection.session_titles).get(session_id).cloned())
            .or_else(|| {
                page.data
                    .iter()
                    .find(|item| item["type"] == "user")
                    .and_then(|item| item["text"].as_str())
                    .map(|text| {
                        text.lines()
                            .next()
                            .unwrap_or(text)
                            .chars()
                            .take(60)
                            .collect()
                    })
            })
            .unwrap_or_default();
        Ok((
            AntigravitySessionInfo {
                project: project.info(),
                session: AntigravitySession {
                    id: session_id.to_owned(),
                    title,
                    updated_at: None,
                    is_working,
                    model: opts.model,
                    effort: opts.effort,
                    agent: opts.agent,
                },
            },
            page,
        ))
    }

    pub fn session_history(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
    ) -> Result<SessionHistoryPage, AntigravityError> {
        let (_, page) = self.resume_session(project_path, session_id)?;
        Ok(page)
    }

    pub fn session_details(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
    ) -> Result<SessionDetails, AntigravityError> {
        let _project = Project::open(project_path)?;
        let changes = lock(&self.inner.connection)
            .connected()
            .and_then(|conn| lock(&conn.session_changes).get(session_id).cloned());
        Ok(SessionDetails {
            branch: None,
            branches: Vec::new(),
            branch_is_current: true,
            changes,
        })
    }

    pub fn set_session_archived(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
        archived: bool,
    ) -> Result<(), AntigravityError> {
        if session_id.trim().is_empty() {
            return Err(AntigravityError::Protocol(
                "Antigravity session ID cannot be empty".into(),
            ));
        }
        let project = Project::open(project_path)?;
        let connection = self.connection(&project)?;
        self.verify_session_owned(&connection, &project, session_id)?;
        if archived && lock(&connection.progress).is_working(session_id) {
            return Err(AntigravityError::Protocol(
                "stop the running turn before archiving this session".into(),
            ));
        }
        lock(&self.inner.metadata).set_archived(project.path(), session_id, archived)
    }

    pub fn delete_session(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
    ) -> Result<(), AntigravityError> {
        if session_id.trim().is_empty() {
            return Err(AntigravityError::Protocol(
                "Antigravity session ID cannot be empty".into(),
            ));
        }
        let project = Project::open(project_path)?;
        let connection = self.connection(&project)?;
        self.verify_session_owned(&connection, &project, session_id)?;
        if lock(&connection.progress).is_working(session_id) {
            return Err(AntigravityError::Protocol(
                "stop the running turn before deleting this session".into(),
            ));
        }
        if !lock(&self.inner.metadata).is_archived(project.path(), session_id) {
            return Err(AntigravityError::Protocol(
                "only archived Antigravity sessions can be deleted".into(),
            ));
        }
        connection.close_session(session_id);
        lock(&connection.session_titles).remove(session_id);
        lock(&connection.session_changes).remove(session_id);
        lock(&connection.transcripts).remove(session_id);
        self.inner.questions.clear(
            PROVIDER_NAME,
            &project.path().to_string_lossy(),
            Some(session_id),
        );
        lock(&self.inner.metadata).mark_deleted(project.path(), session_id)
    }

    fn verify_session_owned(
        &self,
        connection: &AcpConnection,
        project: &Project,
        session_id: &str,
    ) -> Result<(), AntigravityError> {
        if lock(&self.inner.metadata).is_deleted(project.path(), session_id) {
            return Err(AntigravityError::Protocol(
                "Antigravity session does not exist in this project".into(),
            ));
        }
        if let Some(route) = lock(&connection.session_routes).get(session_id) {
            if Path::new(&route.project) == project.path() {
                return Ok(());
            }
            return Err(AntigravityError::Protocol(
                "Antigravity session does not belong to this project".into(),
            ));
        }
        let cwd = project.path().to_string_lossy().into_owned();
        let result = connection.request("session/list", json!({ "cwd": cwd }))?;
        let exists = result["sessions"].as_array().is_some_and(|items| {
            items.iter().any(|item| {
                item["sessionId"].as_str().map(str::trim) == Some(session_id)
                    && item["cwd"].as_str().is_none_or(|c| {
                        Path::new(c) == project.path()
                            || c == project.path().to_string_lossy().as_ref()
                    })
            })
        });
        if exists {
            Ok(())
        } else {
            Err(AntigravityError::Protocol(
                "Antigravity session does not belong to this project".into(),
            ))
        }
    }

    pub(crate) fn send_project_prompt(
        &self,
        project_path: impl AsRef<Path>,
        session_id: &str,
        prompt: &str,
        (model, effort, agent): (Option<&str>, Option<&str>, Option<&str>),
        context: Option<&str>,
    ) -> Result<(), AntigravityError> {
        let project = Project::open(project_path)?;
        let connection = self.connection(&project)?;
        let worker = connection.worker(session_id);
        let mut worker = lock(&worker);
        let mut opts = if worker.loaded {
            self.verify_session_owned(&connection, &project, session_id)?;
            if lock(&connection.progress).is_working(session_id) {
                return Err(AntigravityError::Protocol(
                    "An Antigravity turn is already running".into(),
                ));
            }
            lock(&self.inner.metadata).options(project.path(), session_id)
        } else {
            self.load_session(&connection, &mut worker, &project, session_id)?
                .0
        };
        worker.apply_options(&connection, session_id, &mut opts, (model, effort, agent))?;
        lock(&self.inner.metadata).set_options(project.path(), session_id, &opts)?;

        let mut blocks = protocol::prompt_blocks(prompt);
        if let Some(context) = context {
            blocks.push(json!({"type":"text","text":context}));
        }
        lock(&connection.transcripts).record_user_prompt(session_id, prompt);
        self.inner.questions.clear(
            PROVIDER_NAME,
            &project.path().to_string_lossy(),
            Some(session_id),
        );
        let request = connection.next_id.fetch_add(1, Ordering::Relaxed);
        let mut progress = lock(&connection.progress);
        progress.on_prompt_started(session_id, request);
        transport::publish_event(
            &self.inner.subscribers,
            AntigravityEvent {
                project_path: project.path().to_string_lossy().into_owned(),
                session_id: Some(session_id.to_owned()),
                method: "antigravity/turnStarted".into(),
                params: json!({ "sessionId": session_id, "turnId":uuid::Uuid::new_v4().to_string(), "_created":crate::application::presentation::now() }),
            },
        );
        drop(progress);
        if let Err(error) = connection.send_prompt(
            request,
            session_id,
            json!({
                "sessionId": session_id,
                "prompt": blocks,
            }),
        ) {
            lock(&connection.progress).on_prompt_send_failed(session_id, request);
            return Err(error);
        }
        Ok(())
    }

    fn load_session(
        &self,
        connection: &AcpConnection,
        worker: &mut Worker,
        project: &Project,
        session_id: &str,
    ) -> Result<(SessionOptionState, Vec<Value>), AntigravityError> {
        let project_path = project.path();
        let cwd = project_path.to_string_lossy().into_owned();
        if lock(&connection.progress).is_working(session_id)
            || self
                .inner
                .questions
                .has_pending(PROVIDER_NAME, &cwd, session_id)
        {
            return Err(AntigravityError::Protocol(
                "Cannot reload a running Antigravity turn".into(),
            ));
        }
        self.verify_session_owned(connection, project, session_id)?;
        let saved = lock(&self.inner.metadata).options(project_path, session_id);
        let (tx, replay) = mpsc::channel();
        lock(&connection.replays).insert(session_id.to_owned(), tx);
        let result = connection.open_session(&cwd, Some(session_id), self.mcp.launch(project));
        // The reader closes the replay on the response line. Also clean up
        // here for transport errors and timeouts that never get a response.
        lock(&connection.replays).remove(session_id);
        let result = result?;
        let replayed: Vec<_> = replay.into_iter().collect();
        let choices = connection.cache_choices(project_path, &result);
        let mut opts = protocol::parse_current_options(&result);
        worker.configure(&result);
        if !worker.loaded {
            worker.restore_options(connection, session_id, &mut opts, &saved, &choices)?;
        }
        lock(&self.inner.metadata).set_options(project_path, session_id, &opts)?;
        worker.loaded = true;
        Ok((opts, replayed))
    }
}

fn cache_tier(connection: &AcpConnection, result: &Value) {
    if let Some(tier) = result
        .pointer("/_meta/antigravity/tier")
        .filter(|value| value.is_object())
    {
        *lock(&connection.tier) = Some(tier.clone());
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Error)]
pub enum AntigravityError {
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("{0}")]
    Launch(String),
    #[error("Antigravity ACP transport error: {0}")]
    Transport(String),
    #[error("Antigravity ACP protocol error: {0}")]
    Protocol(String),
    #[error("Antigravity ACP RPC error: {0}")]
    Rpc(String),
    #[error("Antigravity ACP request `{0}` timed out")]
    RequestTimedOut(String),
    #[error("Antigravity ACP connection closed")]
    ConnectionClosed,
}

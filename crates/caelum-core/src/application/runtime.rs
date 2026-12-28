use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread::JoinHandle,
};

use crate::{
    antigravity::AntigravityProvider, approvals::ApprovalBroker, codex::CodexProvider,
    opencode::OpenCodeProvider, processes::ProcessRegistry, questions::QuestionBroker,
};

use super::{Options, Provider, SessionKey, Summary};

mod antigravity;
#[path = "checkout_watch.rs"]
mod checkout_watch;
mod conversation;
mod dispatch;
mod forward;
mod handoff;
mod messages;
mod native;
mod opencode;
mod sessions;
mod worker;

pub use messages::{Command, Event, OpenCodeMove, Reply, Steering};

/// Shared by desktop adapters; constructing this does not start a provider.
#[derive(Clone)]
pub struct ProviderRuntime {
    side_output: crate::side_questions::Output,
    pub(super) usage: crate::telemetry::Store,
    pub(super) vm: Option<Arc<crate::remote::native::Access>>,
    pub codex: CodexProvider,
    pub opencode: OpenCodeProvider,
    pub antigravity: AntigravityProvider,
    pub approvals: ApprovalBroker,
    pub questions: QuestionBroker,
    pub processes: Arc<ProcessRegistry>,
    remote: Arc<crate::remote::Backend>,
    pub worktrees: crate::worktrees::WorktreeClient,
    pub branches: crate::session_branches::SessionBranches,
    pub(super) review_cache: Arc<Mutex<Option<crate::github::cache::Cache>>>,
    pub(super) updates: crate::updates::Backend,
    pub(super) runner: crate::runner::Backend,
}

impl Default for ProviderRuntime {
    fn default() -> Self {
        let processes = Arc::new(ProcessRegistry::default());
        let approvals = ApprovalBroker::default();
        let questions = QuestionBroker::default();
        Self {
            side_output: Default::default(),
            usage: Default::default(),
            vm: None,
            codex: CodexProvider::new(processes.clone(), approvals.clone(), questions.clone()),
            opencode: OpenCodeProvider::new(approvals.clone(), questions.clone()),
            antigravity: AntigravityProvider::new(
                processes.clone(),
                approvals.clone(),
                questions.clone(),
            ),
            runner: crate::runner::Backend::new(processes.clone()),
            processes,
            remote: Arc::default(),
            approvals,
            questions,
            worktrees: crate::worktrees::WorktreeClient::new(
                std::env::var_os("HOME").unwrap_or_default().into(),
            ),
            branches: crate::session_branches::SessionBranches::new(None),
            review_cache: Arc::default(),
            updates: Default::default(),
        }
    }
}

impl ProviderRuntime {
    /// Persist Git attribution and review metadata beside the workspace that owns the reads.
    pub(crate) fn open_metadata(&self, path: &std::path::Path) -> Result<(), String> {
        *self.review_cache.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(crate::github::cache::Cache::for_store(path));
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            let db = crate::database::WorkspaceDatabase::open(parent.join("branches.sqlite3"))
                .map_err(|e| e.to_string())?;
            self.branches.reset(db)?;
            self.usage.open(path);
            self.antigravity
                .open_metadata(parent.join("antigravity-sessions.json"))?;
        }
        Ok(())
    }

    pub fn installed_providers(&self) -> Vec<Provider> {
        Provider::ALL
            .into_iter()
            .filter(|provider| match provider {
                Provider::Codex => self.codex.is_installed(),
                Provider::OpenCode => self.opencode.is_installed(),
                Provider::Antigravity => self.antigravity.is_installed(),
            })
            .collect()
    }

    pub fn shutdown(&self) {
        if let Some(vm) = &self.vm {
            vm.live.store(false, Ordering::Release);
        }
        self.remote.shutdown();
        self.updates.shutdown();
        self.runner.shutdown();
        self.opencode.shutdown();
        // Disconnect before broker teardown can deny a detached turn's approvals.
        self.codex.shutdown();
        self.antigravity.shutdown();
        self.approvals.shutdown();
        self.processes.shutdown();
    }
}

type Execute = Arc<dyn Fn(&mut Command) -> Result<Reply, String> + Send + Sync>;
type Wake = Arc<dyn Fn() + Send + Sync>;

const INBOX_CAPACITY: usize = 1024;
const DRAIN_LIMIT: usize = 256;

/// Background I/O with a bounded UI inbox. The UI drains a batch once per frame;
/// event arrival wakes it, so idle windows need no polling timer.
pub struct Runtime {
    usage: crate::telemetry::Store,
    checkout_watch: Option<tokio::sync::watch::Sender<Vec<String>>>,
    providers: Option<Arc<ProviderRuntime>>,
    mailboxes: worker::Mailboxes,
    running: Option<(Receiver<Event>, worker::Workers)>,
    sender: SyncSender<Event>,
    wake: Wake,
    closed: Arc<AtomicBool>,
    forwarders: Vec<JoinHandle<()>>,
}

impl Runtime {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::with_providers(ProviderRuntime::default(), wake)
    }

    pub fn with_providers(
        providers: ProviderRuntime,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let providers = Arc::new(providers);
        let backend = providers.clone();
        let mut runtime = Self::start(
            Arc::new(move |command| backend.execute(command)),
            Arc::new(wake),
            providers.usage.clone(),
        );
        runtime.subscribe(&providers);
        runtime.providers = Some(providers);
        runtime
    }

    #[cfg(test)]
    pub(super) fn with_executor(execute: Execute, wake: Wake) -> Self {
        Self::start(execute, wake, Default::default())
    }

    fn start(execute: Execute, wake: Wake, usage: crate::telemetry::Store) -> Self {
        let (sender, inbox) = mpsc::sync_channel(INBOX_CAPACITY);
        let closed = Arc::new(AtomicBool::new(false));
        let (mailboxes, workers) =
            worker::Workers::start(execute, sender.clone(), wake.clone(), closed.clone());
        Self {
            checkout_watch: None,
            usage,
            providers: None,
            mailboxes,
            running: Some((inbox, workers)),
            sender,
            wake,
            closed,
            forwarders: Vec::new(),
        }
    }

    pub fn submit(&mut self, id: u64, mut command: Command) -> Result<(), String> {
        if let Command::RecordUsage(row) = command {
            self.usage.record(row);
            return Ok(());
        }
        if crate::remote::native::Binding::owner(&mut command)
            .and_then(|p| crate::remote::native::checkout_id(p))
            .is_some()
        {
            return Err("A VM checkout action requires its SSH connection.".into());
        }
        crate::diagnostics::command("submitted", id, &command);
        self.mailboxes.try_send(id, command).inspect_err(|_| {
            if let Some(mark) = crate::diagnostics::mark("request", "rejected", id, 0) {
                mark.record("rejected", 0);
            }
        })
    }

    pub fn session_spend(&self, key: SessionKey) -> Receiver<crate::telemetry::SessionSpend> {
        self.usage.session_spend(key, self.wake.clone())
    }

    pub fn watch_checkouts(&mut self, mut projects: Vec<String>) {
        let Some(watch) = &self.checkout_watch else {
            return;
        };
        projects.sort_unstable();
        projects.dedup();
        if *watch.borrow() != projects {
            watch.send_replace(projects);
        }
    }

    pub fn drain(&self) -> Vec<Event> {
        let events: Vec<_> = self
            .running
            .iter()
            .flat_map(|(inbox, _)| inbox.try_iter())
            .take(DRAIN_LIMIT)
            .collect();
        if events.len() == DRAIN_LIMIT {
            (self.wake)();
        }
        events
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        self.checkout_watch.take();
        let Some((inbox, workers)) = self.running.take() else {
            return;
        };
        drop(inbox); // Release any producers waiting on a full inbox.
        let workers = workers.stop();
        if let Some(providers) = &self.providers {
            providers.shutdown();
        }
        for worker in self.forwarders.drain(..).chain([workers]) {
            let _ = worker.join();
        }
    }
}

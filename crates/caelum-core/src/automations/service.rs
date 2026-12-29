//! Synchronous facade and shared view state for the automation actor.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex, RwLock,
    },
    thread,
};

use super::{
    engine::{self, Backend, Command, Config, Engine, Inbound},
    model::{project_key, AutomationSpec, AutomationView, RunView},
    retention::{CheckoutActivity, CheckoutStorage, Guard, Request},
    store,
};

pub(crate) type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProjectViews {
    pub definitions: BTreeMap<String, Vec<AutomationView>>,
    pub runs: BTreeMap<String, Vec<RunView>>,
    pub storage: CheckoutStorage,
}

pub(crate) struct Shared {
    pub guard: Guard,
    sender: mpsc::Sender<Inbound>,
    views: RwLock<ProjectViews>,
    revision: AtomicU64,
    error: Mutex<Option<String>>,
    waker: Mutex<Option<Waker>>,
}

impl Shared {
    fn new(sender: mpsc::Sender<Inbound>) -> Self {
        Self {
            guard: Guard::default(),
            sender,
            views: RwLock::new(ProjectViews::default()),
            revision: AtomicU64::new(0),
            error: Mutex::new(None),
            waker: Mutex::new(None),
        }
    }

    pub fn publish(&self, views: ProjectViews) {
        {
            let mut current = self
                .views
                .write()
                .unwrap_or_else(|error| error.into_inner());
            if *current == views {
                return;
            }
            *current = views;
        }
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.wake();
    }

    pub fn fail(&self, error: impl Into<String>) {
        let error = error.into();
        {
            let mut current = self.error.lock().unwrap_or_else(|error| error.into_inner());
            if current.as_deref() == Some(error.as_str()) {
                return;
            }
            *current = Some(error);
        }
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.wake();
    }

    pub fn clear_error(&self) {
        self.clear_matching_error(None);
    }

    fn clear_matching_error(&self, expected: Option<&str>) {
        let changed = {
            let mut current = self.error.lock().unwrap_or_else(|error| error.into_inner());
            if expected.is_some() && current.as_deref() != expected {
                return;
            }
            current.take().is_some()
        };
        if changed {
            self.revision.fetch_add(1, Ordering::AcqRel);
            self.wake();
        }
    }

    fn wake(&self) {
        let waker = self
            .waker
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(waker) = waker {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| waker()));
        }
    }

    pub(crate) fn sender(&self) -> mpsc::Sender<Inbound> {
        self.sender.clone()
    }

    fn send(&self, command: Command) {
        let (done, wait) = mpsc::sync_channel(1);
        if self
            .sender
            .send(Inbound::Command(command, Some(done)))
            .is_err()
        {
            self.fail("The automation engine stopped.");
            return;
        }
        if wait
            .recv_timeout(std::time::Duration::from_secs(5))
            .is_err()
        {
            self.fail("The automation engine is not responding.");
        }
    }
}

/// Durable, off-UI-thread automation controller.
#[derive(Clone)]
pub struct AutomationService {
    shared: Arc<Shared>,
}

impl Drop for AutomationService {
    fn drop(&mut self) {
        if Arc::strong_count(&self.shared) != 2 {
            return;
        }
        let _ = self.shared.sender.send(Inbound::Shutdown);
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while Arc::strong_count(&self.shared) > 1 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

impl AutomationService {
    pub fn checkout_storage(&self) -> CheckoutStorage {
        self.shared
            .views
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .storage
            .clone()
    }

    pub fn update_checkout_activity(&self, activity: Option<CheckoutActivity>) {
        *self.shared.guard.lock().unwrap() = activity;
    }

    pub fn inspect_checkouts(&self, activity: Option<CheckoutActivity>) {
        self.request_storage(activity, Request::Inspect);
    }

    pub fn remove_reviewed(&self, activity: Option<CheckoutActivity>, preview: &CheckoutStorage) {
        let reviewed = preview
            .entries
            .iter()
            .filter_map(|entry| Some((entry.id.clone(), entry.head.clone()?)))
            .collect();
        self.request_storage(activity, Request::Remove(reviewed));
    }

    pub fn clean_orphans(&self, activity: Option<CheckoutActivity>) {
        self.request_storage(activity, Request::Orphans);
    }

    fn request_storage(&self, activity: Option<CheckoutActivity>, request: Request) {
        self.update_checkout_activity(activity);
        if self.shared.sender.send(Inbound::Storage(request)).is_err() {
            self.shared.fail("The automation engine stopped.");
        }
    }

    pub fn set_orphan_cleanup(&self, enabled: bool) {
        self.shared.send(Command::OrphanCleanup(enabled));
    }

    /// Start the controller without waiting for storage or network work.
    pub fn open() -> Self {
        Self::open_at(store::default_path())
    }

    /// Open storage at an explicit path. The directory is created on the actor
    /// thread; failures are reported through [`Self::error`].
    pub fn open_at(path: impl AsRef<Path>) -> Self {
        Self::start(
            path.as_ref().to_path_buf(),
            Config::default(),
            Arc::new(engine::NativeBackend),
        )
    }

    #[cfg(test)]
    pub(crate) fn open_with(
        path: impl AsRef<Path>,
        config: Config,
        backend: Arc<dyn Backend>,
    ) -> Self {
        Self::start(path.as_ref().to_path_buf(), config, backend)
    }

    fn start(path: PathBuf, config: Config, backend: Arc<dyn Backend>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let shared = Arc::new(Shared::new(sender.clone()));
        let worker_shared = shared.clone();
        let result = thread::Builder::new()
            .name("caelum-automations".into())
            .spawn(move || {
                Engine::run(path, config, backend, worker_shared, receiver);
            });
        if let Err(error) = result {
            shared.fail(format!("Could not start automation engine: {error}"));
        }
        Self { shared }
    }

    pub fn save(&self, project: &Path, id: Option<&str>, spec: AutomationSpec) {
        self.shared.send(Command::Save {
            project: project.to_path_buf(),
            id: id.map(str::to_owned),
            spec,
        });
    }

    pub fn pause(&self, project: &Path, id: &str, paused: bool) {
        self.shared.send(Command::Pause {
            project: project.to_path_buf(),
            id: id.to_owned(),
            paused,
        });
    }

    pub fn delete(&self, project: &Path, id: &str) {
        self.shared.send(Command::Delete {
            project: project.to_path_buf(),
            id: id.to_owned(),
        });
    }

    pub fn run_now(&self, project: &Path, id: &str) {
        self.shared.send(Command::RunNow {
            project: project.to_path_buf(),
            id: id.to_owned(),
        });
    }

    pub fn mark(&self, id: &str, read: bool, archived: bool) {
        self.shared.send(Command::Mark {
            id: id.into(),
            read,
            archived,
        });
    }

    pub fn retry(&self, id: &str) {
        self.shared.send(Command::Retry(id.into()));
    }

    pub fn cancel(&self, id: &str) {
        self.shared.send(Command::Cancel(id.into()));
    }

    pub fn snapshot(&self) -> (Vec<AutomationView>, Vec<RunView>) {
        let views = self.shared.views.read().unwrap_or_else(|e| e.into_inner());
        let definitions = views.definitions.values().flatten().cloned().collect();
        let mut runs: Vec<_> = views.runs.values().flatten().cloned().collect();
        runs.sort_by_key(|run| (run.terminal, std::cmp::Reverse(run.timestamp_ms)));
        (definitions, runs)
    }

    pub fn definitions(&self, project: &Path) -> Vec<AutomationView> {
        let key = project_key(project);
        self.shared
            .views
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .definitions
            .get(&key)
            .cloned()
            .unwrap_or_default()
    }

    pub fn runs(&self, project: &Path) -> Vec<RunView> {
        let key = project_key(project);
        self.shared
            .views
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .runs
            .get(&key)
            .cloned()
            .unwrap_or_default()
    }

    pub fn error(&self) -> Option<String> {
        self.shared
            .error
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Keep any newer failure that arrived after the banner was shown.
    pub fn dismiss_error(&self, shown: &str) {
        self.shared.clear_matching_error(Some(shown));
    }

    pub fn revision(&self) -> u64 {
        self.shared.revision.load(Ordering::Acquire)
    }

    /// Register a UI wake callback. The engine calls it after visible state or
    /// the current error changes.
    pub fn set_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        *self
            .shared
            .waker
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(waker);
        self.shared.wake();
    }
}

#[test]
fn dismiss_only_acknowledges_the_displayed_failure() {
    let service = AutomationService {
        shared: Arc::new(Shared::new(mpsc::channel().0)),
    };
    service.shared.fail("run failed");
    service.shared.fail("storage failed");
    service.dismiss_error("run failed");
    assert_eq!(service.error().as_deref(), Some("storage failed"));
    let before = service.revision();
    service.dismiss_error("storage failed");
    assert!(service.revision() > before);
    assert_eq!(service.error(), None);
    service.shared.fail("storage failed");
    assert_eq!(service.error().as_deref(), Some("storage failed"));
}

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    },
    time::Duration,
};

use crate::automations::{
    engine::{Backend, Config, Occurrence, WorkerOutcome},
    model::{
        now_ms, AutomationProvider, AutomationSpec, ExecutionTarget, Policy, RunView, Trigger,
    },
    service::AutomationService,
    store::Store,
};

use super::{wait_until, TempDirectory};

#[derive(Clone)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    fn new() -> Self {
        Self(Arc::new((Mutex::new(false), Condvar::new())))
    }

    fn wait(&self) {
        let (lock, changed) = &*self.0;
        let mut open = lock.lock().unwrap();
        while !*open {
            open = changed.wait(open).unwrap();
        }
    }

    fn release(&self) {
        let (lock, changed) = &*self.0;
        *lock.lock().unwrap() = true;
        changed.notify_all();
    }
}

type FakeResult = (Result<String, String>, Option<PathBuf>, Option<String>);

struct FakeBackend {
    events: Mutex<Vec<Occurrence>>,
    poll_error: Mutex<Option<String>>,
    poll_sinces: Mutex<Vec<i64>>,
    result: Mutex<FakeResult>,
    gate: Mutex<Option<Gate>>,
    active: AtomicUsize,
    maximum: AtomicUsize,
    last_model: Mutex<Option<String>>,
    last_effort: Mutex<Option<String>>,
}

impl FakeBackend {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            events: Mutex::new(Vec::new()),
            poll_error: Mutex::new(None),
            poll_sinces: Mutex::new(Vec::new()),
            result: Mutex::new((Ok("Automation finished.".into()), None, None)),
            gate: Mutex::new(None),
            active: AtomicUsize::new(0),
            maximum: AtomicUsize::new(0),
            last_model: Mutex::new(None),
            last_effort: Mutex::new(None),
        })
    }

    fn add_event(&self, key: &str, at_ms: i64) {
        self.events.lock().unwrap().push(Occurrence {
            key: key.into(),
            at_ms,
            context: format!("event {key}"),
            repository: None,
            pull_request: None,
            base_oid: None,
        });
    }

    fn set_result(
        &self,
        result: Result<String, String>,
        checkout: Option<PathBuf>,
        session: Option<String>,
    ) {
        *self.result.lock().unwrap() = (result, checkout, session);
    }

    fn block(&self) -> Gate {
        let gate = Gate::new();
        *self.gate.lock().unwrap() = Some(gate.clone());
        gate
    }

    fn poll_count(&self) -> usize {
        self.poll_sinces.lock().unwrap().len()
    }

    fn wait_for_repoll(&self) {
        // Starting the following poll means the engine has handled the last reply.
        let polls = self.poll_count();
        wait_until("repeated event poll", Duration::from_secs(2), || {
            self.poll_count() >= polls + 2
        });
    }
}

impl Backend for FakeBackend {
    fn poll(
        &self,
        _project: &Path,
        _trigger: &Trigger,
        since_ms: i64,
    ) -> Result<Vec<Occurrence>, String> {
        self.poll_sinces.lock().unwrap().push(since_ms);
        if let Some(error) = self.poll_error.lock().unwrap().clone() {
            return Err(error);
        }
        Ok(self
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| event.at_ms > since_ms)
            .cloned()
            .collect())
    }

    fn execute(
        &self,
        _project: &Path,
        _run_id: &str,
        _prompt: &str,
        _policy: Policy,
        _base_oid: Option<&str>,
        _repository: Option<&str>,
        _pull_request: Option<u64>,
        _provider: AutomationProvider,
        model: Option<&str>,
        effort: Option<&str>,
        _target: ExecutionTarget,
    ) -> WorkerOutcome {
        *self.last_model.lock().unwrap() = model.map(str::to_owned);
        *self.last_effort.lock().unwrap() = effort.map(str::to_owned);
        let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.maximum.fetch_max(active, Ordering::SeqCst);
        let gate = self.gate.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.wait();
        }
        self.active.fetch_sub(1, Ordering::SeqCst);
        let (result, checkout, session) = self.result.lock().unwrap().clone();
        WorkerOutcome {
            result,
            checkout,
            session_id: session,
        }
    }
}

fn enabled_config() -> Config {
    Config {
        event_interval_ms: 20,
        run_deadline_ms: 60_000,
        max_global_runs: 4,
        max_definition_runs: 1,
        replay_limit: 64,
    }
}

pub(super) fn spec(name: &str, trigger: Trigger) -> AutomationSpec {
    AutomationSpec {
        name: name.into(),
        prompt: name.into(),
        trigger,
        policy: Policy::ReadOnly,
        provider: AutomationProvider::Codex,
        target: ExecutionTarget::LocalWorktree,
        model: None,
        effort: None,
    }
}

fn open(
    directory: &TempDirectory,
    backend: &Arc<FakeBackend>,
    config: Config,
) -> AutomationService {
    AutomationService::open_with(directory.database(), config, backend.clone())
}

fn save(service: &AutomationService, project: &Path, spec: AutomationSpec) -> String {
    let name = spec.name.clone();
    service.save(project, None, spec);
    service
        .definitions(project)
        .into_iter()
        .find(|definition| definition.spec.name == name)
        .map(|definition| definition.id)
        .unwrap_or_else(|| panic!("definition was not applied: {:?}", service.error()))
}

fn wait_terminal(service: &AutomationService, project: &Path, count: usize) -> Vec<RunView> {
    wait_until("terminal runs", Duration::from_secs(3), || {
        let runs = service.runs(project);
        runs.len() == count && runs.iter().all(|run| run.terminal)
    });
    service.runs(project)
}

#[test]
fn restart_dispatches_queued_manual_work_without_a_timer_or_user_input() {
    let directory = TempDirectory::storage("queued-restart");
    let project = directory.path();
    {
        let mut store = Store::open(directory.database()).unwrap();
        let definition = store
            .save_definition(
                &crate::automations::model::project_key(project),
                None,
                spec("queued", Trigger::Manual),
                None,
                now_ms(),
            )
            .unwrap();
        store.enqueue_manual(&definition, now_ms()).unwrap();
    }
    let service = open(&directory, &FakeBackend::new(), enabled_config());
    assert_eq!(wait_terminal(&service, project, 1)[0].status, "succeeded");
}

#[test]
fn inbox_tracks_projects_and_persists_read_archive_and_retry_state() {
    let directory = TempDirectory::storage("inbox");
    let backend = FakeBackend::new();
    let project = directory.path();
    let other = project.join("other");
    let service = open(&directory, &backend, enabled_config());
    let id = save(&service, project, spec("first", Trigger::Manual));
    let second = save(&service, &other, spec("second", Trigger::Manual));
    backend.set_result(Err("failed".into()), None, None);
    service.run_now(project, &id);
    let failed = wait_terminal(&service, project, 1).remove(0);
    assert!(!failed.read && !failed.archived);
    service.mark(&failed.id, true, true);
    backend.set_result(Ok("done".into()), None, None);
    service.retry(&failed.id);
    service.run_now(&other, &second);
    wait_terminal(&service, &other, 1);
    let runs = wait_terminal(&service, project, 2);
    assert!(runs
        .iter()
        .any(|r| r.status == "succeeded" && !r.read && r.definition_id == id));
    let (definitions, results) = service.snapshot();
    assert_eq!((definitions.len(), results.len()), (2, 3));
    drop(service);
    let store = Store::open(directory.database()).unwrap();
    let runs = store.runs(&failed.project).unwrap();
    assert!(runs
        .iter()
        .any(|r| r.id == failed.id && r.read && r.archived));
}

#[test]
fn cancelling_queued_and_running_work_does_not_launch_a_second_worker() {
    let directory = TempDirectory::storage("cancel");
    let project = directory.path();
    let backend = FakeBackend::new();
    let gate = backend.block();
    let service = open(&directory, &backend, enabled_config());
    let id = save(&service, project, spec("cancel", Trigger::Manual));
    service.run_now(project, &id);
    service.run_now(project, &id);
    let runs = service.runs(project);
    let queued = runs.iter().find(|r| r.status == "queued").unwrap();
    let running = runs.iter().find(|r| r.status == "running").unwrap();
    service.cancel(&running.id);
    service.cancel(&queued.id);
    assert!(service
        .runs(project)
        .iter()
        .any(|r| r.id == queued.id && r.status == "cancelled"));
    gate.release();
    let results = wait_terminal(&service, project, 2);
    assert!(results.iter().all(|r| r.status == "cancelled"));
    assert_eq!(backend.maximum.load(Ordering::SeqCst), 1);
}

#[test]
fn manual_runs_are_durable_across_reopen_and_crud_applies_immediately() {
    let directory = TempDirectory::storage("engine-manual");
    let project = directory.path();
    let backend = FakeBackend::new();
    {
        let service = open(&directory, &backend, enabled_config());
        let id = save(&service, project, spec("manual", Trigger::Manual));
        assert_eq!(service.definitions(project)[0].id, id);

        service.run_now(project, &id);
        let runs = wait_terminal(&service, project, 1);
        assert_eq!(runs[0].status, "succeeded");
        assert_eq!(runs[0].provider, AutomationProvider::Codex);
        assert_eq!(runs[0].target, ExecutionTarget::LocalWorktree);

        service.pause(project, &id, true);
        assert!(service.definitions(project)[0].paused);
        service.pause(project, &id, false);
        assert!(!service.definitions(project)[0].paused);
    }

    wait_until("automation lock release", Duration::from_secs(3), || {
        Store::open(directory.database()).is_ok()
    });
    let service = open(&directory, &backend, enabled_config());
    wait_until("restored definitions", Duration::from_secs(2), || {
        service.definitions(project).len() == 1
    });
    let definitions = service.definitions(project);
    assert_eq!(definitions[0].spec.name, "manual");
    assert_eq!(service.runs(project).len(), 1);

    service.delete(project, &definitions[0].id);
    assert!(service.definitions(project).is_empty());
}

#[test]
fn model_and_effort_reach_the_execution_backend() {
    let directory = TempDirectory::storage("engine-model");
    let project = directory.path();
    let backend = FakeBackend::new();
    let service = open(&directory, &backend, enabled_config());
    let mut specification = spec("model", Trigger::Manual);
    specification.model = Some("provider/model".into());
    specification.effort = Some("high".into());
    let id = save(&service, project, specification);
    service.run_now(project, &id);
    let runs = wait_terminal(&service, project, 1);
    assert_eq!(runs[0].status, "succeeded");
    assert_eq!(
        backend.last_model.lock().unwrap().as_deref(),
        Some("provider/model")
    );
    assert_eq!(backend.last_effort.lock().unwrap().as_deref(), Some("high"));
}

#[test]
fn invalid_schedules_fail_closed_and_do_not_replace_saved_state() {
    let directory = TempDirectory::storage("engine-invalid");
    let project = directory.path();
    let backend = FakeBackend::new();
    let service = open(&directory, &backend, enabled_config());

    service.save(
        project,
        None,
        spec("bad", Trigger::Cron("not a schedule".into())),
    );
    assert!(service.error().is_some());
    assert!(service.definitions(project).is_empty());

    let id = save(&service, project, spec("good", Trigger::Manual));
    assert!(service.error().is_none());
    service.save(
        project,
        Some(&id),
        spec("bad", Trigger::Cron("0 0 31 2 *".into())),
    );
    assert!(service.error().is_some());
    let definitions = service.definitions(project);
    assert_eq!(definitions.len(), 1);
    assert_eq!(definitions[0].spec.name, "good");
}

#[test]
fn persisted_invalid_cron_is_paused_but_remains_deletable() {
    let directory = TempDirectory::storage("engine-invalid-persisted");
    let project = directory.path();
    let now = now_ms();
    let id = {
        let mut store = Store::open(directory.database()).expect("store");
        store
            .save_definition(
                &crate::automations::model::project_key(project),
                None,
                spec("invalid", Trigger::Cron("* * * * *".into())),
                Some(now + 60_000),
                now,
            )
            .expect("save")
            .id
    };
    let invalid =
        serde_json::to_string(&spec("invalid", Trigger::Cron("not a schedule".into()))).unwrap();
    let connection = rusqlite::Connection::open(directory.database()).unwrap();
    connection
        .execute(
            "UPDATE automation_definitions SET spec = ?1 WHERE id = ?2",
            rusqlite::params![invalid, id],
        )
        .unwrap();
    drop(connection);

    let backend = FakeBackend::new();
    let service = open(&directory, &backend, enabled_config());
    wait_until("invalid schedule pause", Duration::from_secs(2), || {
        service
            .definitions(project)
            .first()
            .is_some_and(|definition| definition.paused)
    });
    assert!(service
        .error()
        .is_some_and(|error| error.contains("Cron schedule")));

    service.delete(project, &id);
    wait_until("invalid schedule deletion", Duration::from_secs(2), || {
        service.definitions(project).is_empty()
    });
}

#[test]
fn poll_errors_keep_the_cursor_and_success_resumes_from_it() {
    let directory = TempDirectory::storage("engine-poll-error");
    let project = directory.path();
    let backend = FakeBackend::new();
    let valid_from = now_ms();
    backend.add_event("old", valid_from - 1_000);
    *backend.poll_error.lock().unwrap() = Some("HTTP 401: authentication required".into());
    let service = open(&directory, &backend, enabled_config());
    save(&service, project, spec("events", Trigger::CheckFailure));

    wait_until("poll error", Duration::from_secs(2), || {
        backend.poll_count() > 0
            && service
                .error()
                .is_some_and(|error| error.contains("authentication required"))
    });
    assert!(service.runs(project).is_empty());

    *backend.poll_error.lock().unwrap() = None;
    backend.add_event("new", now_ms() + 1_000);
    let runs = wait_terminal(&service, project, 1);
    assert_eq!(runs[0].status, "succeeded");
}

#[test]
fn replay_limit_fails_closed_without_advancing_the_cursor() {
    let directory = TempDirectory::storage("engine-replay-limit");
    let project = directory.path();
    let backend = FakeBackend::new();
    let start = now_ms() + 60_000;
    backend.add_event("one", start);
    backend.add_event("two", start + 1);
    backend.add_event("three", start + 2);
    let mut config = enabled_config();
    config.replay_limit = 2;
    let service = open(&directory, &backend, config);
    save(&service, project, spec("events", Trigger::CheckFailure));

    wait_until("replay limit error", Duration::from_secs(2), || {
        service
            .error()
            .is_some_and(|error| error.contains("replay limit"))
    });
    assert!(service.runs(project).is_empty());

    backend.events.lock().unwrap().remove(0);
    let runs = wait_terminal(&service, project, 2);
    assert!(runs.iter().all(|run| run.status == "succeeded"));
}

#[test]
fn event_baseline_skips_history_and_repeated_events_run_once() {
    let directory = TempDirectory::storage("engine-events");
    let project = directory.path();
    let backend = FakeBackend::new();
    let valid_from = now_ms();
    backend.add_event("old", valid_from - 1_000);
    let service = open(&directory, &backend, enabled_config());
    save(&service, project, spec("events", Trigger::CheckFailure));

    wait_until("event baseline poll", Duration::from_secs(2), || {
        backend.poll_count() > 0
    });
    assert!(service.runs(project).is_empty());

    backend.add_event("new", now_ms() + 1);
    let runs = wait_terminal(&service, project, 1);
    assert_eq!(runs[0].detail, "Automation finished.");

    backend.wait_for_repoll();
    assert_eq!(service.runs(project).len(), 1);
}

#[test]
fn event_cursor_survives_reopen_without_replaying_handled_events() {
    let directory = TempDirectory::storage("engine-event-reopen");
    let project = directory.path();
    let backend = FakeBackend::new();
    let first_at;
    {
        let service = open(&directory, &backend, enabled_config());
        save(&service, project, spec("events", Trigger::CheckFailure));
        first_at = now_ms() + 60_000;
        backend.add_event("first", first_at);
        let runs = wait_terminal(&service, project, 1);
        assert_eq!(runs[0].status, "succeeded");
    }
    wait_until("automation lock release", Duration::from_secs(3), || {
        Store::open(directory.database()).is_ok()
    });

    // A lost cursor would pick up this unseen event outside the replay window.
    // The unique-key ledger alone would still suppress "first".
    backend.add_event("stale", first_at - 30_000);
    let service = open(&directory, &backend, enabled_config());
    backend.wait_for_repoll();
    assert_eq!(service.runs(project).len(), 1);

    backend.add_event("second", first_at + 1);
    let runs = wait_terminal(&service, project, 2);
    assert!(runs.iter().all(|run| run.status == "succeeded"));
}

#[test]
fn pause_suppresses_events_and_resume_starts_from_a_fresh_baseline() {
    let directory = TempDirectory::storage("engine-pause");
    let project = directory.path();
    let backend = FakeBackend::new();
    let mut config = enabled_config();
    config.event_interval_ms = 100;
    let service = open(&directory, &backend, config);
    let id = save(&service, project, spec("events", Trigger::ReviewComment));

    service.pause(project, &id, true);
    backend.add_event("during pause", now_ms() + 1);
    std::thread::sleep(Duration::from_millis(250));
    assert!(service.runs(project).is_empty());

    service.pause(project, &id, false);
    backend.add_event("after resume", now_ms() + 1);
    let runs = wait_terminal(&service, project, 1);
    assert_eq!(runs[0].status, "succeeded");
}

#[test]
fn failures_keep_checkout_and_session_links_for_attention() {
    let directory = TempDirectory::storage("engine-failure");
    let project = directory.path();
    let backend = FakeBackend::new();
    backend.set_result(
        Err("Codex failed".into()),
        Some(PathBuf::from("/tmp/automation-checkout")),
        Some("session-42".into()),
    );
    let service = open(&directory, &backend, enabled_config());
    let id = save(&service, project, spec("failing", Trigger::Manual));

    service.run_now(project, &id);
    let runs = wait_terminal(&service, project, 1);
    assert_eq!(runs[0].status, "failed");
    assert!(runs[0].terminal);
    assert!(runs[0].detail.contains("Codex failed"));
    assert_eq!(
        runs[0].checkout.as_deref(),
        Some(Path::new("/tmp/automation-checkout"))
    );
    assert_eq!(runs[0].session_id.as_deref(), Some("session-42"));
}

#[test]
fn deadline_marks_stale_attempt_and_late_artifacts_do_not_overwrite_it() {
    let directory = TempDirectory::storage("engine-deadline");
    let project = directory.path();
    let backend = FakeBackend::new();
    backend.set_result(
        Ok("late success".into()),
        Some(PathBuf::from("/tmp/late-checkout")),
        Some("late-session".into()),
    );
    let gate = backend.block();
    let mut config = enabled_config();
    config.run_deadline_ms = 50;
    let service = open(&directory, &backend, config);
    let id = save(&service, project, spec("deadline", Trigger::Manual));

    service.run_now(project, &id);
    wait_until("run deadline", Duration::from_secs(2), || {
        service
            .runs(project)
            .first()
            .is_some_and(|run| run.terminal && run.status == "failed")
    });
    gate.release();
    wait_until("late artifacts", Duration::from_secs(2), || {
        service
            .runs(project)
            .first()
            .and_then(|run| run.checkout.as_ref())
            .is_some_and(|path| path.ends_with("late-checkout"))
    });
    let run = &service.runs(project)[0];
    assert_eq!(run.status, "failed");
    assert!(run.detail.contains("deadline"));
    assert_eq!(run.session_id.as_deref(), Some("late-session"));
}

#[test]
fn late_vm_cleanup_failure_augments_the_deadline_without_replacing_it() {
    let directory = TempDirectory::storage("late-vm-cleanup");
    let project = directory.path();
    let backend = FakeBackend::new();
    let gate = backend.block();
    backend.set_result(
        Err(format!("The fresh VM was also not cleaned up: Boat deletion failed. {}\n\nProvider response: done", "é".repeat(10_000))),
        None,
        Some("late-session".into()),
    );
    let mut config = enabled_config();
    config.run_deadline_ms = 50;
    let service = open(&directory, &backend, config);
    let mut definition = spec("deadline", Trigger::Manual);
    definition.target = ExecutionTarget::FreshVm;
    let id = save(&service, project, definition);
    service.run_now(project, &id);
    let expired = wait_terminal(&service, project, 1).remove(0);
    gate.release();
    wait_until("late VM completion", Duration::from_secs(2), || {
        service.runs(project)[0].session_id.is_some()
    });
    let run = &service.runs(project)[0];
    assert!(run.terminal && run.status == "failed");
    assert_eq!(run.timestamp_ms, expired.timestamp_ms);
    assert!(expired.detail.contains("deadline"));
    assert!(run.detail.starts_with(&expired.detail));
    assert!(run.detail.contains("not cleaned up: Boat deletion failed"));
    assert!(run.detail.len() <= crate::automations::model::MAX_DETAIL_BYTES);
    assert!(!run.detail.contains("Provider response"));
}

#[test]
fn global_and_per_definition_concurrency_limits_hold() {
    let directory = TempDirectory::storage("engine-concurrency");
    let project = directory.path();
    let backend = FakeBackend::new();
    let gate = backend.block();
    let mut config = enabled_config();
    config.max_global_runs = 2;
    config.max_definition_runs = 1;
    let service = open(&directory, &backend, config);
    let first = save(&service, project, spec("first", Trigger::Manual));
    let second = save(&service, project, spec("second", Trigger::Manual));
    let third = save(&service, project, spec("third", Trigger::Manual));

    // The second copy must wait even with a free slot. The third definition
    // must wait for a global slot even though it has no runs of its own.
    for id in [&first, &first, &second, &third] {
        service.run_now(project, id);
    }
    wait_until("two active workers", Duration::from_secs(3), || {
        backend.active.load(Ordering::SeqCst) >= 2
    });
    let runs = service.runs(project);
    gate.release();
    let mut running: Vec<_> = runs
        .iter()
        .filter(|run| run.status == "running")
        .map(|run| run.name.as_str())
        .collect();
    running.sort_unstable();
    assert_eq!(running, ["first", "second"]);
    let runs = wait_terminal(&service, project, 4);
    assert!(runs.iter().all(|run| run.status == "succeeded"));
    assert_eq!(backend.maximum.load(Ordering::SeqCst), 2);
}

#[test]
fn events_are_queued_when_every_execution_slot_is_busy() {
    let directory = TempDirectory::storage("engine-capacity");
    let project = directory.path();
    let backend = FakeBackend::new();
    let gate = backend.block();
    let mut config = enabled_config();
    config.max_global_runs = 1;
    config.max_definition_runs = 1;
    let service = open(&directory, &backend, config);
    save(&service, project, spec("first", Trigger::CheckFailure));
    save(
        &service,
        project,
        spec("second", Trigger::IssueLabeled("bug".into())),
    );
    backend.add_event("shared-event", now_ms() + 1);

    wait_until("both events queued", Duration::from_secs(3), || {
        service.runs(project).len() == 2
    });
    assert!(service
        .runs(project)
        .iter()
        .any(|run| run.status == "running"));
    assert!(service
        .runs(project)
        .iter()
        .any(|run| run.status == "queued"));
    gate.release();
    let runs = wait_terminal(&service, project, 2);
    assert!(runs.iter().all(|run| run.status == "succeeded"));
}

// Keep the next real tick well outside the test, even at a minute boundary.
fn hourly_schedule(now: i64) -> (Trigger, i64) {
    let minute = now / 60_000 + 30;
    (
        Trigger::Cron(format!("{} * * * *", minute % 60)),
        minute * 60_000,
    )
}

#[test]
fn restart_coalesces_missed_cron_occurrences_to_one_run() {
    let directory = TempDirectory::storage("engine-cron-restart");
    let project = directory.path();
    let (trigger, next) = hourly_schedule(now_ms());
    let missed = next - 3 * 60 * 60_000;
    {
        let mut store = Store::open(directory.database()).expect("store");
        store
            .save_definition(
                &crate::automations::model::project_key(project),
                None,
                spec("cron", trigger),
                Some(missed),
                missed,
            )
            .expect("save cron");
    }
    let service = open(&directory, &FakeBackend::new(), enabled_config());
    let runs = wait_terminal(&service, project, 1);
    assert_eq!(runs[0].status, "succeeded");
    assert_eq!(service.definitions(project)[0].next_due_ms, Some(next));
}

#[test]
fn cron_timer_wakes_without_commands_and_advances_the_schedule() {
    let directory = TempDirectory::storage("engine-cron-timer");
    let project = directory.path();
    let now = now_ms();
    let (trigger, next) = hourly_schedule(now);
    {
        let mut store = Store::open(directory.database()).expect("store");
        store
            .save_definition(
                &crate::automations::model::project_key(project),
                None,
                spec("timer", trigger),
                Some(now + 50),
                now,
            )
            .expect("save cron");
    }
    let backend = FakeBackend::new();
    let service = open(&directory, &backend, enabled_config());
    let runs = wait_terminal(&service, project, 1);
    assert_eq!(runs[0].status, "succeeded");
    assert_eq!(service.definitions(project)[0].next_due_ms, Some(next));
}

#[test]
fn waker_and_revision_report_visible_changes() {
    let directory = TempDirectory::storage("engine-waker");
    let project = directory.path();
    let backend = FakeBackend::new();
    let service = open(&directory, &backend, enabled_config());
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    service.set_waker(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    let revision = service.revision();
    let before = wakes.load(Ordering::SeqCst);
    save(&service, project, spec("wake", Trigger::Manual));
    assert!(wakes.load(Ordering::SeqCst) > before);
    assert!(service.revision() > revision);
}

#[test]
fn a_second_process_owner_reports_an_error_and_leaves_the_first_running() {
    let directory = TempDirectory::storage("engine-owner");
    let project = directory.path();
    let backend = FakeBackend::new();
    let first = open(&directory, &backend, enabled_config());
    let id = save(&first, project, spec("owned", Trigger::Manual));

    let second = open(&directory, &backend, enabled_config());
    wait_until("second owner error", Duration::from_secs(2), || {
        second
            .error()
            .is_some_and(|error| error.contains("already running"))
    });
    assert!(second.definitions(project).is_empty());

    first.run_now(project, &id);
    let runs = wait_terminal(&first, project, 1);
    assert_eq!(runs[0].status, "succeeded");
}

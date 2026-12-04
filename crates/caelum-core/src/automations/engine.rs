//! Serial control actor, timer wheel and worker dispatch for automations.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    panic::{catch_unwind, AssertUnwindSafe},
    path::PathBuf,
    sync::{mpsc, Arc},
    thread,
    time::Duration,
};

use super::{
    model::{now_ms, project_key, Definition, Run, Trigger},
    schedule::CronSchedule,
    service::{ProjectViews, Shared},
    store::{IncomingEvent, Store},
};

const EVENT_OVERLAP_MS: i64 = 5_000;

mod backend;
pub(crate) use backend::{Backend, Config, NativeBackend, Occurrence, WorkerOutcome};

mod command;
pub(crate) use command::{Command, Inbound};

mod replay;
use replay::{bounded_replay, poll_backoff_ms};

pub(crate) struct Engine {
    path: PathBuf,
    config: Config,
    backend: Arc<dyn Backend>,
    shared: Arc<Shared>,
    store: Option<Store>,
    definitions: BTreeMap<String, Definition>,
    next_poll: HashMap<String, i64>,
    poll_failures: HashMap<String, u32>,
    polling: HashSet<String>,
    generations: HashMap<String, u64>,
    pending_ack: Option<mpsc::SyncSender<()>>,
    stopping: bool,
}

impl Engine {
    pub fn run(
        path: PathBuf,
        config: Config,
        backend: Arc<dyn Backend>,
        shared: Arc<Shared>,
        receiver: mpsc::Receiver<Inbound>,
    ) {
        let mut engine = Self {
            path,
            config,
            backend,
            shared,
            store: None,
            definitions: BTreeMap::new(),
            next_poll: HashMap::new(),
            poll_failures: HashMap::new(),
            polling: HashSet::new(),
            generations: HashMap::new(),
            pending_ack: None,
            stopping: false,
        };
        engine.initialize();
        engine.publish();
        loop {
            let inbound = match engine.timeout() {
                Some(timeout) => match receiver.recv_timeout(timeout) {
                    Ok(inbound) => Some(inbound),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                },
                None => match receiver.recv() {
                    Ok(inbound) => Some(inbound),
                    Err(_) => break,
                },
            };
            if let Some(inbound) = inbound {
                engine.handle(inbound);
            }
            if engine.stopping {
                break;
            }
            engine.tick();
            engine.publish();
            engine.acknowledge();
        }
    }

    fn initialize(&mut self) {
        let now = now_ms();
        let mut store = match Store::open(&self.path) {
            Ok(store) => store,
            Err(error) => {
                self.shared.fail(error);
                return;
            }
        };
        if let Err(error) = store.recover_running(now) {
            self.shared
                .fail(format!("Could not recover automation runs: {error}"));
            return;
        }
        let definitions = match store.all_definitions() {
            Ok(definitions) => definitions,
            Err(error) => {
                self.shared
                    .fail(format!("Could not load automations: {error}"));
                return;
            }
        };
        let mut errors = Vec::new();
        for mut definition in definitions {
            let mut initialized_now = false;
            if definition.spec.trigger.is_event() && !definition.cursor_initialized {
                match store.initialize_cursor(&definition.id, now) {
                    Ok(()) => {
                        definition.cursor_ms = Some(now);
                        definition.cursor_initialized = true;
                        definition.event_floor_ms = Some(now);
                        initialized_now = true;
                    }
                    Err(error) => errors.push(error),
                }
            }
            if !definition.paused {
                match &definition.spec.trigger {
                    Trigger::Cron(value) => {
                        let schedule = match CronSchedule::parse(value) {
                            Ok(schedule) => schedule,
                            Err(error) => {
                                let message =
                                    format!("Automation '{}': {error}", definition.spec.name);
                                let _ = store.set_paused(
                                    &definition.project,
                                    &definition.id,
                                    true,
                                    None,
                                    None,
                                    now,
                                );
                                definition.paused = true;
                                definition.last_error = Some(message.clone());
                                errors.push(message);
                                self.definitions.insert(definition.id.clone(), definition);
                                continue;
                            }
                        };
                        if definition.next_due_ms.is_none() {
                            let next = schedule.next_after_ms(now);
                            if let Err(error) =
                                store.update_schedule(&definition.id, next, None, now)
                            {
                                errors.push(error);
                            }
                            definition.next_due_ms = next;
                        }
                    }
                    trigger if trigger.is_event() && definition.cursor_initialized => {
                        let next = if initialized_now {
                            now + self.config.event_interval_ms
                        } else {
                            now
                        };
                        self.next_poll.insert(definition.id.clone(), next);
                    }
                    _ => {}
                }
            }
            if let Some(error) = &definition.last_error {
                errors.push(format!("Automation '{}': {error}", definition.spec.name));
            }
            self.definitions.insert(definition.id.clone(), definition);
        }
        self.store = Some(store);
        if !errors.is_empty() {
            self.shared.fail(errors.join("\n"));
        }
    }

    fn handle(&mut self, inbound: Inbound) {
        match inbound {
            Inbound::Command(command, ack) => {
                self.pending_ack = ack;
                self.command(command);
            }
            Inbound::Shutdown => self.stopping = true,
            Inbound::Completed { run_id, outcome } => self.completed(&run_id, outcome),
            Inbound::Polled {
                definition_id,
                trigger,
                generation,
                started_ms,
                result,
            } => self.polled(&definition_id, &trigger, generation, started_ms, result),
        }
    }

    fn command(&mut self, command: Command) {
        if self.store.is_none() {
            self.shared
                .fail("Automation storage is unavailable; no changes were saved.");
            return;
        }
        match command {
            Command::Save {
                project,
                id,
                mut spec,
            } => {
                spec.name = spec.name.trim().to_owned();
                let project = project_key(&project);
                let now = now_ms();
                let existing = id
                    .as_deref()
                    .and_then(|id| self.definitions.get(id))
                    .cloned();
                if let Some(existing) = &existing {
                    if existing.project != project {
                        self.shared
                            .fail("Automation does not belong to that project.");
                        return;
                    }
                }
                let trigger_changed = existing
                    .as_ref()
                    .map(|definition| definition.spec.trigger != spec.trigger)
                    .unwrap_or(true);
                let next_due = match &spec.trigger {
                    Trigger::Cron(value) => {
                        let schedule = match CronSchedule::parse(value) {
                            Ok(schedule) => schedule,
                            Err(error) => {
                                self.shared.fail(error);
                                return;
                            }
                        };
                        if !trigger_changed {
                            existing
                                .as_ref()
                                .and_then(|definition| definition.next_due_ms)
                                .or_else(|| schedule.next_after_ms(now))
                        } else {
                            schedule.next_after_ms(now)
                        }
                    }
                    _ => None,
                };
                let result = self
                    .store
                    .as_mut()
                    .expect("checked storage")
                    .save_definition(&project, id.as_deref(), spec, next_due, now);
                match result {
                    Ok(definition) => {
                        let id = definition.id.clone();
                        self.bump_generation(&id);
                        self.poll_failures.remove(&id);
                        if definition.spec.trigger.is_event() && !definition.paused {
                            self.next_poll
                                .insert(id.clone(), now + self.config.event_interval_ms);
                        } else {
                            self.next_poll.remove(&id);
                        }
                        self.definitions.insert(id, definition);
                        self.shared.clear_error();
                    }
                    Err(error) => self.shared.fail(error),
                }
            }
            Command::Pause {
                project,
                id,
                paused,
            } => {
                let project = project_key(&project);
                let Some(existing) = self.definitions.get(&id).cloned() else {
                    self.shared.fail("Automation no longer exists.");
                    return;
                };
                if existing.project != project {
                    self.shared
                        .fail("Automation does not belong to that project.");
                    return;
                }
                let now = now_ms();
                let (next_due, baseline) = if paused {
                    (existing.next_due_ms, None)
                } else {
                    match &existing.spec.trigger {
                        Trigger::Cron(value) => match CronSchedule::parse(value) {
                            Ok(schedule) => (schedule.next_after_ms(now), None),
                            Err(error) => {
                                self.shared.fail(error);
                                return;
                            }
                        },
                        trigger if trigger.is_event() => (None, Some(now)),
                        _ => (None, None),
                    }
                };
                let result = self
                    .store
                    .as_mut()
                    .expect("checked storage")
                    .set_paused(&project, &id, paused, next_due, baseline, now);
                match result {
                    Ok(definition) => {
                        self.bump_generation(&id);
                        self.poll_failures.remove(&id);
                        if paused || !definition.spec.trigger.is_event() {
                            self.next_poll.remove(&id);
                        } else {
                            self.next_poll
                                .insert(id.clone(), now + self.config.event_interval_ms);
                        }
                        self.definitions.insert(id, definition);
                        self.shared.clear_error();
                    }
                    Err(error) => self.shared.fail(error),
                }
            }
            Command::Delete { project, id } => {
                let project = project_key(&project);
                let Some(existing) = self.definitions.get(&id).cloned() else {
                    self.shared.fail("Automation no longer exists.");
                    return;
                };
                if existing.project != project {
                    self.shared
                        .fail("Automation does not belong to that project.");
                    return;
                }
                match self
                    .store
                    .as_mut()
                    .expect("checked storage")
                    .delete_definition(&project, &id)
                {
                    Ok(true) => {
                        self.definitions.remove(&id);
                        self.next_poll.remove(&id);
                        self.poll_failures.remove(&id);
                        self.generations.remove(&id);
                        self.shared.clear_error();
                    }
                    Ok(false) => self.shared.fail("Automation no longer exists."),
                    Err(error) => self.shared.fail(error),
                }
            }
            Command::RunNow { project, id } => {
                let project = project_key(&project);
                let Some(existing) = self.definitions.get(&id).cloned() else {
                    self.shared.fail("Automation no longer exists.");
                    return;
                };
                if existing.project != project {
                    self.shared
                        .fail("Automation does not belong to that project.");
                    return;
                }
                let result = self
                    .store
                    .as_mut()
                    .expect("checked storage")
                    .enqueue_manual(&existing, now_ms());
                match result {
                    Ok(_) => self.shared.clear_error(),
                    Err(error) => self.shared.fail(error),
                }
            }
        }
    }

    fn completed(&mut self, run_id: &str, outcome: WorkerOutcome) {
        let Some(store) = self.store.as_mut() else {
            return;
        };
        if let Err(error) = store.finish_run(
            run_id,
            outcome.result,
            outcome.checkout.as_deref(),
            outcome.session_id.as_deref(),
            now_ms(),
        ) {
            self.shared
                .fail(format!("Could not save automation run: {error}"));
        }
    }

    fn polled(
        &mut self,
        definition_id: &str,
        trigger: &Trigger,
        generation: u64,
        started_ms: i64,
        result: Result<Vec<Occurrence>, String>,
    ) {
        self.polling.remove(definition_id);
        let Some(mut definition) = self.definitions.get(definition_id).cloned() else {
            return;
        };
        if self.generations.get(definition_id).copied().unwrap_or(0) != generation
            || &definition.spec.trigger != trigger
        {
            return;
        }
        let now = now_ms();
        let occurrences = match result {
            Ok(occurrences) => match bounded_replay(occurrences, self.config.replay_limit) {
                Ok(occurrences) => occurrences,
                Err(error) => {
                    self.record_poll_error(definition, error, now);
                    return;
                }
            },
            Err(error) => {
                self.record_poll_error(definition, error, now);
                return;
            }
        };
        self.next_poll
            .insert(definition.id.clone(), now + self.config.event_interval_ms);
        self.poll_failures.remove(&definition.id);
        let incoming: Vec<_> = occurrences
            .iter()
            .map(|occurrence| IncomingEvent {
                key: occurrence.key.clone(),
                at_ms: occurrence.at_ms,
                context: occurrence.context.clone(),
                repository: occurrence.repository.clone(),
                pull_request: occurrence.pull_request,
                base_oid: occurrence.base_oid.clone(),
            })
            .collect();
        let result = self.store.as_mut().expect("checked storage").ingest_events(
            &definition,
            &incoming,
            started_ms,
            now,
            definition.paused,
        );
        match result {
            Ok(_) => {
                definition.cursor_ms = Some(
                    definition
                        .cursor_ms
                        .unwrap_or(started_ms)
                        .max(started_ms)
                        .max(
                            occurrences
                                .iter()
                                .map(|event| event.at_ms)
                                .max()
                                .unwrap_or(0),
                        ),
                );
                definition.cursor_initialized = true;
                definition.updated_ms = now;
                definition.last_error = None;
                self.definitions.insert(definition.id.clone(), definition);
                self.shared.clear_error();
            }
            Err(error) => {
                definition.last_error = Some(error.clone());
                self.definitions.insert(definition.id.clone(), definition);
                self.shared.fail(error);
            }
        }
    }

    fn record_poll_error(&mut self, mut definition: Definition, error: String, now: i64) {
        let failures = {
            let failures = self.poll_failures.entry(definition.id.clone()).or_insert(0);
            *failures = failures.saturating_add(1);
            *failures
        };
        let delay = poll_backoff_ms(failures, self.config.event_interval_ms);
        self.next_poll
            .insert(definition.id.clone(), now.saturating_add(delay));
        if let Some(store) = self.store.as_mut() {
            let _ = store.set_last_error(definition.id.as_str(), Some(&error));
        }
        definition.last_error = Some(error.clone());
        self.definitions.insert(definition.id.clone(), definition);
        self.shared.fail(error);
    }

    fn tick(&mut self) {
        if self.store.is_none() {
            return;
        }
        let now = now_ms();
        if let Some(store) = self.store.as_mut() {
            match store.expire_running(now, self.config.run_deadline_ms) {
                Ok(_) => {}
                Err(error) => self.shared.fail(error),
            }
        }
        self.fire_cron(now);
        self.start_polls(now);
        self.pump(now);
    }

    fn fire_cron(&mut self, now: i64) {
        let due: Vec<_> = self
            .definitions
            .values()
            .filter(|definition| {
                !definition.paused
                    && matches!(definition.spec.trigger, Trigger::Cron(_))
                    && definition.next_due_ms.is_some_and(|due| due <= now)
            })
            .cloned()
            .collect();
        for mut definition in due {
            let schedule = match CronSchedule::parse(match &definition.spec.trigger {
                Trigger::Cron(value) => value,
                _ => continue,
            }) {
                Ok(schedule) => schedule,
                Err(error) => {
                    self.pause_with_error(&definition, error, now);
                    continue;
                }
            };
            let due_ms = definition.next_due_ms.unwrap_or(now);
            let Some(next_due_ms) = schedule.next_after_ms(now) else {
                self.pause_with_error(
                    &definition,
                    "Cron schedule has no future occurrence.".into(),
                    now,
                );
                continue;
            };
            let result = self.store.as_mut().expect("checked storage").fire_cron(
                &definition,
                due_ms,
                Some(next_due_ms),
                now,
            );
            match result {
                Ok(_) => {
                    definition.next_due_ms = Some(next_due_ms);
                    definition.updated_ms = now;
                    definition.last_error = None;
                    self.definitions.insert(definition.id.clone(), definition);
                    self.shared.clear_error();
                }
                Err(error) => {
                    definition.next_due_ms = Some(now + 60_000);
                    self.definitions.insert(definition.id.clone(), definition);
                    self.shared.fail(error);
                }
            }
        }
    }

    fn pause_with_error(&mut self, definition: &Definition, error: String, now: i64) {
        if let Some(store) = self.store.as_mut() {
            let _ = store.set_paused(&definition.project, &definition.id, true, None, None, now);
        }
        if let Some(current) = self.definitions.get_mut(&definition.id) {
            current.paused = true;
            current.next_due_ms = None;
            current.last_error = Some(error.clone());
        }
        self.next_poll.remove(&definition.id);
        self.shared
            .fail(format!("Automation '{}': {error}", definition.spec.name));
    }

    fn start_polls(&mut self, now: i64) {
        let due: Vec<_> = self
            .definitions
            .values()
            .filter(|definition| {
                !definition.paused
                    && definition.spec.trigger.is_event()
                    && !self.polling.contains(&definition.id)
                    && self.next_poll.get(&definition.id).copied().unwrap_or(now) <= now
            })
            .cloned()
            .collect();
        for definition in due {
            self.start_poll(definition, now);
        }
    }

    fn start_poll(&mut self, mut definition: Definition, now: i64) {
        if !definition.cursor_initialized {
            let result = self
                .store
                .as_mut()
                .expect("checked storage")
                .initialize_cursor(&definition.id, now);
            match result {
                Ok(()) => {
                    definition.cursor_ms = Some(now);
                    definition.cursor_initialized = true;
                    self.next_poll
                        .insert(definition.id.clone(), now + self.config.event_interval_ms);
                    self.definitions.insert(definition.id.clone(), definition);
                }
                Err(error) => {
                    self.next_poll
                        .insert(definition.id, now + self.config.event_interval_ms);
                    self.shared.fail(error);
                }
            }
            return;
        }
        let cursor = definition.cursor_ms.unwrap_or(now);
        let since_ms = cursor
            .saturating_sub(EVENT_OVERLAP_MS)
            .max(definition.event_floor_ms.unwrap_or(cursor));
        let generation = self.generations.get(&definition.id).copied().unwrap_or(0);
        let trigger = definition.spec.trigger.clone();
        let project = PathBuf::from(&definition.project);
        let definition_id = definition.id.clone();
        let backend = self.backend.clone();
        let sender = self.shared.sender();
        self.polling.insert(definition_id.clone());
        self.next_poll
            .insert(definition_id.clone(), now + self.config.event_interval_ms);
        let spawned = thread::Builder::new()
            .name(format!("caelum-automation-poll-{definition_id}"))
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    backend.poll(&project, &trigger, since_ms)
                }))
                .unwrap_or_else(|_| Err("Automation event check panicked.".into()));
                let _ = sender.send(Inbound::Polled {
                    definition_id,
                    trigger,
                    generation,
                    started_ms: now,
                    result,
                });
            });
        if let Err(error) = spawned {
            self.polling.remove(&definition.id);
            self.shared
                .fail(format!("Could not start automation event check: {error}"));
            self.next_poll
                .insert(definition.id, now + self.config.event_interval_ms);
        }
    }

    fn pump(&mut self, now: i64) {
        loop {
            let result = self.store.as_mut().expect("checked storage").claim_next(
                now,
                self.config.max_global_runs,
                self.config.max_definition_runs,
            );
            match result {
                Ok(Some(run)) => self.launch(run),
                Ok(None) => break,
                Err(error) => {
                    self.shared.fail(error);
                    break;
                }
            }
        }
    }

    fn launch(&mut self, run: Run) {
        let run_id = run.id.clone();
        let project = PathBuf::from(&run.project);
        let prompt = run.prompt.clone();
        let policy = run.policy;
        let base_oid = run.base_oid.clone();
        let repository = run.repository.clone();
        let pull_request = run.pull_request;
        let provider = run.provider;
        let model = run.model.clone();
        let effort = run.effort.clone();
        let target = run.target;
        let backend = self.backend.clone();
        let sender = self.shared.sender();
        let short = run_id.trim_start_matches("run-");
        let spawned = thread::Builder::new()
            .name(format!("caelum-automation-{short}"))
            .spawn(move || {
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    backend.execute(
                        &project,
                        &run_id,
                        &prompt,
                        policy,
                        base_oid.as_deref(),
                        repository.as_deref(),
                        pull_request,
                        provider,
                        model.as_deref(),
                        effort.as_deref(),
                        target,
                    )
                }))
                .unwrap_or_else(|_| WorkerOutcome::failed("Automation worker panicked."));
                let _ = sender.send(Inbound::Completed { run_id, outcome });
            });
        if let Err(error) = spawned {
            if let Some(store) = self.store.as_mut() {
                let _ = store.finish_run(
                    &run.id,
                    Err(format!("Could not start automation worker: {error}")),
                    None,
                    None,
                    now_ms(),
                );
            }
            self.shared
                .fail(format!("Could not start automation worker: {error}"));
        }
    }

    fn timeout(&self) -> Option<Duration> {
        let store = self.store.as_ref()?;
        let now = now_ms();
        let mut next = None;
        for definition in self.definitions.values() {
            if definition.paused {
                continue;
            }
            match &definition.spec.trigger {
                Trigger::Cron(_) => {
                    if let Some(due) = definition.next_due_ms {
                        next = Some(next.map_or(due, |current: i64| current.min(due)));
                    }
                }
                trigger if trigger.is_event() && !self.polling.contains(&definition.id) => {
                    let due = self.next_poll.get(&definition.id).copied().unwrap_or(now);
                    next = Some(next.map_or(due, |current: i64| current.min(due)));
                }
                _ => {}
            }
        }
        if let Ok(Some(deadline)) = store.next_running_deadline(self.config.run_deadline_ms) {
            next = Some(next.map_or(deadline, |current: i64| current.min(deadline)));
        }
        let next = next?;
        if next <= now {
            Some(Duration::ZERO)
        } else {
            Some(Duration::from_millis((next - now) as u64))
        }
    }

    fn bump_generation(&mut self, id: &str) {
        let generation = self.generations.entry(id.to_owned()).or_insert(0);
        *generation = generation.wrapping_add(1);
    }

    fn acknowledge(&mut self) {
        if let Some(ack) = self.pending_ack.take() {
            let _ = ack.try_send(());
        }
    }

    fn publish(&self) {
        let result = (|| -> Result<ProjectViews, String> {
            let Some(store) = self.store.as_ref() else {
                return Ok(ProjectViews::default());
            };
            let mut views = ProjectViews::default();
            for project in store.projects()? {
                views.definitions.insert(
                    project.clone(),
                    store
                        .definitions(&project)?
                        .into_iter()
                        .map(|definition| definition.view())
                        .collect(),
                );
                views.runs.insert(
                    project.clone(),
                    store
                        .runs(&project)?
                        .into_iter()
                        .map(|run| run.view())
                        .collect(),
                );
            }
            Ok(views)
        })();
        match result {
            Ok(views) => self.shared.publish(views),
            Err(error) => self.shared.fail(error),
        }
    }
}

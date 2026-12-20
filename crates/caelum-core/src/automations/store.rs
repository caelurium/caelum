//! Durable SQLite state for automation definitions, event cursors, ledgers and runs.
//!
//! One exclusive lock file makes the store single-owner across processes. All
//! writes use transactions so a crash cannot advance a cursor without its
//! occurrences, or claim a run without recording it.

use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use super::model::{
    bounded, project_key, validate_spec, AutomationSpec, Definition, Run, Trigger,
    MAX_AUTOMATIONS_PER_PROJECT, MAX_DETAIL_BYTES, STATUS_FAILED, STATUS_QUEUED, STATUS_RUNNING,
    STATUS_SUCCEEDED,
};

mod checkouts;
mod records;
use records::{
    definition_from_row, insert_run, migrate, prune_events, prune_runs, run_by_id, run_from_row,
    DEFINITION_COLUMNS, RUN_COLUMNS,
};

pub(crate) struct Store {
    connection: Connection,
    lock: File,
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = self.lock.unlock();
    }
}

#[derive(Clone, Debug)]
pub(crate) struct IncomingEvent {
    pub key: String,
    pub at_ms: i64,
    pub context: String,
    pub repository: Option<String>,
    pub pull_request: Option<u64>,
    pub base_oid: Option<String>,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|error| {
                format!("Could not create automation storage directory: {error}")
            })?;
        }
        let lock_path = path.with_extension("lock");
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options.open(&lock_path).map_err(|error| {
            format!(
                "Could not open automation storage lock '{}': {error}",
                lock_path.display()
            )
        })?;
        lock.try_lock()
            .map_err(|_| "Another Caelum instance is already running automations.".to_owned())?;
        #[cfg(unix)]
        restrict(&lock_path).map_err(|error| {
            format!(
                "Could not secure automation storage lock '{}': {error}",
                lock_path.display()
            )
        })?;

        let connection = Connection::open(path)
            .map_err(|error| format!("Could not open automation storage: {error}"))?;
        #[cfg(unix)]
        restrict(path).map_err(|error| {
            format!(
                "Could not secure automation storage '{}': {error}",
                path.display()
            )
        })?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(|error| format!("Could not configure automation storage: {error}"))?;
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(|error| format!("Could not configure automation storage: {error}"))?;
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(|error| format!("Could not configure automation storage: {error}"))?;
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .map_err(|error| format!("Could not configure automation storage: {error}"))?;
        let migration = connection
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        migrate(&migration)?;
        migration.commit().map_err(|e| e.to_string())?;
        #[cfg(unix)]
        for suffix in ["-wal", "-shm", "-journal"] {
            let sidecar = sidecar(path, suffix);
            if sidecar.exists() {
                restrict(&sidecar).map_err(|error| {
                    format!(
                        "Could not secure automation storage '{}': {error}",
                        sidecar.display()
                    )
                })?;
            }
        }

        Ok(Self { connection, lock })
    }

    pub fn definitions(&self, project: &str) -> Result<Vec<Definition>, String> {
        let mut statement = self
            .connection
            .prepare(&format!(
                "SELECT {DEFINITION_COLUMNS} FROM automation_definitions
                 WHERE project = ?1 ORDER BY created_ms ASC, id ASC"
            ))
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([project], definition_from_row)
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }

    pub fn definition(&self, id: &str) -> Result<Option<Definition>, String> {
        self.connection
            .query_row(
                &format!("SELECT {DEFINITION_COLUMNS} FROM automation_definitions WHERE id = ?1"),
                [id],
                definition_from_row,
            )
            .optional()
            .map_err(|error| error.to_string())
    }

    pub fn all_definitions(&self) -> Result<Vec<Definition>, String> {
        let mut statement = self
            .connection
            .prepare(&format!(
                "SELECT {DEFINITION_COLUMNS} FROM automation_definitions
                 ORDER BY project ASC, created_ms ASC, id ASC"
            ))
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], definition_from_row)
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }

    pub fn save_definition(
        &mut self,
        project: &str,
        id: Option<&str>,
        spec: AutomationSpec,
        next_due_ms: Option<i64>,
        now: i64,
    ) -> Result<Definition, String> {
        validate_spec(&spec)?;
        let spec_json = serde_json::to_string(&spec).map_err(|error| error.to_string())?;
        let transaction = self
            .connection
            .transaction()
            .map_err(|error| error.to_string())?;
        let id = match id {
            Some(id) => {
                type SavedDefinition = (String, bool, Option<i64>, bool, Option<i64>);
                let existing: Option<SavedDefinition> = transaction
                    .query_row(
                        "SELECT spec, paused, cursor_ms, cursor_initialized, event_floor_ms
                         FROM automation_definitions WHERE id = ?1 AND project = ?2",
                        params![id, project],
                        |row| {
                            Ok((
                                row.get(0)?,
                                row.get(1)?,
                                row.get(2)?,
                                row.get(3)?,
                                row.get(4)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(|error| error.to_string())?;
                let Some((old_json, paused, old_cursor, initialized, old_floor)) = existing else {
                    return Err("Automation no longer exists.".into());
                };
                let old_spec: AutomationSpec = serde_json::from_str(&old_json)
                    .map_err(|error| format!("Saved automation is invalid: {error}"))?;
                let trigger_changed = old_spec.trigger != spec.trigger;
                let reset = spec.trigger.is_event() && (trigger_changed || !initialized);
                let (cursor_ms, cursor_initialized) = if reset {
                    (Some(now), true)
                } else {
                    (old_cursor, initialized)
                };
                let event_floor_ms = if spec.trigger.is_event() {
                    if reset {
                        Some(now)
                    } else {
                        old_floor
                    }
                } else {
                    None
                };
                transaction
                    .execute(
                        "UPDATE automation_definitions
                         SET spec = ?2, paused = ?3, next_due_ms = ?4, cursor_ms = ?5,
                             cursor_initialized = ?6, event_floor_ms = ?7, updated_ms = ?8,
                             last_error = NULL
                         WHERE id = ?1",
                        params![
                            id,
                            spec_json,
                            paused,
                            next_due_ms,
                            cursor_ms,
                            cursor_initialized,
                            event_floor_ms,
                            now
                        ],
                    )
                    .map_err(|error| error.to_string())?;
                if trigger_changed {
                    transaction
                        .execute(
                            "DELETE FROM automation_runs
                             WHERE definition_id = ?1 AND status = ?2 AND manual = 0",
                            params![id, STATUS_QUEUED],
                        )
                        .map_err(|error| error.to_string())?;
                    transaction
                        .execute(
                            "DELETE FROM automation_events WHERE definition_id = ?1",
                            [id],
                        )
                        .map_err(|error| error.to_string())?;
                }
                id.to_owned()
            }
            None => {
                let count: i64 = transaction
                    .query_row(
                        "SELECT COUNT(*) FROM automation_definitions WHERE project = ?1",
                        [project],
                        |row| row.get(0),
                    )
                    .map_err(|error| error.to_string())?;
                if count as usize >= MAX_AUTOMATIONS_PER_PROJECT {
                    return Err(format!(
                        "A project can have at most {MAX_AUTOMATIONS_PER_PROJECT} automations."
                    ));
                }
                let id = format!("automation-{}", Uuid::new_v4());
                let event = spec.trigger.is_event();
                transaction
                    .execute(
                        "INSERT INTO automation_definitions
                         (id, project, spec, paused, next_due_ms, cursor_ms, cursor_initialized,
                          event_floor_ms, created_ms, updated_ms, last_error)
                         VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?5, ?7, ?7, NULL)",
                        params![
                            id,
                            project,
                            spec_json,
                            next_due_ms,
                            event.then_some(now),
                            event,
                            now
                        ],
                    )
                    .map_err(|error| error.to_string())?;
                id
            }
        };
        transaction.commit().map_err(|error| error.to_string())?;
        self.definition(&id)?
            .ok_or_else(|| "Saved automation could not be read back.".to_owned())
    }

    pub fn set_paused(
        &mut self,
        project: &str,
        id: &str,
        paused: bool,
        next_due_ms: Option<i64>,
        cursor_baseline_ms: Option<i64>,
        now: i64,
    ) -> Result<Definition, String> {
        let transaction = self
            .connection
            .transaction()
            .map_err(|error| error.to_string())?;
        let changed = transaction
            .execute(
                "UPDATE automation_definitions
                 SET paused = ?3,
                     next_due_ms = ?4,
                     cursor_ms = COALESCE(?5, cursor_ms),
                     cursor_initialized = CASE WHEN ?5 IS NULL THEN cursor_initialized ELSE 1 END,
                     event_floor_ms = COALESCE(?5, event_floor_ms),
                     updated_ms = ?6,
                     last_error = NULL
                 WHERE id = ?1 AND project = ?2",
                params![id, project, paused, next_due_ms, cursor_baseline_ms, now],
            )
            .map_err(|error| error.to_string())?;
        if changed == 0 {
            return Err("Automation no longer exists.".into());
        }
        if paused {
            transaction
                .execute(
                    "DELETE FROM automation_runs
                     WHERE definition_id = ?1 AND status = ?2 AND manual = 0",
                    params![id, STATUS_QUEUED],
                )
                .map_err(|error| error.to_string())?;
        }
        transaction.commit().map_err(|error| error.to_string())?;
        self.definition(id)?
            .ok_or_else(|| "Automation no longer exists.".to_owned())
    }

    pub fn delete_definition(&mut self, project: &str, id: &str) -> Result<bool, String> {
        let changed = self
            .connection
            .execute(
                "DELETE FROM automation_definitions WHERE id = ?1 AND project = ?2",
                params![id, project],
            )
            .map_err(|error| error.to_string())?;
        Ok(changed > 0)
    }

    pub fn set_last_error(&mut self, id: &str, error: Option<&str>) -> Result<(), String> {
        self.connection
            .execute(
                "UPDATE automation_definitions SET last_error = ?2 WHERE id = ?1",
                params![id, error.map(|value| bounded(value, MAX_DETAIL_BYTES))],
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub fn update_schedule(
        &mut self,
        id: &str,
        next_due_ms: Option<i64>,
        error: Option<&str>,
        now: i64,
    ) -> Result<(), String> {
        self.connection
            .execute(
                "UPDATE automation_definitions
                 SET next_due_ms = ?2, last_error = ?3, updated_ms = ?4 WHERE id = ?1",
                params![
                    id,
                    next_due_ms,
                    error.map(|value| bounded(value, MAX_DETAIL_BYTES)),
                    now
                ],
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub fn next_running_deadline(&self, deadline_ms: i64) -> Result<Option<i64>, String> {
        self.connection
            .query_row(
                "SELECT MIN(COALESCE(started_ms, created_ms)) FROM automation_runs
                 WHERE status = ?1",
                [STATUS_RUNNING],
                |row| row.get::<_, Option<i64>>(0),
            )
            .map(|value| value.map(|started| started.saturating_add(deadline_ms)))
            .map_err(|error| error.to_string())
    }

    pub fn initialize_cursor(&mut self, id: &str, baseline_ms: i64) -> Result<(), String> {
        self.connection
            .execute(
                "UPDATE automation_definitions
                 SET cursor_ms = ?2, cursor_initialized = 1, event_floor_ms = ?2 WHERE id = ?1",
                params![id, baseline_ms],
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub fn enqueue_manual(&mut self, definition: &Definition, now: i64) -> Result<Run, String> {
        let transaction = self
            .connection
            .transaction()
            .map_err(|error| error.to_string())?;
        let run = insert_run(
            &transaction,
            definition,
            Trigger::Manual.label(),
            None,
            None,
            None,
            None,
            "",
            true,
            now,
        )?;
        prune_runs(&transaction, &definition.id)?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(run)
    }

    pub fn fire_cron(
        &mut self,
        definition: &Definition,
        due_ms: i64,
        next_due_ms: Option<i64>,
        now: i64,
    ) -> Result<Option<Run>, String> {
        let transaction = self
            .connection
            .transaction()
            .map_err(|error| error.to_string())?;
        let event_key = format!("cron:{due_ms}");
        let inserted = transaction
            .execute(
                "INSERT OR IGNORE INTO automation_events
                 (definition_id, project, key, at_ms, context, repository, pull_request, base_oid,
                  state, run_id, created_ms)
                 VALUES (?1, ?2, ?3, ?4, '', NULL, NULL, NULL, 'consumed', NULL, ?5)",
                params![definition.id, definition.project, event_key, due_ms, now],
            )
            .map_err(|error| error.to_string())?
            > 0;
        let run = if inserted && !definition.paused {
            Some(insert_run(
                &transaction,
                definition,
                Trigger::Cron(cron_expression(&definition.spec.trigger)).label(),
                Some(&event_key),
                None,
                None,
                None,
                "",
                false,
                now,
            )?)
        } else {
            None
        };
        if let Some(run) = &run {
            transaction
                .execute(
                    "UPDATE automation_events SET run_id = ?2
                     WHERE definition_id = ?1 AND key = ?3",
                    params![definition.id, run.id, event_key],
                )
                .map_err(|error| error.to_string())?;
        }
        transaction
            .execute(
                "UPDATE automation_definitions
                 SET next_due_ms = ?2, updated_ms = ?3, last_error = NULL WHERE id = ?1",
                params![definition.id, next_due_ms, now],
            )
            .map_err(|error| error.to_string())?;
        prune_events(&transaction, &definition.id)?;
        prune_runs(&transaction, &definition.id)?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(run)
    }

    /// Persist every new occurrence and its cursor in one transaction. Runs are
    /// queued even when execution slots are full, so a restart cannot lose them.
    pub fn ingest_events(
        &mut self,
        definition: &Definition,
        events: &[IncomingEvent],
        poll_started_ms: i64,
        now: i64,
        paused: bool,
    ) -> Result<Vec<Run>, String> {
        let transaction = self
            .connection
            .transaction()
            .map_err(|error| error.to_string())?;
        let mut cursor = definition
            .cursor_ms
            .unwrap_or(poll_started_ms)
            .max(poll_started_ms);
        let mut runs = Vec::new();
        for event in events {
            cursor = cursor.max(event.at_ms);
            let inserted = transaction
                .execute(
                    "INSERT OR IGNORE INTO automation_events
                     (definition_id, project, key, at_ms, context, repository, pull_request,
                      base_oid, state, run_id, created_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'consumed', NULL, ?9)",
                    params![
                        definition.id,
                        definition.project,
                        event.key,
                        event.at_ms,
                        bounded(&event.context, super::model::MAX_CONTEXT_BYTES),
                        event.repository,
                        event.pull_request.map(|number| number as i64),
                        event.base_oid,
                        now
                    ],
                )
                .map_err(|error| error.to_string())?
                > 0;
            if !inserted || paused {
                continue;
            }
            let run = insert_run(
                &transaction,
                definition,
                definition.spec.trigger.label(),
                Some(&event.key),
                event.base_oid.as_deref(),
                event.repository.as_deref(),
                event.pull_request,
                &event.context,
                false,
                now,
            )?;
            transaction
                .execute(
                    "UPDATE automation_events SET run_id = ?2
                     WHERE definition_id = ?1 AND key = ?3",
                    params![definition.id, run.id, event.key],
                )
                .map_err(|error| error.to_string())?;
            runs.push(run);
        }
        transaction
            .execute(
                "UPDATE automation_definitions
                 SET cursor_ms = ?2, cursor_initialized = 1, updated_ms = ?3, last_error = NULL
                 WHERE id = ?1",
                params![definition.id, cursor, now],
            )
            .map_err(|error| error.to_string())?;
        prune_events(&transaction, &definition.id)?;
        prune_runs(&transaction, &definition.id)?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(runs)
    }

    pub fn recover_running(&mut self, now: i64) -> Result<usize, String> {
        self.fail_running(now, None, "Caelum stopped before this run finished.")
    }

    pub fn expire_running(&mut self, now: i64, deadline_ms: i64) -> Result<usize, String> {
        let cutoff = now.saturating_sub(deadline_ms);
        let detail = format!("Run exceeded its {} minute deadline.", deadline_ms / 60_000);
        self.fail_running(now, Some(cutoff), &detail)
    }

    fn fail_running(
        &mut self,
        now: i64,
        cutoff: Option<i64>,
        detail: &str,
    ) -> Result<usize, String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let definitions = {
            let mut statement = tx
                .prepare(
                    "UPDATE automation_runs
                     SET status = ?1, detail = ?2, terminal = 1, finished_ms = ?3
                     WHERE status = ?4 AND (?5 IS NULL OR COALESCE(started_ms, created_ms) <= ?5)
                     RETURNING definition_id",
                )
                .map_err(|e| e.to_string())?;
            let rows = statement
                .query_map(
                    params![STATUS_FAILED, detail, now, STATUS_RUNNING, cutoff],
                    |row| row.get::<_, String>(0),
                )
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };
        for definition in &definitions {
            prune_runs(&tx, definition)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(definitions.len())
    }

    pub fn claim_next(
        &mut self,
        now: i64,
        global_limit: usize,
        definition_limit: usize,
    ) -> Result<Option<Run>, String> {
        let transaction = self
            .connection
            .transaction()
            .map_err(|error| error.to_string())?;
        let running: i64 = transaction
            .query_row(
                "SELECT COUNT(*) FROM automation_runs WHERE status = ?1",
                [STATUS_RUNNING],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        if running as usize >= global_limit || definition_limit == 0 {
            return Ok(None);
        }
        // One poll inserts all events at the same time. Preserve their insertion
        // order and skip saturated definitions without scanning each run in Rust.
        let id: Option<String> = transaction
            .query_row(
                "SELECT run.id FROM automation_runs AS run
                 WHERE run.status = ?1 AND run.terminal = 0
                   AND (run.manual = 1 OR EXISTS(
                       SELECT 1 FROM automation_definitions AS definition
                       WHERE definition.id = run.definition_id AND definition.paused = 0))
                   AND run.definition_id NOT IN (
                       SELECT definition_id FROM automation_runs WHERE status = ?2
                       GROUP BY definition_id HAVING COUNT(*) >= ?3)
                 ORDER BY run.created_ms, run.rowid LIMIT 1",
                params![STATUS_QUEUED, STATUS_RUNNING, definition_limit],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let Some(id) = id else {
            return Ok(None);
        };
        transaction
            .execute(
                "UPDATE automation_runs
                 SET status = ?2, started_ms = ?3, detail = 'Running.'
                 WHERE id = ?1 AND status = ?4",
                params![id, STATUS_RUNNING, now, STATUS_QUEUED],
            )
            .map_err(|error| error.to_string())?;
        let run = run_by_id(&transaction, &id)?
            .ok_or_else(|| "Claimed automation run disappeared.".to_owned())?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(Some(run))
    }

    pub fn finish_run(
        &mut self,
        run_id: &str,
        result: Result<String, String>,
        checkout: Option<&Path>,
        session_id: Option<&str>,
        now: i64,
    ) -> Result<bool, String> {
        let transaction = self
            .connection
            .transaction()
            .map_err(|error| error.to_string())?;
        let existing: Option<(String, String, Option<String>, Option<String>)> = transaction
            .query_row(
                "SELECT status, definition_id, checkout, session_id
                 FROM automation_runs WHERE id = ?1",
                [run_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let Some((status, definition_id, checkout_before, session_before)) = existing else {
            return Ok(false);
        };
        let checkout = checkout
            .map(|path| path.to_string_lossy().into_owned())
            .or(checkout_before);
        let session_id = session_id.map(str::to_owned).or(session_before);
        let changed = if status == STATUS_RUNNING {
            let (status, detail) = match result {
                Ok(detail) => (STATUS_SUCCEEDED, bounded(&detail, MAX_DETAIL_BYTES)),
                Err(detail) => (STATUS_FAILED, bounded(&detail, MAX_DETAIL_BYTES)),
            };
            transaction
                .execute(
                    "UPDATE automation_runs
                     SET status = ?2, detail = ?3, checkout = ?4, session_id = ?5,
                         terminal = 1, finished_ms = ?6
                     WHERE id = ?1",
                    params![run_id, status, detail, checkout, session_id, now],
                )
                .map_err(|error| error.to_string())?;
            true
        } else {
            // A deadline or restart may have finished this attempt already.
            // Keep its terminal status but retain artifact links from the worker.
            transaction
                .execute(
                    "UPDATE automation_runs SET checkout = ?2, session_id = ?3
                     WHERE id = ?1 AND terminal = 1",
                    params![run_id, checkout, session_id],
                )
                .map_err(|error| error.to_string())?;
            false
        };
        prune_runs(&transaction, &definition_id)?;
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(changed)
    }

    pub fn runs(&self, project: &str) -> Result<Vec<Run>, String> {
        // A burst of queued events must not hide running work or retained results.
        let mut statement = self
            .connection
            .prepare(&format!(
                "SELECT {RUN_COLUMNS} FROM automation_runs
                 WHERE project = ?1
                 ORDER BY status = ?2, COALESCE(finished_ms, created_ms) DESC, rowid DESC LIMIT 400"
            ))
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map(params![project, STATUS_QUEUED], run_from_row)
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }

    pub fn projects(&self) -> Result<Vec<String>, String> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT project FROM automation_definitions
                 UNION SELECT project FROM automation_runs ORDER BY project ASC",
            )
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }
}

fn cron_expression(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Cron(value) => value.clone(),
        _ => String::new(),
    }
}

#[cfg(unix)]
fn restrict(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(suffix);
    PathBuf::from(value)
}

pub(crate) fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("CAELUM_AUTOMATIONS_STATE") {
        return PathBuf::from(path);
    }
    if let Some(path) = std::env::var_os("CAELUM_STATE") {
        let path = PathBuf::from(path);
        if let Some(parent) = path.parent() {
            return parent.join("automations-v1.sqlite3");
        }
    }
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join(".caelum")
        .join("automations-v1.sqlite3")
}

pub(crate) fn key_for(project: &Path) -> String {
    project_key(project)
}

mod inbox;

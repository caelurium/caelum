use std::path::PathBuf;

use rusqlite::{params, Connection, OptionalExtension, Transaction};

use super::super::model::{
    prompt_with_context, AutomationProvider, Definition, ExecutionTarget, Occurrence, Policy, Run,
    Trigger, MAX_EVENT_LEDGER, MAX_RUNS_PER_DEFINITION, MAX_TERMINAL_RUNS, STATUS_QUEUED,
};

pub(super) const SCHEMA_VERSION: i64 = 5;
pub(super) const RUN_COLUMNS: &str = "id, definition_id, project, name, prompt, policy, provider, \
     target, model, effort, repository, pull_request, trigger, event_key, base_oid, status, detail, \
     checkout, session_id, terminal, manual, created_ms, started_ms, finished_ms, seen, archived";
pub(super) const DEFINITION_COLUMNS: &str = "id, project, spec, paused, next_due_ms, cursor_ms, \
     cursor_initialized, event_floor_ms, created_ms, updated_ms, last_error";

pub(super) fn migrate(connection: &Connection) -> Result<(), String> {
    connection
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS automation_meta (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS automation_checkouts (
                 run_id TEXT PRIMARY KEY,
                 definition_id TEXT NOT NULL,
                 project TEXT NOT NULL,
                 name TEXT NOT NULL,
                 root TEXT NOT NULL,
                 identity TEXT,
                 session_id TEXT
             );
             CREATE TABLE IF NOT EXISTS automation_definitions (
                 id TEXT PRIMARY KEY,
                 project TEXT NOT NULL,
                 spec TEXT NOT NULL,
                 paused INTEGER NOT NULL DEFAULT 0,
                 next_due_ms INTEGER,
                 cursor_ms INTEGER,
                 cursor_initialized INTEGER NOT NULL DEFAULT 0,
                 event_floor_ms INTEGER,
                 created_ms INTEGER NOT NULL,
                 updated_ms INTEGER NOT NULL,
                 last_error TEXT
             );
             CREATE INDEX IF NOT EXISTS automation_definitions_project
                 ON automation_definitions(project, created_ms);
             CREATE TABLE IF NOT EXISTS automation_events (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 definition_id TEXT NOT NULL REFERENCES automation_definitions(id) ON DELETE CASCADE,
                 project TEXT NOT NULL,
                 key TEXT NOT NULL,
                 at_ms INTEGER NOT NULL,
                 context TEXT NOT NULL,
                 repository TEXT,
                 pull_request INTEGER,
                 base_oid TEXT,
                 state TEXT NOT NULL,
                 run_id TEXT,
                 created_ms INTEGER NOT NULL,
                 UNIQUE(definition_id, key)
             );
             CREATE INDEX IF NOT EXISTS automation_events_definition
                 ON automation_events(definition_id, created_ms);
             CREATE TABLE IF NOT EXISTS automation_runs (
                 id TEXT PRIMARY KEY,
                 definition_id TEXT NOT NULL REFERENCES automation_definitions(id) ON DELETE CASCADE,
                 project TEXT NOT NULL,
                 name TEXT NOT NULL,
                 prompt TEXT NOT NULL,
                 policy TEXT NOT NULL,
                 provider TEXT NOT NULL,
                 target TEXT NOT NULL,
                 model TEXT,
                 effort TEXT,
                 repository TEXT,
                 pull_request INTEGER,
                 trigger TEXT NOT NULL,
                 event_key TEXT,
                 base_oid TEXT,
                 status TEXT NOT NULL,
                 detail TEXT NOT NULL,
                 checkout TEXT,
                 session_id TEXT,
                 terminal INTEGER NOT NULL DEFAULT 0,
                 manual INTEGER NOT NULL DEFAULT 0,
                 created_ms INTEGER NOT NULL,
                 started_ms INTEGER,
                 finished_ms INTEGER,
                 seen INTEGER NOT NULL DEFAULT 0,
                 archived INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS automation_runs_project
                 ON automation_runs(project, created_ms);
             CREATE INDEX IF NOT EXISTS automation_runs_status
                 ON automation_runs(status, created_ms);
             CREATE INDEX IF NOT EXISTS automation_runs_definition
                 ON automation_runs(definition_id, created_ms);",
        )
        .map_err(|error| format!("Could not prepare automation storage: {error}"))?;
    let version: Option<String> = connection
        .query_row(
            "SELECT value FROM automation_meta WHERE key = 'schema_version'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    match version {
        None => {
            connection
                .execute(
                    "INSERT INTO automation_meta (key, value) VALUES ('schema_version', ?1)",
                    [SCHEMA_VERSION.to_string()],
                )
                .map_err(|error| error.to_string())?;
            Ok(())
        }
        Some(version) => {
            let version = version
                .parse::<i64>()
                .map_err(|_| "Automation storage has an invalid schema version.".to_owned())?;
            if version > SCHEMA_VERSION {
                return Err("Automation storage was written by a newer Caelum version.".to_owned());
            }
            if version < 2 {
                connection
                    .execute(
                        "ALTER TABLE automation_definitions ADD COLUMN event_floor_ms INTEGER",
                        [],
                    )
                    .map_err(|error| error.to_string())?;
            }
            if version < 3 {
                for statement in [
                    "ALTER TABLE automation_runs ADD COLUMN model TEXT",
                    "ALTER TABLE automation_runs ADD COLUMN effort TEXT",
                    "ALTER TABLE automation_runs ADD COLUMN repository TEXT",
                    "ALTER TABLE automation_runs ADD COLUMN pull_request INTEGER",
                    "ALTER TABLE automation_events ADD COLUMN repository TEXT",
                    "ALTER TABLE automation_events ADD COLUMN pull_request INTEGER",
                ] {
                    connection
                        .execute(statement, [])
                        .map_err(|error| error.to_string())?;
                }
            }
            if version < 4 {
                connection
                    .execute_batch(
                        "ALTER TABLE automation_runs ADD COLUMN seen INTEGER NOT NULL DEFAULT 0;
                     ALTER TABLE automation_runs ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;",
                    )
                    .map_err(|error| error.to_string())?;
            }
            if version < 5 {
                // Older links can be shown, but have no original physical identity.
                connection.execute_batch(
                    "INSERT OR IGNORE INTO automation_checkouts
                     (run_id, definition_id, project, name, root, session_id)
                     SELECT id, definition_id, project, name, checkout, session_id
                     FROM automation_runs WHERE target = 'local_worktree' AND checkout IS NOT NULL;"
                ).map_err(|e| e.to_string())?;
            }
            if version < SCHEMA_VERSION {
                connection
                    .execute(
                        "UPDATE automation_meta SET value = ?1 WHERE key = 'schema_version'",
                        [SCHEMA_VERSION.to_string()],
                    )
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        }
    }
}

pub(super) fn insert_run(
    transaction: &Transaction<'_>,
    definition: &Definition,
    id: String,
    event: Option<&Occurrence>,
    now: i64,
) -> Result<Run, String> {
    let spec = &definition.spec;
    let run = Run {
        read: false,
        archived: false,
        id,
        definition_id: definition.id.clone(),
        project: definition.project.clone(),
        name: spec.name.clone(),
        prompt: prompt_with_context(
            &spec.prompt,
            event.map_or("", |event| &event.context),
            &spec.name,
            &spec.trigger,
            &definition.project,
        ),
        policy: spec.policy,
        provider: spec.provider,
        target: spec.target,
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        repository: event.and_then(|event| event.repository.clone()),
        pull_request: event.and_then(|event| event.pull_request),
        trigger: if event.is_some() {
            spec.trigger.label()
        } else {
            Trigger::Manual.label()
        },
        event_key: event.map(|event| event.key.clone()),
        base_oid: event.and_then(|event| event.base_oid.clone()),
        status: STATUS_QUEUED.into(),
        detail: "Waiting for an available run slot.".into(),
        checkout: None,
        session_id: None,
        terminal: false,
        manual: event.is_none(),
        created_ms: now,
        started_ms: None,
        finished_ms: None,
    };
    transaction
        .execute(
            "INSERT INTO automation_runs
             (id, definition_id, project, name, prompt, policy, provider, target, model, effort,
              repository, pull_request, trigger, event_key, base_oid, status, detail, checkout,
              session_id, terminal, manual, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                     ?17, NULL, NULL, 0, ?18, ?19)",
            params![
                run.id,
                run.definition_id,
                run.project,
                run.name,
                run.prompt,
                run.policy_str(),
                run.provider.as_str(),
                run.target.as_str(),
                run.model,
                run.effort,
                run.repository,
                run.pull_request.map(|number| number as i64),
                run.trigger,
                run.event_key,
                run.base_oid,
                run.status,
                run.detail,
                run.manual,
                now
            ],
        )
        .map_err(|error| error.to_string())?;
    Ok(run)
}

impl Run {
    fn policy_str(&self) -> &'static str {
        match self.policy {
            Policy::ReadOnly => "read_only",
            Policy::WorktreeWrite => "worktree_write",
        }
    }
}

pub(super) fn prune_runs(transaction: &Transaction<'_>, definition_id: &str) -> Result<(), String> {
    if !definition_id.is_empty() {
        transaction
            .execute(
                "DELETE FROM automation_runs
                 WHERE definition_id = ?1 AND terminal = 1 AND id NOT IN (
                     SELECT id FROM automation_runs
                     WHERE definition_id = ?1 AND terminal = 1
                     ORDER BY finished_ms DESC, rowid DESC LIMIT ?2
                 )",
                params![definition_id, MAX_RUNS_PER_DEFINITION as i64],
            )
            .map_err(|error| error.to_string())?;
    }
    transaction
        .execute(
            "DELETE FROM automation_runs
             WHERE terminal = 1 AND id NOT IN (
                 SELECT id FROM automation_runs WHERE terminal = 1
                 ORDER BY finished_ms DESC, rowid DESC LIMIT ?1
             )",
            [MAX_TERMINAL_RUNS as i64],
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub(super) fn prune_events(
    transaction: &Transaction<'_>,
    definition_id: &str,
) -> Result<(), String> {
    transaction
        .execute(
            "DELETE FROM automation_events
             WHERE definition_id = ?1 AND id NOT IN (
                 SELECT id FROM automation_events WHERE definition_id = ?1
                 ORDER BY created_ms DESC, id DESC LIMIT ?2
             )",
            params![definition_id, MAX_EVENT_LEDGER as i64],
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub(super) fn run_by_id(transaction: &Transaction<'_>, id: &str) -> Result<Option<Run>, String> {
    transaction
        .query_row(
            &format!("SELECT {RUN_COLUMNS} FROM automation_runs WHERE id = ?1"),
            [id],
            run_from_row,
        )
        .optional()
        .map_err(|error| error.to_string())
}

pub(super) fn definition_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Definition> {
    let spec: String = row.get(2)?;
    let spec = serde_json::from_str(&spec).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(Definition {
        id: row.get(0)?,
        project: row.get(1)?,
        spec,
        paused: row.get(3)?,
        next_due_ms: row.get(4)?,
        cursor_ms: row.get(5)?,
        cursor_initialized: row.get(6)?,
        event_floor_ms: row.get(7)?,
        updated_ms: row.get(9)?,
        last_error: row.get(10)?,
    })
}

pub(super) fn run_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Run> {
    let policy: String = row.get(5)?;
    let provider: String = row.get(6)?;
    let target: String = row.get(7)?;
    Ok(Run {
        read: row.get(24)?,
        archived: row.get(25)?,
        id: row.get(0)?,
        definition_id: row.get(1)?,
        project: row.get(2)?,
        name: row.get(3)?,
        prompt: row.get(4)?,
        policy: parse_policy(&policy, 5)?,
        provider: parse_provider(&provider, 6)?,
        target: parse_target(&target, 7)?,
        model: row.get(8)?,
        effort: row.get(9)?,
        repository: row.get(10)?,
        pull_request: row
            .get::<_, Option<i64>>(11)?
            .map(u64::try_from)
            .transpose()
            .map_err(|_| corrupt_value(11, "pull_request", "negative"))?,
        trigger: row.get(12)?,
        event_key: row.get(13)?,
        base_oid: row.get(14)?,
        status: row.get(15)?,
        detail: row.get(16)?,
        checkout: row.get::<_, Option<String>>(17)?.map(PathBuf::from),
        session_id: row.get(18)?,
        terminal: row.get(19)?,
        manual: row.get(20)?,
        created_ms: row.get(21)?,
        started_ms: row.get(22)?,
        finished_ms: row.get(23)?,
    })
}

fn parse_policy(value: &str, column: usize) -> rusqlite::Result<Policy> {
    match value {
        "read_only" => Ok(Policy::ReadOnly),
        "worktree_write" => Ok(Policy::WorktreeWrite),
        _ => Err(corrupt_value(column, "policy", value)),
    }
}

fn parse_provider(value: &str, column: usize) -> rusqlite::Result<AutomationProvider> {
    match value {
        "codex" => Ok(AutomationProvider::Codex),
        "opencode" => Ok(AutomationProvider::OpenCode),
        "antigravity" => Ok(AutomationProvider::Antigravity),
        _ => Err(corrupt_value(column, "provider", value)),
    }
}

fn parse_target(value: &str, column: usize) -> rusqlite::Result<ExecutionTarget> {
    match value {
        "local_worktree" => Ok(ExecutionTarget::LocalWorktree),
        "fresh_vm" => Ok(ExecutionTarget::FreshVm),
        _ => Err(corrupt_value(column, "target", value)),
    }
}

fn corrupt_value(column: usize, field: &str, value: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        rusqlite::types::Type::Text,
        Box::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid automation {field} '{value}'"),
        )),
    )
}

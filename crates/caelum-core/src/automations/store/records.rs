use rusqlite::{Connection, OptionalExtension};

use crate::automations::model::{
    AutomationProvider, Definition, ExecutionTarget, Policy, Run, RunView,
};

const SCHEMA_VERSION: i64 = 5;
pub(super) const RUN_COLUMNS: &str = "id, definition_id, project, name, prompt, policy, provider, \
     target, model, effort, repository, pull_request, trigger, event_key, base_oid, status, detail, \
     created_ms, started_ms";
pub(super) const DEFINITION_COLUMNS: &str = "id, project, spec, paused, next_due_ms, cursor_ms, \
     cursor_initialized, event_floor_ms, last_error";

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
             CREATE INDEX IF NOT EXISTS automation_runs_inbox
                 ON automation_runs(project, status != 'queued', COALESCE(finished_ms, created_ms));
             DROP INDEX IF EXISTS automation_runs_project;
             CREATE INDEX IF NOT EXISTS automation_runs_history
                 ON automation_runs(finished_ms) WHERE terminal = 1;
             CREATE INDEX IF NOT EXISTS automation_runs_definition_history
                 ON automation_runs(definition_id, finished_ms) WHERE terminal = 1;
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

pub(super) fn definition_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Definition> {
    let spec = serde_json::from_str(row.get_ref(2)?.as_str()?).map_err(|error| {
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
        last_error: row.get(8)?,
    })
}

pub(super) fn run_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Run> {
    Ok(Run {
        id: row.get(0)?,
        definition_id: row.get(1)?,
        project: row.get(2)?,
        name: row.get(3)?,
        prompt: row.get(4)?,
        policy: parse_policy(row.get_ref(5)?.as_str()?, 5)?,
        provider: parse_provider(row.get_ref(6)?.as_str()?, 6)?,
        target: parse_target(row.get_ref(7)?.as_str()?, 7)?,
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
        created_ms: row.get(17)?,
        started_ms: row.get(18)?,
    })
}

pub(super) fn run_view_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunView> {
    Ok(RunView {
        id: row.get(0)?,
        definition_id: row.get(1)?,
        project: row.get(2)?,
        name: row.get(3)?,
        provider: parse_provider(row.get_ref(4)?.as_str()?, 4)?,
        target: parse_target(row.get_ref(5)?.as_str()?, 5)?,
        model: row.get(6)?,
        effort: row.get(7)?,
        status: row.get(8)?,
        detail: row.get(9)?,
        checkout: row.get::<_, Option<String>>(10)?.map(Into::into),
        session_id: row.get(11)?,
        terminal: row.get(12)?,
        timestamp_ms: row.get(13)?,
        read: row.get(14)?,
        archived: row.get(15)?,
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

use rusqlite::{Connection, TransactionBehavior};

use super::DatabaseError;

pub(super) const CURRENT_SCHEMA_VERSION: i64 = 7;

fn schema_version(connection: &Connection) -> Result<i64, DatabaseError> {
    let version =
        connection.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?;
    if version > CURRENT_SCHEMA_VERSION {
        return Err(DatabaseError::UnsupportedSchema(version));
    }
    Ok(version)
}

pub(super) fn migrate(connection: &mut Connection) -> Result<(), DatabaseError> {
    if schema_version(connection)? == CURRENT_SCHEMA_VERSION {
        return Ok(());
    }

    // Two provider connections can open a checkout's metadata together. Recheck
    // after acquiring the write lock and publish all schema changes atomically.
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version = schema_version(&transaction)?;

    if version < 1 {
        transaction.execute_batch(
            "CREATE TABLE projects (
                path TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                is_open INTEGER NOT NULL DEFAULT 1 CHECK (is_open IN (0, 1)),
                open_order INTEGER NOT NULL DEFAULT 0,
                last_opened_at INTEGER NOT NULL,
                provider TEXT NOT NULL DEFAULT 'codex' CHECK (provider IN ('codex', 'opencode'))
             );",
        )?;
    }

    if version < 2 {
        transaction.execute_batch(
            "CREATE TABLE project_provider_state (
                project_path TEXT NOT NULL REFERENCES projects(path) ON DELETE CASCADE,
                provider TEXT NOT NULL CHECK (provider IN ('codex', 'opencode')),
                selected_session_id TEXT,
                PRIMARY KEY (project_path, provider)
             );
             CREATE TABLE sessions (
                project_path TEXT NOT NULL REFERENCES projects(path) ON DELETE CASCADE,
                provider TEXT NOT NULL CHECK (provider IN ('codex', 'opencode')),
                session_id TEXT NOT NULL,
                first_seen_at INTEGER NOT NULL,
                last_opened_at INTEGER,
                local_label TEXT,
                PRIMARY KEY (project_path, provider, session_id)
             );
             CREATE TABLE app_metadata (
                key TEXT PRIMARY KEY NOT NULL,
                value TEXT NOT NULL
             );
             CREATE INDEX sessions_recent_idx
                ON sessions(project_path, provider, last_opened_at DESC);",
        )?;
    }

    if version < 3 {
        let opened_required: bool = transaction.query_row(
            "SELECT \"notnull\" FROM pragma_table_info('sessions') WHERE name = 'last_opened_at'",
            [],
            |row| row.get(0),
        )?;
        if opened_required {
            transaction.execute_batch(
                "CREATE TABLE sessions_v3 (
                    project_path TEXT NOT NULL REFERENCES projects(path) ON DELETE CASCADE,
                    provider TEXT NOT NULL CHECK (provider IN ('codex', 'opencode')),
                    session_id TEXT NOT NULL,
                    first_seen_at INTEGER NOT NULL,
                    last_opened_at INTEGER,
                    local_label TEXT,
                    PRIMARY KEY (project_path, provider, session_id)
                 );
                 INSERT INTO sessions_v3
                    SELECT project_path, provider, session_id, first_seen_at, last_opened_at, local_label FROM sessions;
                 DROP TABLE sessions;
                 ALTER TABLE sessions_v3 RENAME TO sessions;
                 CREATE INDEX sessions_recent_idx
                    ON sessions(project_path, provider, last_opened_at DESC);",
            )?;
        }
    }
    if version < 4 {
        transaction.execute_batch(
            "ALTER TABLE projects ADD COLUMN root_path TEXT;
             ALTER TABLE projects ADD COLUMN selected_worktree_path TEXT;
             CREATE INDEX project_root_idx ON projects(root_path);",
        )?;
    }
    if version < 5 {
        transaction.execute_batch(
            "CREATE TABLE session_branches (
                project_path TEXT NOT NULL,
                provider TEXT NOT NULL CHECK (provider IN ('codex', 'opencode')),
                session_id TEXT NOT NULL,
                branch TEXT,
                PRIMARY KEY (project_path, provider, session_id)
             );",
        )?;
    }
    if version < 6 {
        transaction.execute_batch(
            "CREATE TABLE session_branch_history (
                project_path TEXT NOT NULL,
                provider TEXT NOT NULL CHECK (provider IN ('codex', 'opencode')),
                session_id TEXT NOT NULL,
                branch TEXT NOT NULL,
                PRIMARY KEY (project_path, provider, session_id, branch)
             );
             INSERT INTO session_branch_history
                SELECT project_path, provider, session_id, branch FROM session_branches
                WHERE branch IS NOT NULL;",
        )?;
    }
    if version < 7 {
        transaction.execute_batch(
            "CREATE TABLE session_branches_v7 (
                project_path TEXT NOT NULL,
                provider TEXT NOT NULL CHECK (provider IN ('codex', 'opencode', 'antigravity')),
                session_id TEXT NOT NULL,
                branch TEXT,
                PRIMARY KEY (project_path, provider, session_id)
             );
             INSERT INTO session_branches_v7
                SELECT project_path, provider, session_id, branch FROM session_branches;
             DROP TABLE session_branches;
             ALTER TABLE session_branches_v7 RENAME TO session_branches;
             CREATE TABLE session_branch_history_v7 (
                project_path TEXT NOT NULL,
                provider TEXT NOT NULL CHECK (provider IN ('codex', 'opencode', 'antigravity')),
                session_id TEXT NOT NULL,
                branch TEXT NOT NULL,
                PRIMARY KEY (project_path, provider, session_id, branch)
             );
             INSERT INTO session_branch_history_v7
                SELECT project_path, provider, session_id, branch FROM session_branch_history;
             DROP TABLE session_branch_history;
             ALTER TABLE session_branch_history_v7 RENAME TO session_branch_history;",
        )?;
    }
    transaction.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)?;
    transaction.commit()?;
    Ok(())
}

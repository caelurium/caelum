use std::path::Path;

use caelum_protocol::ProjectInfo;
use rusqlite::{params, OptionalExtension, Transaction};

use super::{
    execute_cached, require_project, text, unix_timestamp, validate_nonempty, validate_provider,
    DatabaseError, WorkspaceDatabase,
};

impl WorkspaceDatabase {
    /// Record a project as open and move it to the front of the restore order.
    pub fn remember_project(&self, project: &ProjectInfo) -> Result<(), DatabaseError> {
        let project = project.clone();
        self.transaction(move |tx| remember(tx, &project, None))
    }

    /// Keep provider metadata keyed by the checkout directory while grouping it
    /// under its original project. The caller validates Git membership first.
    pub fn remember_worktree(
        &self,
        root: &ProjectInfo,
        checkout: &ProjectInfo,
    ) -> Result<(), DatabaseError> {
        let root = root.clone();
        let checkout = checkout.clone();
        self.transaction(move |tx| {
            remember(tx, &root, None)?;
            if root.path != checkout.path {
                remember(tx, &checkout, Some(&root.path))?;
                execute_cached(
                    tx,
                    "UPDATE projects SET selected_worktree_path = ?1
                     WHERE path = ?2 AND selected_worktree_path IS NOT ?1
                     AND EXISTS(SELECT 1 FROM app_metadata WHERE key = 'active_project_path' AND value = ?1)",
                    params![checkout.path, root.path],
                )?;
            }
            Ok(())
        })
    }

    pub fn remove_worktree(&self, checkout: &str) -> Result<(), DatabaseError> {
        let checkout = checkout.to_owned();
        self.transaction(move |tx| {
            let mut active: Option<String> = tx
                .prepare_cached("SELECT value FROM app_metadata WHERE key = 'active_project_path'")?
                .query_row([], |row| row.get(0))
                .optional()?;
            // Match path components (including nested projects) before mutating
            // the table we're scanning. A string prefix would include siblings.
            let mut directories = Vec::new();
            let mut statement = tx.prepare_cached("SELECT path, root_path FROM projects")?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let path = text(row, 0)?;
                if Path::new(path).starts_with(&checkout) {
                    if active.as_deref() == Some(path) {
                        active = row.get(1)?;
                    }
                    directories.push(path.to_owned());
                }
            }
            if directories.is_empty() {
                return Ok(());
            }

            let paths = serde_json::to_string(&directories).expect("serialize checkout paths");
            execute_cached(
                tx,
                "UPDATE projects SET is_open = 0, root_path = NULL
                 WHERE path IN (SELECT value FROM json_each(?1))
                 AND (is_open = 1 OR root_path IS NOT NULL)",
                [&paths],
            )?;
            execute_cached(
                tx,
                "UPDATE projects SET selected_worktree_path = NULL
                 WHERE selected_worktree_path IN (SELECT value FROM json_each(?1))",
                [&paths],
            )?;
            write_active_path(tx, active.as_deref())
        })
    }

    /// Close a project in the restored workspace without discarding its session metadata.
    pub fn close_project(
        &self,
        path: &str,
        next_active_project_path: Option<&str>,
    ) -> Result<(), DatabaseError> {
        validate_nonempty("project path", path)?;
        let path = path.to_owned();
        let next_active_project_path = next_active_project_path.map(str::to_owned);
        self.transaction(move |tx| {
            execute_cached(
                tx,
                "UPDATE projects SET is_open = 0 WHERE is_open = 1 AND (path = ?1 OR root_path = ?1)",
                [&path],
            )?;
            set_active(tx, next_active_project_path.as_deref())
        })
    }

    pub fn set_active_project(&self, path: Option<&str>) -> Result<(), DatabaseError> {
        let path = path.map(str::to_owned);
        self.transaction(move |tx| set_active(tx, path.as_deref()))
    }

    pub fn set_provider(&self, path: &str, provider: &str) -> Result<(), DatabaseError> {
        validate_nonempty("project path", path)?;
        let provider = validate_provider(provider)?;
        let path = path.to_owned();
        self.transaction(move |tx| {
            let changed = execute_cached(
                tx,
                "UPDATE projects SET provider = ?2 WHERE path = ?1 AND provider != ?2",
                params![path, provider],
            )?;
            if changed == 0 {
                require_project(tx, &path)?;
            }
            Ok(())
        })
    }
}

fn remember(
    tx: &Transaction<'_>,
    project: &ProjectInfo,
    root: Option<&str>,
) -> Result<(), DatabaseError> {
    validate_nonempty("project path", &project.path)?;
    validate_nonempty("project name", &project.name)?;
    execute_cached(
        tx,
        "UPDATE projects SET open_order = open_order + 1 WHERE is_open = 1 AND path != ?1",
        [&project.path],
    )?;
    execute_cached(
        tx,
        "INSERT INTO projects (path, name, is_open, open_order, last_opened_at, root_path)
         VALUES (?1, ?2, 1, 0, ?3, ?4)
         ON CONFLICT(path) DO UPDATE SET name = excluded.name, is_open = 1, open_order = 0,
             last_opened_at = excluded.last_opened_at,
             root_path = COALESCE(excluded.root_path, projects.root_path)",
        params![project.path, project.name, unix_timestamp(), root],
    )?;
    execute_cached(
        tx,
        "UPDATE projects SET is_open = 1 WHERE root_path = ?1 AND is_open = 0",
        [&project.path],
    )?;
    Ok(())
}

fn set_active(tx: &Transaction<'_>, path: Option<&str>) -> Result<(), DatabaseError> {
    if let Some(path) = path {
        validate_nonempty("project path", path)?;
        let root: String = tx
            .prepare_cached(
                "SELECT COALESCE(root_path, path) FROM projects WHERE path = ?1 AND is_open = 1",
            )?
            .query_row([path], |row| row.get(0))
            .optional()?
            .ok_or_else(|| DatabaseError::UnknownProject(path.to_owned()))?;
        execute_cached(
            tx,
            "UPDATE projects SET selected_worktree_path = ?1
             WHERE path = ?2 AND selected_worktree_path IS NOT ?1",
            params![path, root],
        )?;
    }
    write_active_path(tx, path)
}

fn write_active_path(tx: &Transaction<'_>, path: Option<&str>) -> Result<(), DatabaseError> {
    if let Some(path) = path {
        execute_cached(
            tx,
            "INSERT INTO app_metadata (key, value) VALUES ('active_project_path', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE value != excluded.value",
            [path],
        )?;
    } else {
        execute_cached(
            tx,
            "DELETE FROM app_metadata WHERE key = 'active_project_path'",
            [],
        )?;
    }
    Ok(())
}

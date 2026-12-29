use std::collections::HashMap;

use caelum_protocol::{PersistedProject, ProjectInfo, WorkspaceSnapshot};
use rusqlite::Transaction;

use super::{text, validate_provider, DatabaseError, WorkspaceDatabase};

impl WorkspaceDatabase {
    pub fn restore(&self) -> Result<WorkspaceSnapshot, DatabaseError> {
        self.transaction(restore)
    }
}

fn restore(tx: &Transaction<'_>) -> Result<WorkspaceSnapshot, DatabaseError> {
    let mut projects = Vec::new();
    let mut active_project_path = None;
    // Use the same read snapshot for all three queries. The rowid associates
    // selections and sessions without copying a project path for every session.
    let mut indices = HashMap::new();
    let mut statement = tx.prepare_cached(
        "SELECT rowid, path, name, provider, root_path, selected_worktree_path,
                path IS (SELECT value FROM app_metadata WHERE key = 'active_project_path')
         FROM projects WHERE is_open = 1
         ORDER BY open_order ASC, last_opened_at DESC, path ASC",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(1)?;
        let provider: String = row.get(3)?;
        validate_provider(&provider)?;
        if row.get::<_, bool>(6)? {
            active_project_path = Some(path.clone());
        }
        indices.insert(row.get::<_, i64>(0)?, projects.len());
        projects.push(PersistedProject {
            project: ProjectInfo {
                path,
                name: row.get(2)?,
            },
            provider,
            root_path: row.get(4)?,
            selected_worktree_path: row.get(5)?,
            codex_session_id: None,
            opencode_session_id: None,
            codex_session_ids: Vec::new(),
            opencode_session_ids: Vec::new(),
        });
    }

    let mut statement = tx.prepare_cached(
        "SELECT p.rowid, s.provider, s.selected_session_id
         FROM projects p JOIN project_provider_state s ON s.project_path = p.path
         WHERE p.is_open = 1",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let project_id: i64 = row.get(0)?;
        let project = &mut projects[indices[&project_id]];
        match text(row, 1)? {
            "codex" => project.codex_session_id = row.get(2)?,
            "opencode" => project.opencode_session_id = row.get(2)?,
            other => return Err(DatabaseError::UnsupportedProvider(other.to_owned())),
        }
    }

    let mut statement = tx.prepare_cached(
        "SELECT p.rowid, s.provider, s.session_id
         FROM projects p JOIN sessions s ON s.project_path = p.path
         WHERE p.is_open = 1
         ORDER BY p.rowid, s.provider, COALESCE(s.last_opened_at, 0) DESC,
                  s.first_seen_at DESC, s.session_id ASC",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let project_id: i64 = row.get(0)?;
        let project = &mut projects[indices[&project_id]];
        match text(row, 1)? {
            "codex" => project.codex_session_ids.push(row.get(2)?),
            "opencode" => project.opencode_session_ids.push(row.get(2)?),
            other => return Err(DatabaseError::UnsupportedProvider(other.to_owned())),
        }
    }

    Ok(WorkspaceSnapshot {
        projects,
        active_project_path,
    })
}

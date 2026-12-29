use rusqlite::params;

use super::{
    execute_cached, validate_nonempty, validate_provider, DatabaseError, SessionBranchHistory,
    WorkspaceDatabase,
};

impl WorkspaceDatabase {
    /// Branches observed while a session executes survive listing, archive/undo,
    /// and app restarts. A stored NULL means an observed detached HEAD.
    pub fn session_branch(
        &self,
        path: &str,
        provider: &str,
        session_id: &str,
    ) -> Result<Option<SessionBranchHistory>, DatabaseError> {
        let provider = branch_provider(provider)?;
        let path = path.to_owned();
        let session_id = session_id.to_owned();
        self.call(move |connection| {
            // A detached session can have no history yet. Keep its current row
            // distinct from a session we have never observed.
            let mut statement = connection.prepare_cached(
                "SELECT current.branch, history.branch
                 FROM session_branches AS current
                 LEFT JOIN session_branch_history AS history USING (project_path, provider, session_id)
                 WHERE current.project_path = ?1 AND current.provider = ?2 AND current.session_id = ?3
                 ORDER BY history.rowid",
            )?;
            let mut rows = statement.query(params![path, provider, session_id])?;
            let Some(first) = rows.next()? else {
                return Ok(None);
            };
            let branch = first.get(0)?;
            let mut branches = Vec::new();
            if let Some(name) = first.get::<_, Option<String>>(1)? {
                branches.push(name);
                while let Some(row) = rows.next()? {
                    branches.push(row.get(1)?);
                }
            }
            Ok(Some(SessionBranchHistory { branch, branches }))
        })
    }

    pub fn record_session_branch(
        &self,
        path: &str,
        provider: &str,
        session_id: &str,
        branch: Option<&str>,
    ) -> Result<(), DatabaseError> {
        validate_nonempty("project path", path)?;
        let provider = branch_provider(provider)?;
        validate_nonempty("session ID", session_id)?;
        let path = path.to_owned();
        let session_id = session_id.to_owned();
        let branch = branch.map(str::to_owned);
        self.transaction(move |tx| {
            let values = params![path, provider, session_id, branch];
            let changed = execute_cached(
                tx,
                "INSERT INTO session_branches (project_path, provider, session_id, branch)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(project_path, provider, session_id) DO UPDATE SET branch = excluded.branch
                 WHERE branch IS NOT excluded.branch",
                values,
            )?;
            if changed != 0 && branch.is_some() {
                execute_cached(
                    tx,
                    "INSERT INTO session_branch_history (project_path, provider, session_id, branch)
                     VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
                    values,
                )?;
            }
            Ok(())
        })
    }
}

fn branch_provider(provider: &str) -> Result<&'static str, DatabaseError> {
    match provider {
        "antigravity" => Ok("antigravity"),
        _ => validate_provider(provider),
    }
}

use rusqlite::params;

use super::{
    execute_cached, require_project, unix_timestamp, validate_nonempty, validate_provider,
    DatabaseError, WorkspaceDatabase,
};

impl WorkspaceDatabase {
    pub fn select_session(
        &self,
        path: &str,
        provider: &str,
        session_id: Option<&str>,
    ) -> Result<(), DatabaseError> {
        validate_nonempty("project path", path)?;
        let provider = validate_provider(provider)?;
        if let Some(id) = session_id {
            validate_session_id(id)?;
        }

        let path = path.to_owned();
        let session_id = session_id.map(str::to_owned);
        self.transaction(move |tx| {
            require_project(tx, &path)?;
            execute_cached(
                tx,
                "INSERT INTO project_provider_state (project_path, provider, selected_session_id)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(project_path, provider) DO UPDATE SET
                     selected_session_id = excluded.selected_session_id
                 WHERE selected_session_id IS NOT excluded.selected_session_id",
                params![path, provider, session_id],
            )?;

            if let Some(id) = session_id {
                execute_cached(
                    tx,
                    "INSERT INTO sessions (project_path, provider, session_id, first_seen_at, last_opened_at)
                     VALUES (?1, ?2, ?3, ?4, ?4)
                     ON CONFLICT(project_path, provider, session_id) DO UPDATE SET
                         last_opened_at = excluded.last_opened_at
                     WHERE last_opened_at IS NOT excluded.last_opened_at",
                    params![path, provider, id, unix_timestamp()],
                )?;
            }
            Ok(())
        })
    }

    /// Forget one archived session and clear its selection atomically.
    pub fn remove_session(
        &self,
        path: &str,
        provider: &str,
        session_id: &str,
    ) -> Result<(), DatabaseError> {
        validate_nonempty("project path", path)?;
        let provider = validate_provider(provider)?;
        validate_nonempty("session ID", session_id)?;
        let path = path.to_owned();
        let session_id = session_id.to_owned();
        self.transaction(move |tx| {
            let values = params![path, provider, session_id];
            execute_cached(
                tx,
                "DELETE FROM sessions WHERE project_path = ?1 AND provider = ?2 AND session_id = ?3",
                values,
            )?;
            execute_cached(
                tx,
                "UPDATE project_provider_state SET selected_session_id = NULL
                 WHERE project_path = ?1 AND provider = ?2 AND selected_session_id = ?3",
                values,
            )?;
            Ok(())
        })
    }

    /// Record provider-owned session identifiers without copying provider history or content.
    pub fn sync_sessions(
        &self,
        path: &str,
        provider: &str,
        session_ids: &[String],
    ) -> Result<(), DatabaseError> {
        validate_nonempty("project path", path)?;
        let provider = validate_provider(provider)?;
        for id in session_ids {
            validate_session_id(id)?;
        }

        let path = path.to_owned();
        // A single array parameter keeps both statements reusable for lists of
        // any length. EXCEPT deduplicates incoming IDs and preserves retained rows.
        let ids = (!session_ids.is_empty())
            .then(|| serde_json::to_string(session_ids).expect("serialize session IDs"));
        self.transaction(move |tx| {
            require_project(tx, &path)?;
            execute_cached(
                tx,
                "DELETE FROM sessions WHERE project_path = ?1 AND provider = ?2
                 AND session_id NOT IN (SELECT value FROM json_each(?3))",
                params![path, provider, ids],
            )?;
            if let Some(ids) = ids {
                execute_cached(
                    tx,
                    "INSERT INTO sessions (project_path, provider, session_id, first_seen_at)
                     SELECT ?1, ?2, value, ?4 FROM (
                         SELECT value FROM json_each(?3)
                         EXCEPT
                         SELECT session_id FROM sessions WHERE project_path = ?1 AND provider = ?2
                     )",
                    params![path, provider, ids, unix_timestamp()],
                )?;
            }
            Ok(())
        })
    }
}

fn validate_session_id(id: &str) -> Result<(), DatabaseError> {
    validate_nonempty("session ID", id)?;
    if id.len() > 1024 {
        return Err(DatabaseError::InvalidValue("session ID is too long"));
    }
    Ok(())
}

use rusqlite::{params, OptionalExtension};
use uuid::Uuid;

use super::{records::run_view_from_row, runs::prune_runs, Store};
use crate::automations::model::RunView;

impl Store {
    pub fn runs(&self, project: &str) -> Result<Vec<RunView>, String> {
        // Don't load prompts or let a queued burst hide running work or results.
        // Reverse traversal of the inbox index also breaks ties by descending rowid.
        let mut statement = self
            .connection
            .prepare_cached(
                "SELECT id, definition_id, project, name, provider, target, model, effort,
                        status, detail, checkout, session_id, terminal,
                        COALESCE(finished_ms, created_ms), seen, archived
                 FROM automation_runs WHERE project = ?1
                 ORDER BY status != 'queued' DESC, COALESCE(finished_ms, created_ms) DESC,
                          rowid DESC LIMIT 400",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([project], run_view_from_row)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    pub fn cancel(&mut self, id: &str, now: i64) -> Result<(), String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let definition: Option<String> = tx
            .query_row(
                "UPDATE automation_runs
                 SET status = 'cancelled', detail = 'Cancelled', terminal = 1, finished_ms = ?2
                 WHERE id = ?1 AND terminal = 0 RETURNING definition_id",
                (id, now),
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(definition) = definition {
            prune_runs(&tx, &definition)?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn mark(&self, id: &str, read: bool, archived: bool) -> Result<(), String> {
        self.connection.execute(
            "UPDATE automation_runs SET seen = ?2, archived = ?3 WHERE id = ?1 AND terminal = 1",
            params![id, read, archived],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn retry(&self, id: &str, now: i64) -> Result<(), String> {
        let count = self.connection.execute(
            "INSERT INTO automation_runs (id, definition_id, project, name, prompt, policy, provider,
                target, model, effort, repository, pull_request, trigger, base_oid, status, detail, manual, created_ms)
             SELECT ?2, definition_id, project, name, prompt, policy, provider, target, model, effort,
                repository, pull_request, trigger, base_oid, 'queued', 'Retry queued', 1, ?3
             FROM automation_runs WHERE id = ?1 AND status = 'failed'",
            params![id, format!("run-{}", Uuid::new_v4()), now],
        ).map_err(|e| e.to_string())?;
        if count == 0 {
            return Err("This failed run is no longer available.".into());
        }
        Ok(())
    }
}

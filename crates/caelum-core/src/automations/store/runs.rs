//! Run admission, deadlines, completion and bounded terminal history.

use std::path::Path;

use rusqlite::{params, OptionalExtension, Transaction};

use super::{
    records::{run_from_row, RUN_COLUMNS},
    Store,
};
use crate::automations::model::{
    bounded, Run, MAX_DETAIL_BYTES, MAX_RUNS_PER_DEFINITION, MAX_TERMINAL_RUNS, STATUS_FAILED,
    STATUS_QUEUED, STATUS_RUNNING, STATUS_SUCCEEDED,
};

impl Store {
    pub fn next_running_deadline(&self, deadline_ms: i64) -> Result<Option<i64>, String> {
        self.connection
            .prepare_cached(
                "SELECT MIN(COALESCE(started_ms, created_ms)) FROM automation_runs
                 WHERE status = ?1",
            )
            .and_then(|mut stmt| {
                stmt.query_row([STATUS_RUNNING], |row| row.get::<_, Option<i64>>(0))
            })
            .map(|value| value.map(|started| started.saturating_add(deadline_ms)))
            .map_err(|e| e.to_string())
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
                .prepare_cached(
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
        if global_limit == 0 || definition_limit == 0 {
            return Ok(None);
        }
        // All events in one poll share a timestamp. Break ties in insertion order
        // and skip saturated definitions before looking up their pause state.
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let run = tx
            .prepare_cached(&format!(
                "UPDATE automation_runs SET status = ?2, started_ms = ?3, detail = 'Running.'
                 WHERE rowid = (
                     SELECT run.rowid FROM automation_runs AS run
                     WHERE run.status = ?1 AND run.terminal = 0
                       AND (SELECT COUNT(*) FROM automation_runs WHERE status = ?2) < ?4
                       AND run.definition_id NOT IN (
                           SELECT definition_id FROM automation_runs WHERE status = ?2
                           GROUP BY definition_id HAVING COUNT(*) >= ?5)
                       AND (run.manual = 1 OR EXISTS(
                           SELECT 1 FROM automation_definitions AS definition
                           WHERE definition.id = run.definition_id AND definition.paused = 0))
                     ORDER BY run.created_ms, run.rowid LIMIT 1
                 ) RETURNING {RUN_COLUMNS}"
            ))
            .map_err(|e| e.to_string())?
            .query_row(
                params![
                    STATUS_QUEUED,
                    STATUS_RUNNING,
                    now,
                    global_limit,
                    definition_limit
                ],
                run_from_row,
            )
            .optional()
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(run)
    }

    pub fn finish_run(
        &mut self,
        run_id: &str,
        result: Result<String, String>,
        checkout: Option<&Path>,
        session_id: Option<&str>,
        now: i64,
    ) -> Result<bool, String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let checkout = checkout.map(Path::to_string_lossy);
        let (status, detail) = match result {
            Ok(detail) => (STATUS_SUCCEEDED, detail),
            Err(detail) => (STATUS_FAILED, detail),
        };
        let definition: Option<String> = tx
            .query_row(
                "UPDATE automation_runs
                 SET status = ?2, detail = ?3, checkout = COALESCE(?4, checkout),
                     session_id = COALESCE(?5, session_id), terminal = 1, finished_ms = ?6
                 WHERE id = ?1 AND status = ?7 RETURNING definition_id",
                params![
                    run_id,
                    status,
                    bounded(&detail, MAX_DETAIL_BYTES),
                    checkout,
                    session_id,
                    now,
                    STATUS_RUNNING
                ],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(id) = &definition {
            prune_runs(&tx, id)?;
        } else if checkout.is_some() || session_id.is_some() {
            // A deadline or restart may have finished this attempt already.
            // Keep its terminal status but retain artifact links from the worker.
            tx.execute(
                "UPDATE automation_runs
                 SET checkout = COALESCE(?2, checkout), session_id = COALESCE(?3, session_id)
                 WHERE id = ?1 AND terminal = 1",
                (run_id, checkout, session_id),
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(definition.is_some())
    }
}

// Only terminal transitions grow history. Both subqueries walk partial indexes
// newest first, collecting only the excess rowids for deletion.
pub(super) fn prune_runs(tx: &Transaction<'_>, definition_id: &str) -> Result<(), String> {
    tx.prepare_cached(
        "DELETE FROM automation_runs WHERE rowid IN (
             SELECT rowid FROM automation_runs WHERE definition_id = ?1 AND terminal = 1
             ORDER BY finished_ms DESC, rowid DESC LIMIT -1 OFFSET ?2
         )",
    )
    .and_then(|mut stmt| stmt.execute((definition_id, MAX_RUNS_PER_DEFINITION)))
    .map_err(|e| e.to_string())?;
    tx.prepare_cached(
        "DELETE FROM automation_runs WHERE rowid IN (
             SELECT rowid FROM automation_runs WHERE terminal = 1
             ORDER BY finished_ms DESC, rowid DESC LIMIT -1 OFFSET ?1
         )",
    )
    .and_then(|mut stmt| stmt.execute([MAX_TERMINAL_RUNS]))
    .map(|_| ())
    .map_err(|e| e.to_string())
}

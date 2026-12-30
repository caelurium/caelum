//! Queue runs and advance their schedule or poll cursor in the same transaction.

use rusqlite::{params, Transaction};
use uuid::Uuid;

use super::{
    records::{insert_run, prune_events, prune_runs},
    Store,
};
use crate::automations::model::{bounded, Definition, Occurrence, Run, MAX_CONTEXT_BYTES};

impl Store {
    pub fn enqueue_manual(&mut self, definition: &Definition, now: i64) -> Result<Run, String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let run = insert_run(&tx, definition, run_id(), None, now)?;
        prune_runs(&tx, &definition.id)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(run)
    }

    pub fn fire_cron(
        &mut self,
        definition: &mut Definition,
        due_ms: i64,
        next_due_ms: i64,
        now: i64,
    ) -> Result<(), String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let event = Occurrence {
            key: format!("cron:{due_ms}"),
            at_ms: due_ms,
            context: String::new(),
            repository: None,
            pull_request: None,
            base_oid: None,
        };
        record_event(&tx, definition, &event, now)?;
        tx.execute(
            "UPDATE automation_definitions
             SET next_due_ms = ?2, updated_ms = ?3, last_error = NULL WHERE id = ?1",
            params![definition.id, next_due_ms, now],
        )
        .map_err(|e| e.to_string())?;
        commit_events(tx, definition, now)?;
        definition.next_due_ms = Some(next_due_ms);
        Ok(())
    }

    pub fn ingest_events(
        &mut self,
        definition: &mut Definition,
        events: &[Occurrence],
        poll_started_ms: i64,
        now: i64,
    ) -> Result<(), String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let mut cursor = definition
            .cursor_ms
            .unwrap_or(poll_started_ms)
            .max(poll_started_ms);
        for event in events {
            cursor = cursor.max(event.at_ms);
            record_event(&tx, definition, event, now)?;
        }
        tx.execute(
            "UPDATE automation_definitions
             SET cursor_ms = ?2, cursor_initialized = 1, updated_ms = ?3, last_error = NULL
             WHERE id = ?1",
            params![definition.id, cursor, now],
        )
        .map_err(|e| e.to_string())?;
        commit_events(tx, definition, now)?;
        definition.cursor_ms = Some(cursor);
        definition.cursor_initialized = true;
        Ok(())
    }
}

fn run_id() -> String {
    format!("run-{}", Uuid::new_v4())
}

/// A paused occurrence is consumed without a run; a duplicate keeps its original link.
fn record_event(
    tx: &Transaction<'_>,
    definition: &Definition,
    event: &Occurrence,
    now: i64,
) -> Result<(), String> {
    let id = (!definition.paused).then(run_id);
    let inserted = tx
        .execute(
            "INSERT OR IGNORE INTO automation_events
             (definition_id, project, key, at_ms, context, repository, pull_request,
              base_oid, state, run_id, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'consumed', ?9, ?10)",
            params![
                definition.id,
                definition.project,
                event.key,
                event.at_ms,
                bounded(&event.context, MAX_CONTEXT_BYTES),
                event.repository,
                event.pull_request.map(|n| n as i64),
                event.base_oid,
                id,
                now
            ],
        )
        .map_err(|e| e.to_string())?;
    if let (1, Some(id)) = (inserted, id) {
        insert_run(tx, definition, id, Some(event), now)?;
    }
    Ok(())
}

// Publish the new state to the scheduler only after the entire batch commits.
fn commit_events(tx: Transaction<'_>, definition: &mut Definition, now: i64) -> Result<(), String> {
    prune_events(&tx, &definition.id)?;
    prune_runs(&tx, &definition.id)?;
    tx.commit().map_err(|e| e.to_string())?;
    definition.updated_ms = now;
    definition.last_error = None;
    Ok(())
}

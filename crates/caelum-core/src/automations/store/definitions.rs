use rusqlite::{params, OptionalExtension, Transaction};
use uuid::Uuid;

use super::{
    records::{definition_from_row, DEFINITION_COLUMNS},
    Store,
};
use crate::automations::model::{
    bounded, AutomationSpec, Definition, MAX_AUTOMATIONS_PER_PROJECT, MAX_DETAIL_BYTES,
    STATUS_QUEUED,
};

impl Store {
    pub fn all_definitions(&self) -> Result<Vec<Definition>, String> {
        let mut statement = self
            .connection
            .prepare_cached(&format!(
                "SELECT {DEFINITION_COLUMNS} FROM automation_definitions
                 ORDER BY project, created_ms, id"
            ))
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], definition_from_row)
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    pub fn definition(&self, id: &str) -> Result<Option<Definition>, String> {
        self.connection
            .query_row(
                &format!("SELECT {DEFINITION_COLUMNS} FROM automation_definitions WHERE id = ?1"),
                [id],
                definition_from_row,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn save_definition(
        &mut self,
        project: &str,
        id: Option<&str>,
        spec: AutomationSpec,
        next_due_ms: Option<i64>,
        now: i64,
    ) -> Result<Definition, String> {
        spec.validate()?;
        let json = serde_json::to_string(&spec).map_err(|e| e.to_string())?;
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let event = spec.trigger.is_event();
        let id = if let Some(id) = id {
            let (old_json, initialized): (String, bool) = tx
                .query_row(
                    "SELECT spec, cursor_initialized FROM automation_definitions
                     WHERE id = ?1 AND project = ?2",
                    (id, project),
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?
                .ok_or("Automation no longer exists.")?;
            let old_spec: AutomationSpec = serde_json::from_str(&old_json)
                .map_err(|error| format!("Saved automation is invalid: {error}"))?;
            let changed = old_spec.trigger != spec.trigger;
            let baseline = (event && (changed || !initialized)).then_some(now);
            tx.execute(
                "UPDATE automation_definitions
                 SET spec = ?2, next_due_ms = ?3, cursor_ms = COALESCE(?4, cursor_ms),
                     cursor_initialized = CASE WHEN ?4 IS NULL THEN cursor_initialized ELSE 1 END,
                     event_floor_ms = CASE WHEN ?5 THEN COALESCE(?4, event_floor_ms) END,
                     updated_ms = ?6, last_error = NULL
                 WHERE id = ?1",
                params![id, json, next_due_ms, baseline, event, now],
            )
            .map_err(|e| e.to_string())?;
            if changed {
                clear_scheduled_runs(&tx, id)?;
                tx.execute(
                    "DELETE FROM automation_events WHERE definition_id = ?1",
                    [id],
                )
                .map_err(|e| e.to_string())?;
            }
            id.to_owned()
        } else {
            let count: usize = tx
                .query_row(
                    "SELECT COUNT(*) FROM automation_definitions WHERE project = ?1",
                    [project],
                    |row| row.get(0),
                )
                .map_err(|e| e.to_string())?;
            if count >= MAX_AUTOMATIONS_PER_PROJECT {
                return Err(format!(
                    "A project can have at most {MAX_AUTOMATIONS_PER_PROJECT} automations."
                ));
            }
            let id = format!("automation-{}", Uuid::new_v4());
            tx.execute(
                "INSERT INTO automation_definitions
                 (id, project, spec, paused, next_due_ms, cursor_ms, cursor_initialized,
                  event_floor_ms, created_ms, updated_ms)
                 VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?5, ?7, ?7)",
                params![
                    id,
                    project,
                    json,
                    next_due_ms,
                    event.then_some(now),
                    event,
                    now
                ],
            )
            .map_err(|e| e.to_string())?;
            id
        };
        tx.commit().map_err(|e| e.to_string())?;
        self.definition(&id)?
            .ok_or_else(|| "Saved automation could not be read back.".to_owned())
    }

    pub fn set_paused(
        &mut self,
        project: &str,
        id: &str,
        paused: bool,
        next_due_ms: Option<i64>,
        cursor_baseline_ms: Option<i64>,
        now: i64,
    ) -> Result<Definition, String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let changed = tx
            .execute(
                "UPDATE automation_definitions
                 SET paused = ?3, next_due_ms = ?4, cursor_ms = COALESCE(?5, cursor_ms),
                     cursor_initialized = CASE WHEN ?5 IS NULL THEN cursor_initialized ELSE 1 END,
                     event_floor_ms = COALESCE(?5, event_floor_ms),
                     updated_ms = ?6, last_error = NULL
                 WHERE id = ?1 AND project = ?2",
                params![id, project, paused, next_due_ms, cursor_baseline_ms, now],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err("Automation no longer exists.".into());
        }
        if paused {
            clear_scheduled_runs(&tx, id)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.definition(id)?
            .ok_or_else(|| "Automation no longer exists.".to_owned())
    }

    pub fn delete_definition(&mut self, project: &str, id: &str) -> Result<bool, String> {
        self.connection
            .execute(
                "DELETE FROM automation_definitions WHERE id = ?1 AND project = ?2",
                (id, project),
            )
            .map(|changed| changed > 0)
            .map_err(|e| e.to_string())
    }

    pub fn set_last_error(&mut self, id: &str, error: &str) -> Result<(), String> {
        self.connection
            .execute(
                "UPDATE automation_definitions SET last_error = ?2 WHERE id = ?1",
                (id, bounded(error, MAX_DETAIL_BYTES)),
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn update_schedule(
        &mut self,
        id: &str,
        next_due_ms: Option<i64>,
        now: i64,
    ) -> Result<(), String> {
        self.connection
            .execute(
                "UPDATE automation_definitions
                 SET next_due_ms = ?2, last_error = NULL, updated_ms = ?3 WHERE id = ?1",
                (id, next_due_ms, now),
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn initialize_cursor(&mut self, id: &str, baseline_ms: i64) -> Result<(), String> {
        self.connection
            .execute(
                "UPDATE automation_definitions
                 SET cursor_ms = ?2, cursor_initialized = 1, event_floor_ms = ?2 WHERE id = ?1",
                (id, baseline_ms),
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

fn clear_scheduled_runs(tx: &Transaction<'_>, id: &str) -> Result<(), String> {
    tx.execute(
        "DELETE FROM automation_runs WHERE definition_id = ?1 AND status = ?2 AND manual = 0",
        (id, STATUS_QUEUED),
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

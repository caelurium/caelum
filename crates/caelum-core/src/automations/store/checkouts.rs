use rusqlite::{params, OptionalExtension};

use super::Store;
use crate::automations::retention::Record;

impl Store {
    pub(crate) fn retain_checkout(&self, record: &Record) -> Result<(), String> {
        let identity = record
            .identity
            .as_ref()
            .ok_or("Missing checkout identity.")?;
        let root = record.root.to_str().ok_or("Invalid checkout path.")?;
        self.connection.execute(
            "INSERT INTO automation_checkouts (run_id, definition_id, project, name, root, identity)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![record.id, record.definition, record.project, record.name, root,
                    serde_json::to_string(identity).map_err(|e| e.to_string())?],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(crate) fn link_session(&self, run: &str, session: &str) -> Result<(), String> {
        self.connection
            .execute(
                "UPDATE automation_checkouts SET session_id = ?2 WHERE run_id = ?1",
                (run, session),
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(crate) fn has_active_run(&self, definition: &str) -> Result<bool, String> {
        self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM automation_runs WHERE definition_id = ?1 AND terminal = 0)",
            [definition], |row| row.get(0)
        ).map_err(|e| e.to_string())
    }

    pub(crate) fn retained(&self) -> Result<Vec<Record>, String> {
        let mut query = self.connection.prepare(
            "SELECT c.run_id, c.definition_id, c.project, c.name, c.root, c.identity, c.session_id,
                    r.id IS NULL, EXISTS(SELECT 1 FROM automation_runs a
                      WHERE a.definition_id = c.definition_id AND a.terminal = 0)
             FROM automation_checkouts c LEFT JOIN automation_runs r ON r.id = c.run_id
             ORDER BY c.project, c.definition_id, c.run_id"
        ).map_err(|e| e.to_string())?;
        let rows = query
            .query_map([], |row| {
                Ok(Record {
                    id: row.get(0)?,
                    definition: row.get(1)?,
                    project: row.get(2)?,
                    name: row.get(3)?,
                    root: row.get::<_, String>(4)?.into(),
                    identity: row
                        .get::<_, Option<String>>(5)?
                        .and_then(|s| serde_json::from_str(&s).ok()),
                    session: row.get(6)?,
                    orphan: row.get(7)?,
                    active: row.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    pub(crate) fn forget_checkouts(&mut self, removed: &[String]) -> Result<(), String> {
        if removed.is_empty() {
            return Ok(());
        }
        let ids = serde_json::to_string(removed).map_err(|e| e.to_string())?;
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE automation_runs SET checkout = NULL
             WHERE id IN (SELECT value FROM json_each(?1))",
            [&ids],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM automation_checkouts
             WHERE run_id IN (SELECT value FROM json_each(?1))",
            [&ids],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub(crate) fn automatic_cleanup(&self) -> Result<bool, String> {
        self.connection
            .query_row(
                "SELECT value FROM automation_meta WHERE key = 'cleanup_orphans'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map(|v| v.as_deref() == Some("1"))
            .map_err(|e| e.to_string())
    }

    pub(crate) fn set_automatic_cleanup(&self, enabled: bool) -> Result<(), String> {
        self.connection.execute(
            "INSERT OR REPLACE INTO automation_meta (key, value) VALUES ('cleanup_orphans', ?1)",
            [if enabled { "1" } else { "0" }]
        ).map_err(|e| e.to_string())?;
        Ok(())
    }
}

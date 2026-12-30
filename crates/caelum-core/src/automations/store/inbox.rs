use super::{bounded, params, prune_runs, OptionalExtension, Store, Uuid, MAX_DETAIL_BYTES};

pub(super) fn deadline_detail(deadline_ms: i64) -> String {
    format!("Run exceeded its {} minute deadline.", deadline_ms / 60_000)
}

impl Store {
    pub fn record_deadline_cleanup(
        &self,
        id: &str,
        deadline_ms: i64,
        cleanup: &str,
    ) -> Result<(), String> {
        let deadline = deadline_detail(deadline_ms);
        let detail = bounded(&format!("{deadline}\n\n{cleanup}"), MAX_DETAIL_BYTES);
        self.connection.execute(
            "UPDATE automation_runs SET detail = ?3
             WHERE id = ?1 AND terminal = 1 AND status = 'failed' AND target = 'fresh_vm' AND detail = ?2",
            params![id, deadline, detail],
        ).map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn cancel(&mut self, id: &str, now: i64) -> Result<(), String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let definition:Option<String>=tx.query_row(
            "UPDATE automation_runs SET status='cancelled', detail='Cancelled', terminal=1, finished_ms=?2
             WHERE id=?1 AND terminal=0 RETURNING definition_id",params![id,now],|r|r.get(0)
        ).optional().map_err(|e|e.to_string())?;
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

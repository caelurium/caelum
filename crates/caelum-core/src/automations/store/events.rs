//! Queue work and advance the corresponding schedule or poll cursor atomically.

use rusqlite::{params, Transaction};
use uuid::Uuid;

use super::Store;
use crate::automations::model::{
    bounded, prompt_with_context, Definition, Occurrence, Policy, Run, Trigger, MAX_CONTEXT_BYTES,
    MAX_EVENT_LEDGER, STATUS_QUEUED,
};

impl Store {
    pub fn enqueue_manual(&mut self, definition: &Definition, now: i64) -> Result<Run, String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let run = insert_run(&tx, definition, run_id(), None, now).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(run)
    }

    pub fn fire_cron(
        &mut self,
        definition: &Definition,
        due_ms: i64,
        next_due_ms: Option<i64>,
        now: i64,
    ) -> Result<Option<Run>, String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let event = Occurrence {
            key: format!("cron:{due_ms}"),
            at_ms: due_ms,
            context: String::new(),
            repository: None,
            pull_request: None,
            base_oid: None,
        };
        let (inserted, run) =
            record_event(&tx, definition, &event, now).map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE automation_definitions
             SET next_due_ms = ?2, updated_ms = ?3, last_error = NULL WHERE id = ?1",
            (&definition.id, next_due_ms, now),
        )
        .map_err(|e| e.to_string())?;
        if inserted {
            prune_events(&tx, &definition.id)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(run)
    }

    /// Return the number of new queued runs. Only the committed cursor is visible
    /// to the next poll, even if a later event in the batch failed to persist.
    pub fn ingest_events(
        &mut self,
        definition: &mut Definition,
        events: &[Occurrence],
        poll_started_ms: i64,
        now: i64,
    ) -> Result<usize, String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        let mut cursor = definition
            .cursor_ms
            .unwrap_or(poll_started_ms)
            .max(poll_started_ms);
        let mut inserted = false;
        let mut queued = 0;
        for event in events {
            cursor = cursor.max(event.at_ms);
            let (new, run) =
                record_event(&tx, definition, event, now).map_err(|e| e.to_string())?;
            inserted |= new;
            queued += usize::from(run.is_some());
        }
        tx.prepare_cached(
            "UPDATE automation_definitions
             SET cursor_ms = ?2, cursor_initialized = 1, updated_ms = ?3, last_error = NULL
             WHERE id = ?1",
        )
        .and_then(|mut stmt| stmt.execute((&definition.id, cursor, now)))
        .map_err(|e| e.to_string())?;
        if inserted {
            prune_events(&tx, &definition.id)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        definition.cursor_ms = Some(cursor);
        definition.cursor_initialized = true;
        definition.last_error = None;
        Ok(queued)
    }
}

fn run_id() -> String {
    format!("run-{}", Uuid::new_v4())
}

/// A paused occurrence still enters the deduplication ledger, without a run.
fn record_event(
    tx: &Transaction<'_>,
    definition: &Definition,
    event: &Occurrence,
    now: i64,
) -> rusqlite::Result<(bool, Option<Run>)> {
    let id = (!definition.paused).then(run_id);
    let inserted = tx
        .prepare_cached(
            "INSERT OR IGNORE INTO automation_events
             (definition_id, project, key, at_ms, context, repository, pull_request,
              base_oid, state, run_id, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'consumed', ?9, ?10)",
        )?
        .execute(params![
            definition.id,
            definition.project,
            event.key,
            event.at_ms,
            bounded(&event.context, MAX_CONTEXT_BYTES),
            event.repository,
            event.pull_request.map(|number| number as i64),
            event.base_oid,
            id,
            now,
        ])?;
    if inserted == 0 {
        return Ok((false, None));
    }
    let run = id
        .map(|id| insert_run(tx, definition, id, Some(event), now))
        .transpose()?;
    Ok((true, run))
}

fn insert_run(
    tx: &Transaction<'_>,
    definition: &Definition,
    id: String,
    event: Option<&Occurrence>,
    now: i64,
) -> rusqlite::Result<Run> {
    let spec = &definition.spec;
    let run = Run {
        id,
        definition_id: definition.id.clone(),
        project: definition.project.clone(),
        name: spec.name.clone(),
        prompt: prompt_with_context(
            &spec.prompt,
            event.map_or("", |event| &event.context),
            &spec.name,
            &spec.trigger,
            &definition.project,
        ),
        policy: spec.policy,
        provider: spec.provider,
        target: spec.target,
        model: spec.model.clone(),
        effort: spec.effort.clone(),
        repository: event.and_then(|event| event.repository.clone()),
        pull_request: event.and_then(|event| event.pull_request),
        trigger: if event.is_some() {
            spec.trigger.label()
        } else {
            Trigger::Manual.label()
        },
        event_key: event.map(|event| event.key.clone()),
        base_oid: event.and_then(|event| event.base_oid.clone()),
        status: STATUS_QUEUED.into(),
        detail: "Waiting for an available run slot.".into(),
        created_ms: now,
        started_ms: None,
    };
    let policy = match run.policy {
        Policy::ReadOnly => "read_only",
        Policy::WorktreeWrite => "worktree_write",
    };
    let mut insert = tx.prepare_cached(
        "INSERT INTO automation_runs
         (id, definition_id, project, name, prompt, policy, provider, target, model, effort,
          repository, pull_request, trigger, event_key, base_oid, status, detail, terminal,
          manual, created_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                 ?17, 0, ?18, ?19)",
    )?;
    insert.execute(params![
        run.id,
        run.definition_id,
        run.project,
        run.name,
        run.prompt,
        policy,
        run.provider.as_str(),
        run.target.as_str(),
        run.model,
        run.effort,
        run.repository,
        run.pull_request.map(|number| number as i64),
        run.trigger,
        run.event_key,
        run.base_oid,
        run.status,
        run.detail,
        event.is_none(),
        now
    ])?;
    Ok(run)
}

fn prune_events(tx: &Transaction<'_>, definition_id: &str) -> Result<(), String> {
    tx.prepare_cached(
        "DELETE FROM automation_events WHERE id IN (
             SELECT id FROM automation_events WHERE definition_id = ?1
             ORDER BY created_ms DESC, id DESC LIMIT -1 OFFSET ?2
         )",
    )
    .and_then(|mut stmt| stmt.execute((definition_id, MAX_EVENT_LEDGER)))
    .map(|_| ())
    .map_err(|e| e.to_string())
}

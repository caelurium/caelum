use std::path::Path;

use crate::automations::{
    model::{
        now_ms, AutomationProvider, AutomationSpec, ExecutionTarget, Occurrence, Policy, Trigger,
        MAX_EVENT_LEDGER, MAX_RUNS_PER_DEFINITION,
    },
    store::Store,
};

use super::TempDirectory;

fn spec(name: &str, trigger: Trigger) -> AutomationSpec {
    AutomationSpec {
        name: name.into(),
        prompt: "Inspect the repository.".into(),
        trigger,
        policy: Policy::ReadOnly,
        provider: AutomationProvider::Codex,
        target: ExecutionTarget::LocalWorktree,
        model: None,
        effort: None,
    }
}

fn review(number: usize) -> Occurrence {
    Occurrence {
        key: format!("review:{number}"),
        at_ms: number as i64 + 2,
        context: String::new(),
        repository: None,
        pull_request: None,
        base_oid: None,
    }
}

#[cfg(unix)]
#[test]
fn storage_database_lock_and_sidecars_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDirectory::new("store-permissions");
    let mut store = Store::open(directory.database()).expect("open store");
    let definition = store
        .save_definition(
            "project",
            None,
            spec("manual", Trigger::Manual),
            None,
            now_ms(),
        )
        .expect("save");
    store
        .enqueue_manual(&definition, now_ms())
        .expect("enqueue");

    let database = directory.database();
    let lock = database.with_extension("lock");
    for path in [
        database.clone(),
        lock,
        Path::new(&format!("{}-wal", database.display())).to_path_buf(),
        Path::new(&format!("{}-shm", database.display())).to_path_buf(),
    ] {
        let mode = std::fs::metadata(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "{}", path.display());
    }
}

#[test]
fn definitions_are_deduplicated_and_single_owner() {
    let directory = TempDirectory::new("store-crud");
    let mut store = Store::open(directory.database()).expect("open store");
    let second = Store::open(directory.database());
    assert!(second.is_err());

    let now = now_ms();
    let definition = store
        .save_definition("project", None, spec("daily", Trigger::Manual), None, now)
        .expect("save");
    assert_eq!(store.all_definitions().unwrap().len(), 1);

    let resumed = store
        .set_paused("project", &definition.id, true, None, None, now)
        .expect("pause");
    assert!(resumed.paused);
    let resumed = store
        .set_paused(
            "project",
            &definition.id,
            false,
            Some(now + 60_000),
            None,
            now,
        )
        .expect("resume");
    assert!(!resumed.paused);
    assert_eq!(resumed.next_due_ms, Some(now + 60_000));

    assert!(store.delete_definition("project", &definition.id).unwrap());
    assert!(store.all_definitions().unwrap().is_empty());
    drop(store);
    Store::open(directory.database()).expect("lock released");
}

#[test]
fn cron_firing_is_coalesced_and_idempotent() {
    let directory = TempDirectory::new("store-cron");
    let mut store = Store::open(directory.database()).expect("open store");
    let now = now_ms();
    let due = now - 120_000;
    let definition = store
        .save_definition(
            "project",
            None,
            spec("schedule", Trigger::Cron("* * * * *".into())),
            Some(due),
            now,
        )
        .expect("save");

    let run = store
        .fire_cron(&definition, due, Some(now + 60_000), now)
        .expect("fire")
        .expect("one run");
    assert_eq!(run.status, "queued");
    assert!(store
        .fire_cron(&definition, due, Some(now + 60_000), now)
        .expect("dedupe")
        .is_none());
    assert_eq!(store.runs("project").unwrap().len(), 1);
    let reloaded = store.definition(&definition.id).unwrap().unwrap();
    assert_eq!(reloaded.next_due_ms, Some(now + 60_000));
}

#[test]
fn events_advance_the_cursor_and_never_duplicate_runs() {
    let directory = TempDirectory::new("store-events");
    let mut store = Store::open(directory.database()).expect("open store");
    let now = now_ms();
    let mut definition = store
        .save_definition(
            "project",
            None,
            spec("reviews", Trigger::ReviewComment),
            None,
            now,
        )
        .expect("save");
    assert!(definition.cursor_initialized);
    assert_eq!(definition.cursor_ms, Some(now));

    let events = vec![
        Occurrence {
            key: "review:1".into(),
            at_ms: now + 10,
            context: "A review comment".into(),
            repository: Some("owner/repo".into()),
            pull_request: Some(381),
            base_oid: Some("abc".into()),
        },
        Occurrence {
            key: "review:1".into(),
            at_ms: now + 10,
            context: "A review comment".into(),
            repository: Some("owner/repo".into()),
            pull_request: Some(381),
            base_oid: Some("abc".into()),
        },
    ];
    let queued = store
        .ingest_events(&mut definition, &events, now + 10, now + 20)
        .expect("ingest");
    assert_eq!(queued, 1);
    let run = store.claim_next(now + 21, 1, 1).unwrap().unwrap();
    assert_eq!(run.event_key.as_deref(), Some("review:1"));
    assert_eq!(run.repository.as_deref(), Some("owner/repo"));
    assert_eq!(run.pull_request, Some(381));

    let repeated = store
        .ingest_events(&mut definition, &events, now + 10, now + 30)
        .expect("dedupe");
    assert_eq!(repeated, 0);

    let fresh = store
        .ingest_events(
            &mut definition,
            &[Occurrence {
                key: "review:2".into(),
                at_ms: now + 40,
                context: String::new(),
                repository: None,
                pull_request: None,
                base_oid: None,
            }],
            now + 40,
            now + 50,
        )
        .expect("fresh");
    assert_eq!(fresh, 1);
    let reloaded = store.definition(&definition.id).unwrap().unwrap();
    assert_eq!(reloaded.cursor_ms, Some(now + 40));
}

#[test]
fn failed_batch_rolls_back_the_ledger_queue_and_both_cursors() {
    let directory = TempDirectory::new("store-rollback");
    let mut store = Store::open(directory.database()).unwrap();
    let mut definition = store
        .save_definition(
            "project",
            None,
            spec("reviews", Trigger::ReviewComment),
            None,
            1,
        )
        .unwrap();
    let db = rusqlite::Connection::open(directory.database()).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_second BEFORE INSERT ON automation_runs
         WHEN NEW.event_key = 'review:2' BEGIN SELECT RAISE(ABORT, 'failed run'); END;",
    )
    .unwrap();
    let events = [review(1), review(2)];
    assert!(store.ingest_events(&mut definition, &events, 2, 5).is_err());
    assert_eq!(definition.cursor_ms, Some(1));
    assert_eq!(
        store.definition(&definition.id).unwrap().unwrap().cursor_ms,
        Some(1)
    );
    assert!(store.runs("project").unwrap().is_empty());

    db.execute_batch("DROP TRIGGER fail_second").unwrap();
    assert_eq!(
        store.ingest_events(&mut definition, &events, 2, 6).unwrap(),
        2
    );
    assert_eq!(definition.cursor_ms, Some(4));
    let linked: usize = db
        .query_row(
            "SELECT COUNT(*) FROM automation_events e JOIN automation_runs r
             ON e.run_id = r.id AND e.key = r.event_key",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(linked, 2);
}

#[test]
fn ledger_evicts_the_oldest_tie_and_keeps_paused_occurrences_consumed() {
    let directory = TempDirectory::new("store-ledger");
    let mut store = Store::open(directory.database()).unwrap();
    let definition = store
        .save_definition(
            "project",
            None,
            spec("reviews", Trigger::ReviewComment),
            None,
            1,
        )
        .unwrap();
    let mut paused = store
        .set_paused("project", &definition.id, true, None, None, 2)
        .unwrap();
    let events: Vec<_> = (0..=MAX_EVENT_LEDGER).map(review).collect();
    assert_eq!(store.ingest_events(&mut paused, &events, 3, 4).unwrap(), 0);
    let mut resumed = store
        .set_paused("project", &definition.id, false, None, Some(5), 5)
        .unwrap();
    assert_eq!(
        store
            .ingest_events(&mut resumed, &events[..2], 6, 7)
            .unwrap(),
        1
    );
    let claimed = store.claim_next(8, 1, 1).unwrap().unwrap();
    assert_eq!(claimed.event_key.as_deref(), Some("review:0"));
}

#[test]
fn changing_an_event_trigger_resets_the_cursor_and_queued_runs() {
    let directory = TempDirectory::new("store-trigger-change");
    let mut store = Store::open(directory.database()).expect("open store");
    let now = now_ms();
    let mut definition = store
        .save_definition(
            "project",
            None,
            spec("reviews", Trigger::ReviewComment),
            None,
            now,
        )
        .expect("save");
    store
        .ingest_events(
            &mut definition,
            &[Occurrence {
                key: "review:1".into(),
                at_ms: now + 10,
                context: String::new(),
                repository: None,
                pull_request: None,
                base_oid: None,
            }],
            now + 10,
            now + 20,
        )
        .expect("ingest");
    assert_eq!(store.runs("project").unwrap().len(), 1);

    let changed_at = now + 1_000;
    let changed = store
        .save_definition(
            "project",
            Some(&definition.id),
            spec("reviews", Trigger::IssueLabeled("bug".into())),
            None,
            changed_at,
        )
        .expect("change trigger");
    assert_eq!(changed.cursor_ms, Some(changed_at));
    assert!(changed.cursor_initialized);
    assert!(store.runs("project").unwrap().is_empty());

    let edited = store
        .save_definition(
            "project",
            Some(&definition.id),
            spec("reviews", Trigger::IssueLabeled("bug".into())),
            None,
            changed_at + 1_000,
        )
        .expect("edit");
    assert_eq!(edited.cursor_ms, Some(changed_at));
}

#[test]
fn failure_and_late_completion_preserve_artifacts_without_rewriting_status() {
    let directory = TempDirectory::new("store-finish");
    let mut store = Store::open(directory.database()).expect("open store");
    let now = now_ms();
    let definition = store
        .save_definition("project", None, spec("manual", Trigger::Manual), None, now)
        .expect("save");
    let run = store.enqueue_manual(&definition, now).expect("enqueue");
    let claimed = store.claim_next(now, 4, 1).expect("claim").expect("run");
    assert_eq!(claimed.id, run.id);
    assert_eq!(claimed.status, "running");

    store
        .finish_run(
            &run.id,
            Err("Codex failed".into()),
            Some(Path::new("/tmp/automation-checkout")),
            Some("session-1"),
            now + 10,
        )
        .expect("finish");
    let failed = &store.runs("project").unwrap()[0];
    assert_eq!(failed.status, "failed");
    assert!(failed.terminal);
    assert_eq!(
        failed.checkout.as_deref(),
        Some(Path::new("/tmp/automation-checkout"))
    );
    assert_eq!(failed.session_id.as_deref(), Some("session-1"));

    assert!(!store
        .finish_run(
            &run.id,
            Ok("late success".into()),
            Some(Path::new("/tmp/late-checkout")),
            Some("session-2"),
            now + 20,
        )
        .expect("late"));
    let late = &store.runs("project").unwrap()[0];
    assert_eq!(late.status, "failed");
    assert_eq!(late.detail, "Codex failed");
    assert_eq!(
        late.checkout.as_deref(),
        Some(Path::new("/tmp/late-checkout"))
    );
    assert_eq!(late.session_id.as_deref(), Some("session-2"));
}

#[test]
fn recovery_and_deadlines_fail_closed() {
    let directory = TempDirectory::new("store-recovery");
    let database = directory.database();
    let now = now_ms();
    let id;
    {
        let mut store = Store::open(&database).expect("open store");
        id = store
            .save_definition("project", None, spec("manual", Trigger::Manual), None, now)
            .unwrap()
            .id;
        let definition = store.definition(&id).unwrap().unwrap();
        store.enqueue_manual(&definition, now).unwrap();
        assert!(store.claim_next(now, 4, 1).unwrap().is_some());
    }

    let mut store = Store::open(&database).expect("reopen store");
    assert_eq!(store.recover_running(now + 1).unwrap(), 1);
    let recovered = &store.runs("project").unwrap()[0];
    assert_eq!(recovered.status, "failed");
    assert!(recovered.terminal);
    assert!(recovered.detail.contains("stopped"));

    let definition = store.definition(&id).unwrap().unwrap();
    store.enqueue_manual(&definition, now + 2).unwrap();
    assert!(store.claim_next(now + 2, 4, 1).unwrap().is_some());
    assert_eq!(store.expire_running(now + 100_000, 50_000).unwrap(), 1);
    let expired = &store.runs("project").unwrap()[0];
    assert_eq!(expired.status, "failed");
    assert!(expired.detail.contains("deadline"));
}

#[test]
fn model_and_effort_persist_from_definition_to_run() {
    let directory = TempDirectory::new("store-model");
    let mut store = Store::open(directory.database()).expect("open store");
    let now = now_ms();
    let mut specification = spec("model", Trigger::Manual);
    specification.model = Some("provider/model".into());
    specification.effort = Some("high".into());
    let definition = store
        .save_definition("project", None, specification, None, now)
        .expect("save");
    let run = store.enqueue_manual(&definition, now + 1).unwrap();
    let loaded = store
        .definition(&definition.id)
        .unwrap()
        .expect("definition");
    assert_eq!(loaded.spec.model.as_deref(), Some("provider/model"));
    assert_eq!(loaded.spec.effort.as_deref(), Some("high"));
    assert_eq!(run.model.as_deref(), Some("provider/model"));
    assert_eq!(run.effort.as_deref(), Some("high"));
    let view = &store.runs("project").unwrap()[0];
    assert_eq!(view.model.as_deref(), Some("provider/model"));
    assert_eq!(view.effort.as_deref(), Some("high"));
}

#[test]
fn a_large_event_batch_keeps_the_running_attempt_and_its_result_visible() {
    let directory = TempDirectory::new("store-backlog");
    let mut store = Store::open(directory.database()).unwrap();
    let mut definition = store
        .save_definition(
            "project",
            None,
            spec("reviews", Trigger::ReviewComment),
            None,
            0,
        )
        .unwrap();
    let first = store.enqueue_manual(&definition, 1).unwrap();
    store.claim_next(2, 4, 1).unwrap().unwrap();
    let events: Vec<_> = (1..=500).map(review).collect();
    store
        .ingest_events(&mut definition, &events, 503, 504)
        .unwrap();
    let visible = |store: &Store, status: &str| {
        store
            .runs("project")
            .unwrap()
            .iter()
            .any(|run| run.id == first.id && run.status == status)
    };
    assert!(visible(&store, "running"));
    store
        .finish_run(&first.id, Ok("done".into()), None, None, 505)
        .unwrap();
    assert!(visible(&store, "succeeded"));
    let next = store.claim_next(506, 4, 1).unwrap().unwrap();
    assert_eq!(next.event_key.as_deref(), Some("review:1"));
}

#[test]
fn claims_skip_saturated_definitions_and_obey_the_global_limit() {
    let directory = TempDirectory::new("store-claim");
    let mut store = Store::open(directory.database()).unwrap();
    let first = store
        .save_definition("project", None, spec("first", Trigger::Manual), None, 1)
        .unwrap();
    let second = store
        .save_definition("project", None, spec("second", Trigger::Manual), None, 1)
        .unwrap();
    let head = store.enqueue_manual(&first, 2).unwrap();
    let blocked = store.enqueue_manual(&first, 2).unwrap();
    let eligible = store.enqueue_manual(&second, 2).unwrap();

    assert_eq!(store.claim_next(3, 2, 1).unwrap().unwrap().id, head.id);
    assert!(store.claim_next(4, 1, 1).unwrap().is_none());
    assert_eq!(store.claim_next(5, 2, 1).unwrap().unwrap().id, eligible.id);
    assert!(store.claim_next(6, 3, 1).unwrap().is_none());
    store
        .finish_run(&head.id, Ok("done".into()), None, None, 7)
        .unwrap();
    assert_eq!(store.claim_next(8, 2, 1).unwrap().unwrap().id, blocked.id);
}

#[test]
fn cancelling_newer_queued_runs_cannot_prune_a_just_finished_attempt() {
    let directory = TempDirectory::new("store-long-running");
    let mut store = Store::open(directory.database()).unwrap();
    let definition = store
        .save_definition("project", None, spec("manual", Trigger::Manual), None, 0)
        .unwrap();
    let first = store.enqueue_manual(&definition, 1).unwrap();
    store.claim_next(2, 4, 1).unwrap().unwrap();
    for i in 0..MAX_RUNS_PER_DEFINITION {
        let now = i as i64 + 3;
        let queued = store.enqueue_manual(&definition, now).unwrap();
        store.cancel(&queued.id, now).unwrap();
    }
    store
        .finish_run(&first.id, Ok("done".into()), None, Some("chat"), 1_000)
        .unwrap();
    let runs = store.runs("project").unwrap();
    assert_eq!(runs.len(), MAX_RUNS_PER_DEFINITION);
    assert!(runs
        .iter()
        .any(|run| run.session_id.as_deref() == Some("chat")));
}

#[test]
fn run_history_is_bounded_per_definition() {
    let directory = TempDirectory::new("store-history");
    let mut store = Store::open(directory.database()).expect("open store");
    let now = now_ms();
    let definition = store
        .save_definition("project", None, spec("manual", Trigger::Manual), None, now)
        .expect("save");

    for index in 0..(MAX_RUNS_PER_DEFINITION + 15) {
        let run = store
            .enqueue_manual(&definition, now + index as i64)
            .unwrap();
        store.claim_next(now + index as i64, 1, 1).unwrap();
        store
            .finish_run(
                &run.id,
                Ok("done".into()),
                None,
                None,
                now + index as i64 + 1,
            )
            .unwrap();
    }

    let runs = store.runs("project").unwrap();
    assert_eq!(runs.len(), MAX_RUNS_PER_DEFINITION);
    assert!(runs.iter().all(|run| run.terminal));

    store.enqueue_manual(&definition, now + 200).unwrap();
    store.claim_next(now + 200, 1, 1).unwrap().unwrap();
    assert_eq!(store.expire_running(now + 300, 100).unwrap(), 1);
    assert_eq!(
        store.runs("project").unwrap().len(),
        MAX_RUNS_PER_DEFINITION
    );

    store.enqueue_manual(&definition, now + 400).unwrap();
    store.claim_next(now + 400, 1, 1).unwrap().unwrap();
    assert_eq!(store.recover_running(now + 500).unwrap(), 1);
    assert_eq!(
        store.runs("project").unwrap().len(),
        MAX_RUNS_PER_DEFINITION
    );
}

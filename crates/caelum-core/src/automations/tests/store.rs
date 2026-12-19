use std::path::Path;

use crate::automations::{
    model::{
        now_ms, AutomationProvider, AutomationSpec, ExecutionTarget, Policy, Trigger,
        MAX_RUNS_PER_DEFINITION,
    },
    store::{IncomingEvent, Store},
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
    assert_eq!(store.definitions("project").unwrap().len(), 1);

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
    assert!(store.definitions("project").unwrap().is_empty());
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
    let definition = store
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
        IncomingEvent {
            key: "review:1".into(),
            at_ms: now + 10,
            context: "A review comment".into(),
            repository: Some("owner/repo".into()),
            pull_request: Some(381),
            base_oid: Some("abc".into()),
        },
        IncomingEvent {
            key: "review:1".into(),
            at_ms: now + 10,
            context: "A review comment".into(),
            repository: Some("owner/repo".into()),
            pull_request: Some(381),
            base_oid: Some("abc".into()),
        },
    ];
    let runs = store
        .ingest_events(&definition, &events, now + 10, now + 20, false)
        .expect("ingest");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].event_key.as_deref(), Some("review:1"));
    assert_eq!(runs[0].repository.as_deref(), Some("owner/repo"));
    assert_eq!(runs[0].pull_request, Some(381));

    let repeated = store
        .ingest_events(&definition, &events, now + 10, now + 30, false)
        .expect("dedupe");
    assert!(repeated.is_empty());

    let fresh = store
        .ingest_events(
            &definition,
            &[IncomingEvent {
                key: "review:2".into(),
                at_ms: now + 40,
                context: String::new(),
                repository: None,
                pull_request: None,
                base_oid: None,
            }],
            now + 40,
            now + 50,
            false,
        )
        .expect("fresh");
    assert_eq!(fresh.len(), 1);
    let reloaded = store.definition(&definition.id).unwrap().unwrap();
    assert_eq!(reloaded.cursor_ms, Some(now + 40));
}

#[test]
fn changing_an_event_trigger_resets_the_cursor_and_queued_runs() {
    let directory = TempDirectory::new("store-trigger-change");
    let mut store = Store::open(directory.database()).expect("open store");
    let now = now_ms();
    let definition = store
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
            &definition,
            &[IncomingEvent {
                key: "review:1".into(),
                at_ms: now + 10,
                context: String::new(),
                repository: None,
                pull_request: None,
                base_oid: None,
            }],
            now + 10,
            now + 20,
            false,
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
    assert_eq!(run.view().model.as_deref(), Some("provider/model"));
    assert_eq!(run.view().effort.as_deref(), Some("high"));
}

#[test]
fn a_large_event_batch_keeps_the_running_attempt_and_its_result_visible() {
    let directory = TempDirectory::new("store-backlog");
    let mut store = Store::open(directory.database()).unwrap();
    let definition = store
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
    let events: Vec<_> = (1..=500)
        .map(|n| IncomingEvent {
            key: format!("review:{n}"),
            at_ms: n + 2,
            context: String::new(),
            repository: None,
            pull_request: None,
            base_oid: None,
        })
        .collect();
    store
        .ingest_events(&definition, &events, 503, 504, false)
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

use super::*;
use crate::application::{Conversation, Entry, EntryKind, Provider, Scope};
use crate::remote::{Line, Run, Speaker, Thread, Turn as BoatTurn, VmProvider};
use serde_json::json;

#[test]
fn meter_computes_disjoint_buckets_and_pricing() {
    let meter = Meter::inclusive(&json!({
        "inputTokens": 1000,
        "outputTokens": 500,
        "cachedInputTokens": 300,
        "cachedWriteTokens": 100,
        "reasoningOutputTokens": 200,
        "cost": {"currency": "USD", "amount": 0.42}
    }))
    .unwrap();
    assert_eq!(meter.input, 600);
    assert_eq!(meter.output, 300);
    assert_eq!(meter.read, 300);
    assert_eq!(meter.write, 100);
    assert_eq!(meter.reasoning, 200);
    assert_eq!(meter.cost, Some(0.42));

    let priced = meter.price("openai/gpt-5.3-codex").unwrap();
    assert!(priced > 0.0);
    assert!(meter.price("unknown-model").is_none());
}

#[test]
fn tracking_records_codex_antigravity_and_boat_native_turns() {
    let mut tracking = Tracking::default();
    let scope = Scope {
        provider: Provider::Codex,
        project: "/repo/app".into(),
    };
    let mut conv = Conversation::default();
    conv.entries.push(Entry::new(
        "u1".into(),
        EntryKind::User,
        "hello".into(),
        true,
    ));
    conv.entries.push(Entry::new(
        "a1".into(),
        EntryKind::Assistant,
        "world".into(),
        true,
    ));

    assert!(tracking
        .event(
            &scope,
            "thr-1",
            Some("gpt-5.3-codex"),
            "turn/started",
            &json!({"_created": 1_700_000_000_000_u64, "turn": {"id": "turn-1"}}),
            &conv,
        )
        .is_none());
    tracking.event(
        &scope,
        "thr-1",
        Some("gpt-5.3-codex"),
        "thread/tokenUsage/updated",
        &json!({
            "turnId": "turn-1",
            "tokenUsage": {
                "total": {"totalTokens": 1500},
                "last": {"inputTokens": 1000, "outputTokens": 500, "cachedInputTokens": 200}
            }
        }),
        &conv,
    );
    // Duplicate totalTokens snapshot should be ignored.
    tracking.event(
        &scope,
        "thr-1",
        Some("gpt-5.3-codex"),
        "thread/tokenUsage/updated",
        &json!({
            "turnId": "turn-1",
            "tokenUsage": {
                "total": {"totalTokens": 1500},
                "last": {"inputTokens": 1000, "outputTokens": 500}
            }
        }),
        &conv,
    );
    let live = tracking.snapshot(1_700_000_003_000).unwrap();
    assert_eq!(live.duration_ms, 3000);
    assert_eq!(live.output, Some(500));
    assert!(live.cost_usd.unwrap() > 0.);
    let record = tracking
        .event(
            &scope,
            "thr-1",
            Some("gpt-5.3-codex"),
            "turn/completed",
            &json!({"_created": 1_700_000_005_000_u64, "turn": {"id": "turn-1", "durationMs": 4200}}),
            &conv,
        )
        .unwrap();
    assert_eq!(record.provider, StatsProvider::Codex);
    assert_eq!(record.duration, 4200);
    let finished = tracking.snapshot(1_700_000_010_000).unwrap();
    assert_eq!(finished.duration_ms, record.duration);
    assert_eq!(finished.cost_usd, live.cost_usd);
    assert_eq!(record.meter.input, 800);
    assert_eq!(record.meter.read, 200);
    assert_eq!(record.meter.output, 500);
    assert!(!record.estimated);

    // Native Boat checkout uses StatsProvider::Boat and namespaced session ID.
    let boat_scope = Scope {
        provider: Provider::Antigravity,
        project: crate::remote::native::project_key("vm-1"),
    };
    tracking.event(
        &boat_scope,
        "ses-1",
        Some("gemini-pro"),
        "antigravity/turnStarted",
        &json!({"_created": 1_700_000_010_000_u64, "turnId": "ag-1"}),
        &conv,
    );
    let boat_record = tracking
        .event(
            &boat_scope,
            "ses-1",
            Some("gemini-pro"),
            "antigravity/turnCompleted",
            &json!({"_created": 1_700_000_012_500_u64, "turnId": "ag-1", "stopReason":"end_turn"}),
            &conv,
        )
        .unwrap();
    assert_eq!(boat_record.provider, StatsProvider::Boat);
    assert_eq!(boat_record.session, "native:antigravity:ses-1");
    assert_eq!(boat_record.duration, 2500);
    assert_eq!(boat_record.outcome, Some("success"));
    assert!(boat_record.estimated);
}

#[test]
fn local_steps_survive_reopen_and_legacy_turns_keep_their_baseline() {
    let scope = Scope {
        provider: Provider::OpenCode,
        project: "/repo".into(),
    };
    let mut tracking = Tracking::default();
    let conversation = Conversation::default();
    let mut event = |method, data| {
        tracking.event(
            &scope,
            "session",
            Some("fallback"),
            method,
            &data,
            &conversation,
        )
    };
    event(
        "session.execution.started",
        json!({
            "_created": 1000, "executionID": "run", "model": {"id": "custom-model"}
        }),
    );
    for id in ["run", "stale", "run"] {
        event(
            "session.step.ended",
            json!({
                "executionID": id, "tokens": {"input": 15, "output": 5}
            }),
        );
    }
    let record = event("session.execution.succeeded", json!({"_created": 2000})).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite3");
    let db = open(&path).unwrap();
    record.insert(&db).unwrap();
    let outcome: String = db
        .query_row("SELECT outcome FROM turns", [], |r| r.get(0))
        .unwrap();
    assert_eq!(outcome, "success");
    db.execute("ALTER TABLE turns DROP COLUMN outcome", [])
        .unwrap();
    let (stats, _) = query::read(&db, &Default::default(), false).unwrap();
    assert_eq!((stats.prompts, stats.steps, stats.unpriced), (1, 2, 1));
    assert_eq!(stats.models[0].model.id, "custom-model");
    assert_eq!(stats.models[0].unpriced, 2);
    assert_eq!(stats.tokens.input, 30.);
    db.execute("ALTER TABLE turns DROP COLUMN steps", [])
        .unwrap();
    drop(db);
    let db = open(&path).unwrap();
    let (legacy, _) = query::read(&db, &Default::default(), false).unwrap();
    let outcome: Option<String> = db
        .query_row("SELECT outcome FROM turns", [], |r| r.get(0))
        .unwrap();
    assert_eq!(outcome, None);
    assert_eq!(
        (legacy.prompts, legacy.steps, legacy.tokens.input),
        (1, 1, 30.)
    );
}

#[test]
fn store_persists_deduplicates_filters_and_merges_opencode_history() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::default();
    store.open(&dir.path().join("workspace-v1.json"));

    let day1 = 1_760_000_000_000_u64;
    let day2 = day1 + 86_400_000;
    let codex_row = Record {
        execution: None,
        pr: None,
        pr_branch: None,
        project: "/repo/caelum".into(),
        provider: StatsProvider::Codex,
        session: "s1".into(),
        turn: "t1".into(),
        model: "gpt-5.3-codex".into(),
        timestamp: day1,
        duration: 3000,
        steps: 1,
        meter: Meter {
            input: 1000,
            output: 500,
            read: 200,
            write: 0,
            reasoning: 100,
            cost: None,
            ..Default::default()
        },
        estimated: false,
        outcome: None,
    };
    store.record(codex_row.clone());
    // Duplicate primary key must be ignored.
    store.record(codex_row);
    store.record(Record {
        execution: None,
        pr: None,
        pr_branch: None,
        project: "/repo/caelum".into(),
        provider: StatsProvider::OpenCode,
        session: "oc1".into(),
        turn: "t1".into(),
        model: "claude-sonnet-4-6".into(),
        timestamp: day2,
        duration: 2000,
        steps: 3,
        meter: Meter {
            input: 400,
            output: 200,
            read: 0,
            write: 0,
            reasoning: 0,
            cost: Some(0.15),
            ..Default::default()
        },
        estimated: false,
        outcome: None,
    });
    // Invalid record increments dropped count.
    store.record(Record {
        execution: None,
        pr: None,
        pr_branch: None,
        project: String::new(),
        provider: StatsProvider::Codex,
        session: "s2".into(),
        turn: "t2".into(),
        model: "gpt-5".into(),
        timestamp: day2,
        duration: 100,
        steps: 1,
        meter: Meter::default(),
        estimated: true,
        outcome: None,
    });

    let (all, projects) = store.stats(None, &OpenCodeStatsFilter::default()).unwrap();
    assert_eq!(all.sessions, 2);
    assert_eq!(all.prompts, 2);
    assert_eq!(all.steps, 4);
    assert_eq!(all.models[0].steps, 3);
    assert_eq!(all.activity[1].steps, 3);
    assert_eq!(all.activity[0].tokens, 1800.);
    assert_eq!((all.activity[1].tokens, all.activity[1].cost), (600., 0.15));
    assert_eq!(all.providers.len(), 2);
    let oc = all
        .providers
        .iter()
        .find(|p| p.provider == StatsProvider::OpenCode)
        .unwrap();
    assert_eq!((oc.sessions, oc.tokens, oc.cost), (1, 600., 0.15));
    let parts = estimated_cost_by_type(&all.models[0]).unwrap();
    assert!((parts.iter().sum::<f64>() - 0.15).abs() < 1e-10);
    assert!(parts[4] > parts[0]);
    assert_eq!(all.duration_ms, 5000);
    assert_eq!(all.active_days, 2);
    assert_eq!(all.streak, 2);
    assert_eq!(all.dropped, 1);
    assert!(all.recorded_only);
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].canonical, "/repo/caelum");

    let (codex_only, _) = store
        .stats(
            None,
            &OpenCodeStatsFilter {
                provider: Some(StatsProvider::Codex),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(codex_only.sessions, 1);
    assert_eq!(codex_only.prompts, 1);
    assert!(!codex_only.recorded_only);
    assert!(codex_only.cost > 0.0);
    assert_eq!(codex_only.providers.len(), 1);
    assert_eq!(codex_only.providers[0].provider, StatsProvider::Codex);
    assert_eq!(codex_only.providers[0].cost, all.activity[0].cost);

    // Invalid range is rejected.
    assert!(store
        .stats(
            None,
            &OpenCodeStatsFilter {
                from: Some(day2),
                to: Some(day1),
                ..Default::default()
            },
        )
        .is_err());

    // Merging authoritative OpenCode server stats excludes local OpenCode rows to avoid double-counting.
    let (mut local_non_oc, _) = store.read(&OpenCodeStatsFilter::default(), true).unwrap();
    assert_eq!(local_non_oc.prompts, 1);
    assert_eq!(local_non_oc.duration_ms, 5000);
    let server = OpenCodeStats {
        prompts: 10,
        unpriced: 2,
        estimated_turns: 3,
        steps: 10,
        sessions: 3,
        cost: 2.5,
        tokens: caelum_protocol::StatsTokens {
            input: 500.,
            ..Default::default()
        },
        activity: vec![caelum_protocol::StatsActivity {
            date: all.activity[0].date.clone(),
            steps: 10,
            tokens: 500.,
            cost: 2.5,
        }],
        ..Default::default()
    };
    let mut server_only = OpenCodeStats::default();
    query::merge(&mut server_only, server.clone());
    assert_eq!(server_only.providers[0].provider, StatsProvider::OpenCode);
    assert_eq!(server_only.providers[0].sessions, 3);
    query::merge(&mut local_non_oc, server);
    assert_eq!(local_non_oc.prompts, 11);
    assert_eq!(local_non_oc.unpriced, 2);
    assert_eq!(local_non_oc.estimated_turns, 3);
    assert_eq!(local_non_oc.sessions, 4);
    assert_eq!(local_non_oc.duration_ms, 5000);
    assert_eq!(local_non_oc.providers.len(), 2);
    let oc = &local_non_oc.providers[1];
    assert_eq!((oc.sessions, oc.tokens, oc.cost), (3, 500., 2.5));
    assert_eq!(local_non_oc.activity.len(), 1);
    let day = &local_non_oc.activity[0];
    assert_eq!(
        (day.steps, day.tokens, day.cost),
        (11, 2300., 2.5 + codex_only.cost)
    );
}

#[test]
fn boat_managed_turn_creates_estimated_record() {
    let mut thread = Thread::with_saved_turn(
        VmProvider::Codex,
        None,
        BoatTurn::Following(Run {
            id: "run-1".into(),
            provider: VmProvider::Codex,
            conversation: "conv-1".into(),
            prompt: "hi".into(),
        }),
    );
    thread.last_activity = Some(1000);
    thread.model = Some("claude-sonnet-4-6".into());
    thread.lines.push(Line::new(Speaker::You, "hello world!"));
    thread.lines.push(Line::new(Speaker::Codex, "all done"));
    let row = boat("chk-1", &thread, None, 3500).unwrap();
    assert_eq!(row.provider, StatsProvider::Boat);
    assert_eq!(row.project, crate::remote::native::project_key("chk-1"));
    assert_eq!(row.session, "managed:codex:conv-1");
    assert_eq!(row.duration, 2500);
    assert!(row.estimated);
    assert!(row.meter.input > 0 && row.meter.output > 0);
}

#[test]
fn session_spend_is_scoped_deduplicated_and_restored_across_models() {
    use crate::application::SessionKey;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.json");
    let store = Store::default();
    store.open(&path);
    let key = SessionKey {
        scope: Scope {
            project: "/repo".into(),
            provider: Provider::Codex,
        },
        id: "thread".into(),
    };
    let load = |store: &Store, key: &SessionKey| {
        store
            .session_spend(key.clone(), Arc::new(|| {}))
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
    };
    let mut row = Record {
        execution: None,
        pr: None,
        pr_branch: None,
        project: key.scope.project.clone(),
        provider: StatsProvider::Codex,
        session: key.id.clone(),
        turn: "1".into(),
        model: "unknown".into(),
        timestamp: 100,
        duration: 1,
        steps: 1,
        estimated: false,
        outcome: None,
        meter: Meter {
            input: 1000,
            cost: Some(0.),
            ..Default::default()
        },
    };
    assert_eq!(load(&store, &key), SessionSpend::default());
    store.record(row.clone());
    assert_eq!(load(&store, &key).usd, Some(0.));
    row.turn = "2".into();
    row.meter.cost = Some(0.5);
    store.record(row.clone());
    store.record(row.clone());
    store.record(Record {
        project: "/elsewhere".into(),
        ..row.clone()
    });
    store.record(Record {
        session: "other".into(),
        ..row.clone()
    });
    store.record(Record {
        provider: StatsProvider::OpenCode,
        ..row.clone()
    });
    row.model = "gpt-5".into();
    row.meter.cost = None;
    row.turn = "3".into();
    store.record(row.clone());
    row.model = "unknown".into();
    row.turn = "4".into();
    store.record(row.clone());
    row.model = "gpt-5".into();
    row.turn = "5".into();
    row.estimated = true;
    row.meter = Meter::default();
    store.record(row);
    let total = load(&store, &key);
    assert_eq!((total.turns, total.priced, total.estimated), (5, 3, 1));
    assert!((total.usd.unwrap() - 0.50125).abs() < 1e-8);
    let reopened = Store::default();
    reopened.open(&path);
    assert_eq!(load(&reopened, &key), total);
    assert_eq!(load(&reopened, &key), total);

    // The same ID in another checkout or provider is a separate session;
    // changing models and replaying turns within one checkout is not.
    let (stats, _) = reopened.stats(None, &Default::default()).unwrap();
    assert_eq!(stats.sessions, 4);
    let codex = stats
        .providers
        .iter()
        .find(|p| p.provider == StatsProvider::Codex)
        .unwrap();
    assert_eq!((codex.sessions, codex.tokens), (3, 6000.));
    assert!((codex.cost - 1.50125).abs() < 1e-8);
    assert_eq!(stats.activity.len(), 1);
    assert_eq!(stats.activity[0].tokens, 7000.);
    assert!((stats.activity[0].cost - 2.00125).abs() < 1e-8);
}

#[test]
fn spend_migration_never_labels_legacy_estimates_as_reported() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage-v1.sqlite3");
    let db = open(&path).unwrap();
    let key = crate::application::SessionKey {
        scope: Scope {
            project: "/repo".into(),
            provider: Provider::Codex,
        },
        id: "thread".into(),
    };
    Record {
        execution: None,
        pr: None,
        pr_branch: None,
        project: key.scope.project.clone(),
        provider: StatsProvider::Codex,
        session: key.id.clone(),
        turn: "1".into(),
        model: "custom".into(),
        timestamp: 1,
        duration: 1,
        steps: 1,
        estimated: false,
        outcome: None,
        meter: Meter {
            cost: Some(0.03),
            ..Default::default()
        },
    }
    .insert(&db)
    .unwrap();
    db.execute("ALTER TABLE turns DROP COLUMN reported_cost", [])
        .unwrap();
    drop(db);
    let store = Store::default();
    store.open(&dir.path().join("workspace.json"));
    let spend = store
        .session_spend(key, Arc::new(|| {}))
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert_eq!(spend.estimated, 1);
    assert_eq!(spend.usd, Some(0.03));
}

#[test]
fn mixed_model_steps_keep_reported_amounts_and_mark_partial_prices() {
    let scope = Scope {
        project: "/repo".into(),
        provider: Provider::OpenCode,
    };
    let mut tracking = Tracking::default();
    let conversation = Conversation::default();
    let mut event =
        |method, data| tracking.event(&scope, "chat", None, method, &data, &conversation);
    event("session.execution.started", json!({"executionID":"t"}));
    for (model, cost) in [("custom", Some(0.25)), ("gpt-5", None), ("unknown", None)] {
        event(
            "session.step.ended",
            json!({
                "executionID":"t", "modelID":model, "tokens":{"input":1000,"output":0}, "cost":cost
            }),
        );
    }
    let row = event("session.execution.succeeded", json!({"executionID":"t"})).unwrap();
    assert_eq!(row.meter.unpriced_steps, 1);
    assert!(row.meter.estimated_cost);
    assert!((row.meter.cost.unwrap() - 0.25125).abs() < 1e-8);
    let dir = tempfile::tempdir().unwrap();
    let store = Store::default();
    store.open(&dir.path().join("workspace.json"));
    store.record(row);
    let (stats, _) = store.read(&OpenCodeStatsFilter::default(), false).unwrap();
    assert_eq!((stats.unpriced, stats.models[0].unpriced), (1, 1));
    let spend = store
        .session_spend(
            crate::application::SessionKey {
                scope,
                id: "chat".into(),
            },
            Arc::new(|| {}),
        )
        .recv()
        .unwrap();
    assert_eq!((spend.priced, spend.turns, spend.estimated), (0, 1, 1));
    assert_eq!(spend.usd, Some(stats.cost));
}

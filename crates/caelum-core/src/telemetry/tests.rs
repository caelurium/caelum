use super::*;
use crate::application::{Conversation, Entry, EntryKind, Provider, Scope};
use crate::remote::{Line, Run, Speaker, Thread, Turn as BoatTurn, VmProvider};
use crate::test_support::storage_dir;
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
fn published_rates_distinguish_tiers_snapshots_and_model_variants() {
    for (id, input, read, write, output) in [
        ("gpt-4o-mini-2024-07-18", 0.15, 0.075, 0.15, 0.6),
        ("gpt-5.3-codex-spark", 1.75, 0.175, 1.75, 14.),
        ("openai/gpt-5.4-2026-03-05", 2.5, 0.25, 2.5, 15.),
        ("gpt-5.4-mini#high", 0.75, 0.075, 0.75, 4.5),
        ("openai/gpt-6.3-astra-fast#xhigh", 8., 0.4, 10., 40.),
        ("gpt-6.1-sol", 2., 0.1, 2.5, 10.),
        ("gpt-6-luna", 0.1, 0.01, 0.125, 0.5),
        ("anthropic/claude-opus-4-6-thinking", 5., 0.5, 6.25, 25.),
        ("claude-opus-5.5-max", 4., 0.2, 5., 20.),
        ("claude-fable-5-2", 8., 0.2, 10., 40.),
        ("claude-sonnet-5-6", 2., 0.1, 2.5, 10.),
        ("claude-haiku-5-5", 0.1, 0.01, 0.125, 0.5),
        (
            "us.anthropic.claude-sonnet-4-5-20250929-v1:0",
            3.,
            0.3,
            3.75,
            15.,
        ),
        ("Claude-Haiku-4.5@20251001", 1., 0.1, 1.25, 5.),
        (
            "google/gemini-2.5-pro-preview-06-05",
            1.25,
            0.125,
            1.25,
            10.,
        ),
        ("gemini-2.5-flash-lite", 0.1, 0.01, 0.1, 0.4),
        ("gemini-3.1-pro-preview", 2., 0.2, 2., 12.),
        ("gemini-3-flash-preview", 0.5, 0.05, 0.5, 3.),
        ("gemini-3.8-flash", 1.5, 0.15, 1.5, 7.5),
        ("deepseek/deepseek-v3.2", 0.28, 0.028, 0.28, 0.42),
        ("deepseek-v4.1-flash-1214", 0.15, 0.003, 0.15, 0.6),
        ("opencode/deepseek-v4.1-flash-fast", 0.6, 0.012, 0.6, 2.4),
        ("opencode/deepseek-v4.1-flash-free", 0., 0., 0., 0.),
    ] {
        assert_eq!(
            pricing::rates(id),
            Some([input, read, write, output, output]),
            "{id}"
        );
    }
    for unknown in [
        "gpt-5.40",
        "gpt-6-new",
        "gemini-3-pro-image",
        "deepseek-r1-distill",
        "my-claude-sonnet-4-5",
    ] {
        assert_eq!(pricing::rates(unknown), None, "{unknown}");
    }
}

fn model_usage(provider: &str, id: &str, cost: f64) -> caelum_protocol::StatsModelUsage {
    serde_json::from_value(json!({
        "model": {"id": id, "providerID": provider},
        "steps": 3,
        "tokens": {"input": 1000000, "output": 500000, "reasoning": 250000,
                   "cache": {"read": 2000000, "write": 100000}},
        "cost": cost
    }))
    .unwrap()
}

#[test]
fn catalogue_prices_are_provider_specific_and_allocate_the_actual_total() {
    let prices = Prices::from_models(json!([
        {"providerID":"router","id":"gpt-5.4","cost":[
            {"input":20,"output":80,"tier":{"type":"context","size":200000}},
            {"input":2,"output":8,"cache":{"read":0.5,"write":5}}
        ]},
        {"providerID":"other","id":"gpt-5.4","cost":{"input":1,"output":2,"cache_read":0.1,"cache_write":3}},
        {"providerID":"openai","id":"gpt-5.4","cost":[]},
        {"providerID":"custom","id":"bad","cost":{"input":-1,"output":1}},
        {"providerID":"local","id":"free","cost":[{"input":0,"output":0,"cache":{"read":0,"write":0}}]}
    ]).as_array().unwrap());
    let mut stats = OpenCodeStats {
        cost: 19.,
        models: vec![
            model_usage("router", "gpt-5.4", 19.),
            model_usage("other", "gpt-5.4", 0.),
            model_usage("openai", "gpt-5.4", 0.),
            model_usage("custom", "bad", 0.),
            model_usage("local", "free", 0.),
        ],
        ..Default::default()
    };
    query::price_history(&mut stats, &prices);
    let [router, other, openai, unknown, free] = stats.models.as_slice() else {
        panic!()
    };
    assert_eq!(
        estimated_cost_by_type(router).unwrap(),
        [4., 2., 1., 4., 8.]
    );
    assert_eq!(other.cost, 3.);
    assert_eq!(openai.cost, 14.5);
    assert_eq!(stats.cost, 36.5);
    assert_eq!(unknown.unpriced, 3);
    assert_eq!(estimated_cost_by_type(unknown), None);
    assert_eq!((free.cost, free.unpriced), (0., 0));
    assert_eq!(
        prices.resolve(&model_usage("OpenCode", "router/gpt-5.4#high", 0.).model),
        router.rates
    );
}

#[test]
fn null_history_is_repriced_per_model_and_day_without_changing_recorded_costs() {
    let db = open(Path::new(":memory:")).unwrap();
    let linked = "/outside/a%_tree";
    let insert = |project, turn, model, timestamp: u64, cost: Option<f64>, unpriced| {
        db.execute("INSERT INTO turns (project_path,provider,session_id,turn_id,model,timestamp,duration_ms,
            input_tokens,output_tokens,cached_tokens,cache_write_tokens,reasoning_tokens,estimated_cost_usd,
            estimated_tokens,steps,unpriced_steps)
            VALUES (?1,'Codex','shared',?2,?3,?4,1000,1000000,500000,2000000,100000,250000,?5,0,3,?6)",
            params![project, turn, model, timestamp, cost, unpriced]).unwrap();
    };
    insert("/repo", "old", "gpt-5.4", 1, None, 3);
    insert("/repo", "reported", "gpt-5.4", 2, Some(5.), 0);
    insert("/repo", "free", "gpt-5.4", 3, Some(0.), 0);
    insert(linked, "partial", "gpt-5.4", 4, Some(0.25), 1);
    insert(linked, "later", "gpt-5.4", 86_400_000, None, 0);
    insert(linked, "new", "custom", 86_400_001, None, 3);
    for noise in [
        "/repo/nested",
        "/repo2",
        "/outside/abc_tree",
        "/",
        "/home/me/.caelum/scratch/general-1",
    ] {
        insert(noise, "excluded", "gpt-5.4", 1, Some(100.), 0);
    }
    let filter = OpenCodeStatsFilter {
        project: Some("/repo".into()),
        checkouts: vec![linked.into(), linked.into()],
        ..Default::default()
    };
    let first = query::read(&db, &filter, false, &Prices::default()).unwrap();
    assert_eq!(
        (first.prompts, first.sessions, first.duration_ms),
        (6, 2, 6000)
    );
    assert_eq!(
        (
            first.unpriced,
            first.models[0].unpriced,
            first.models[1].unpriced
        ),
        (2, 1, 3)
    );
    assert_eq!(
        (first.cost, first.providers[0].cost, first.models[0].cost),
        (34.25, 34.25, 34.25)
    );
    assert_eq!(
        (first.activity[0].cost, first.activity[1].cost),
        (19.75, 14.5)
    );
    let prices = Prices::from_models(&[json!({"id":"custom","providerID":"openai","cost":[
        {"input":2,"output":8,"cache":{"read":0.5,"write":5}}
    ]})]);
    let updated = query::read(&db, &filter, false, &prices).unwrap();
    assert_eq!((updated.cost, updated.unpriced), (43.75, 1));
    assert_eq!(
        (updated.activity[1].cost, updated.activity[1].unpriced),
        (24., false)
    );
    assert_eq!(
        estimated_cost_by_type(&updated.models[1]),
        Some([2., 1., 0.5, 2., 4.])
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM turns WHERE estimated_cost_usd IS NULL",
            [],
            |r| r.get::<_, usize>(0)
        )
        .unwrap(),
        3
    );
}

#[test]
fn server_costs_use_only_their_own_weights_and_preserve_measured_zero_days() {
    use caelum_protocol::StatsActivity;
    let day = |date: &str, steps, tokens, cost| StatsActivity {
        date: date.into(),
        steps,
        tokens,
        cost,
        ..Default::default()
    };
    let mut stats = OpenCodeStats {
        cost: 12.,
        prompts: 1,
        steps: 4,
        activity: vec![day("2026-12-01", 1, 0., 0.), day("2026-12-02", 3, 0., 0.)],
        models: vec![model_usage("openai", "gpt-5.4", 0.)],
        ..Default::default()
    };
    query::price_history(&mut stats, &Prices::default());
    assert_eq!((stats.models[0].cost, stats.cost), (12., 12.));
    assert_eq!((stats.activity[0].cost, stats.activity[1].cost), (3., 9.));
    assert!(stats.activity.iter().all(|d| d.estimated_cost));
    let mut local = OpenCodeStats {
        cost: 2.,
        prompts: 1,
        activity: vec![day("2026-12-01", 100, 12000., 2.)],
        ..Default::default()
    };
    query::merge(&mut local, stats.clone());
    assert_eq!(
        (local.cost, local.activity[0].cost, local.activity[1].cost),
        (14., 5., 9.)
    );
    assert!(local.activity[0].estimated_cost);
    stats.activity = vec![
        day("2026-12-01", 1, 800., 0.),
        day("2026-12-02", 3, 400., 0.),
    ];
    query::price_history(&mut stats, &Prices::default());
    assert_eq!((stats.activity[0].cost, stats.activity[1].cost), (8., 4.));
    stats.activity = vec![
        day("2026-12-01", 1, 800., 0.),
        day("2026-12-02", 3, 400., 12.),
    ];
    query::price_history(&mut stats, &Prices::default());
    assert_eq!((stats.activity[0].cost, stats.activity[1].cost), (0., 12.));
    assert!(stats.activity.iter().all(|d| !d.estimated_cost));
}

#[test]
fn server_unknowns_do_not_create_free_days_or_hide_priced_local_usage() {
    let model = model_usage("private", "unknown", 0.);
    let mut server = OpenCodeStats {
        prompts: 2,
        steps: model.steps,
        tokens: model.tokens.clone(),
        models: vec![model],
        activity: vec![caelum_protocol::StatsActivity {
            date: "2026-12-01".into(),
            steps: 3,
            ..Default::default()
        }],
        ..Default::default()
    };
    query::price_history(&mut server, &Prices::default());
    assert_eq!(
        (server.cost, server.unpriced, server.models[0].unpriced),
        (0., 2, 3)
    );
    assert!(server.activity[0].unpriced);
    let mut local = OpenCodeStats {
        cost: 1.,
        prompts: 1,
        activity: vec![caelum_protocol::StatsActivity {
            date: "2026-12-01".into(),
            cost: 1.,
            ..Default::default()
        }],
        ..Default::default()
    };
    query::merge(&mut local, server);
    assert_eq!(local.cost, 1.);
    assert!(local.providers[0].unpriced);
    assert_eq!(
        (local.activity[0].cost, local.activity[0].unpriced),
        (1., true)
    );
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

    let key = |project: &str, provider: Provider, id: &str| crate::application::SessionKey {
        scope: Scope {
            project: project.into(),
            provider,
        },
        id: id.into(),
    };
    assert!(record.affects(&key("/repo/app", Provider::Codex, "thr-1")));
    assert!(!record.affects(&key("/repo/app", Provider::OpenCode, "thr-1")));
    assert!(!record.affects(&key("/alias", Provider::Codex, "thr-1")));
    assert!(!record.affects(&key("/repo/app", Provider::Codex, "thr-2")));
    let project = crate::remote::native::project_key("vm-1");
    assert!(boat_record.affects(&key(&project, Provider::Antigravity, "ses-1")));
    assert!(!boat_record.affects(&key(&project, Provider::Codex, "ses-1")));
    assert!(!boat_record.affects(&key(&project, Provider::Antigravity, "ses-2")));
    let managed = Record {
        session: "managed:codex:ses-1".into(),
        ..boat_record.clone()
    };
    assert!(!managed.affects(&key(&project, Provider::Antigravity, "ses-1")));
    let ssh = crate::remote::native::project_key("ssh-alias");
    let alias = Record {
        project: ssh.clone(),
        ..boat_record
    };
    assert!(alias.affects(&key(&ssh, Provider::Antigravity, "ses-1")));
    assert!(!alias.affects(&key(&project, Provider::Antigravity, "ses-1")));
}

#[test]
fn usage_setup_recovers_from_a_transient_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite3");
    let previous = Connection::open(&path).unwrap();
    previous.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let mut attempts = 0;
    let db = open_with_retry(|| {
        attempts += 1;
        if attempts == 2 {
            previous.execute_batch("ROLLBACK")?;
        }
        let db = Connection::open(&path)?;
        db.busy_timeout(Duration::ZERO)?;
        Ok(db)
    })
    .unwrap();
    assert_eq!(attempts, 2);
    db.prepare("SELECT steps, outcome FROM turns").unwrap();
}

#[test]
fn usage_setup_surfaces_a_damaged_database_without_retrying() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite3");
    std::fs::write(&path, [b'?'; 4096]).unwrap();
    let mut attempts = 0;
    let error = open_with_retry(|| {
        attempts += 1;
        Connection::open(&path)
    })
    .unwrap_err();
    assert_eq!(error.sqlite_error_code(), Some(ErrorCode::NotADatabase));
    assert_eq!(attempts, 1);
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
    let dir = storage_dir("usage-steps");
    let path = dir.path().join("usage.sqlite3");
    let db = open(&path).unwrap();
    record.insert(&db).unwrap();
    let outcome: String = db
        .query_row("SELECT outcome FROM turns", [], |r| r.get(0))
        .unwrap();
    assert_eq!(outcome, "success");
    db.execute("ALTER TABLE turns DROP COLUMN outcome", [])
        .unwrap();
    let stats = query::read(&db, &Default::default(), false, &Prices::default()).unwrap();
    assert_eq!((stats.prompts, stats.steps, stats.unpriced), (1, 2, 1));
    assert_eq!(stats.models[0].model.id, "custom-model");
    assert_eq!(stats.models[0].unpriced, 2);
    assert_eq!(stats.tokens.input, 30.);
    db.execute("ALTER TABLE turns DROP COLUMN steps", [])
        .unwrap();
    drop(db);
    let db = open(&path).unwrap();
    let legacy = query::read(&db, &Default::default(), false, &Prices::default()).unwrap();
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
    let dir = storage_dir("usage-history");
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

    let all = store.stats(None, &OpenCodeStatsFilter::default()).unwrap();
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
    let codex_only = store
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
    let mut local_non_oc = store
        .read(&OpenCodeStatsFilter::default(), true, Arc::default())
        .unwrap();
    assert_eq!(local_non_oc.prompts, 1);
    assert_eq!(local_non_oc.duration_ms, 5000);
    assert_eq!(local_non_oc.range.from, day1 as f64);
    assert_eq!(local_non_oc.range.to, day1 as f64);
    let oc_only = store
        .read(
            &OpenCodeStatsFilter {
                project: Some("/repo".into()),
                checkouts: vec!["/repo/caelum".into()],
                provider: Some(StatsProvider::OpenCode),
                ..Default::default()
            },
            true,
            Arc::default(),
        )
        .unwrap();
    assert_eq!(
        (oc_only.prompts, oc_only.sessions, oc_only.duration_ms),
        (0, 0, 2000)
    );
    assert_eq!((oc_only.range.from, oc_only.range.to), (0., 0.));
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
            ..Default::default()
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
    let dir = storage_dir("session-spend");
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
            .expect("read session spend after pending usage writes")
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
    let mut other = key.clone();
    other.id = "other".into();
    store.record(Record {
        session: other.id.clone(),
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
    assert_eq!(load(&reopened, &other).usd, Some(0.5));
    assert_eq!(load(&reopened, &key), total);

    // The same ID in another checkout or provider is a separate session;
    // changing models and replaying turns within one checkout is not.
    let stats = reopened.stats(None, &Default::default()).unwrap();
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
fn session_spend_read_errors_wake_the_reader_without_reporting_an_empty_session() {
    use std::sync::mpsc;

    let dir = storage_dir("spend-retry");
    let store = Store::default();
    store.open(&dir.path().join("workspace.json"));
    let key = crate::application::SessionKey {
        scope: Scope {
            project: "/repo".into(),
            provider: Provider::Codex,
        },
        id: "thread".into(),
    };
    let read = || {
        let (tx, rx) = mpsc::channel();
        let result = store.session_spend(key.clone(), Arc::new(move || tx.send(()).unwrap()));
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        result.try_recv()
    };
    assert_eq!(read(), Ok(SessionSpend::default()));
    let db = Connection::open(dir.path().join("usage-v1.sqlite3")).unwrap();
    db.execute("ALTER TABLE turns RENAME TO unavailable", [])
        .unwrap();
    assert_eq!(read(), Err(mpsc::TryRecvError::Disconnected));
    db.execute("ALTER TABLE unavailable RENAME TO turns", [])
        .unwrap();
    assert_eq!(read(), Ok(SessionSpend::default()));
}

#[test]
fn spend_migration_never_labels_legacy_estimates_as_reported() {
    let dir = storage_dir("usage-migration");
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
    let dir = storage_dir("usage-mixed");
    let store = Store::default();
    store.open(&dir.path().join("workspace.json"));
    store.record(row);
    let stats = store.stats(None, &OpenCodeStatsFilter::default()).unwrap();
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

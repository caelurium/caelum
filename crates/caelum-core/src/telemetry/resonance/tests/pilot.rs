use super::*;
use crate::{
    application::{Conversation, Provider, Scope},
    telemetry::Tracking,
};
use opentelemetry_proto::tonic::trace::v1::span::Event;
use serde_json::json;
use std::sync::atomic::Ordering;
use Value::{IntValue, StringValue};

type Stream = Vec<(&'static str, serde_json::Value)>;

fn stream() -> Stream {
    vec![
        (
            "session.execution.started",
            json!({"_created":1000, "executionID":"private-turn", "modelID":"private-model"}),
        ),
        (
            "session.step.started",
            json!({"_created":1010,"assistantMessageID":"private-message"}),
        ),
        (
            "session.step.first-token",
            json!({"_created":1025,"assistantMessageID":"private-message"}),
        ),
        ("session.text.delta", json!({"delta":"private-answer"})),
        (
            "session.tool.input.started",
            json!({"_created":1030,"id":"private-agent","name":"subagent"}),
        ),
        (
            "session.tool.called",
            json!({"_created":1050,"id":"private-agent","input":{"prompt":"private-prompt","background":true}}),
        ),
        (
            "session.tool.called",
            json!({"_created":1060,"id":"private-tool","name":"private-plugin","input":{"command":"private-command"}}),
        ),
        (
            "session.tool.failed",
            json!({"_created":1070,"id":"private-tool","error":"private-error"}),
        ),
        (
            "session.tool.success",
            json!({"_created":1080,"id":"private-agent","output":"private-output","metadata":{"sessionID":"private-child"}}),
        ),
        (
            "session.step.ended",
            json!({"_created":1100,"assistantMessageID":"private-message",
            "tokens":{"input":20,"cache":{"read":3,"write":5},"output":11,"reasoning":8},"cost":0.25}),
        ),
        (
            "session.compaction.started",
            json!({"_created":1110,"inputID":"private-input"}),
        ),
        (
            "session.execution.succeeded",
            json!({"_created":1200,"executionID":"private-turn"}),
        ),
    ]
}

fn play(stream: &Stream, enabled: bool) -> Record {
    let mut tracking = Tracking::default();
    tracking.execution_enabled = enabled;
    let scope = Scope {
        provider: Provider::OpenCode,
        project: "/private-checkout".into(),
    };
    let conversation = Conversation::default();
    stream
        .iter()
        .find_map(|(method, data)| {
            tracking.event(&scope, "private-session", None, method, data, &conversation)
        })
        .unwrap()
}

pub(super) fn body() -> Vec<u8> {
    encode(&play(&stream(), true), "demo", Some("demo")).unwrap()
}

#[test]
fn opt_in_needs_one_existing_alias_and_respects_exclusions() {
    let config = Config::parse(
        br#"{"/repo":"demo","/excluded":"","/other":"other","execution_project":"demo"}"#,
    )
    .unwrap();
    assert!(!config.projects.contains_key("execution_project"));
    assert!(config.collect("/repo", None));
    assert!(config.collect("/linked", Some("/repo")));
    assert!(!config.collect("/excluded", Some("/repo")));
    assert!(!config.collect("/other", Some("/repo")));
    assert!(!config.collect("/unknown", None));
    assert!(Config::parse(br#"{"execution_project":"demo"}"#).is_none());
    for bytes in [
        r#"{"/repo":"demo"}"#,
        r#"{"/repo":"demo","execution_project":"missing"}"#,
        r#"{"/repo":"demo","execution_project":["demo"]}"#,
        r#"{"/repo":"demo","execution_project":""}"#,
    ] {
        let config = Config::parse(bytes.as_bytes()).unwrap();
        assert_eq!(alias(&config.projects, "/repo"), Some("demo"));
        assert!(!config.collect("/repo", None));
        assert!(config.execution_project.is_none());
    }
}

#[test]
fn pilot_adds_only_allowlisted_evidence_to_the_original_billed_span() {
    let off = play(&stream(), false);
    assert!(off.execution.is_none());
    let legacy = encode(&off, "demo", None).unwrap();
    assert_eq!(
        legacy,
        encode(&play(&stream(), true), "demo", Some("other")).unwrap()
    );
    let mut expected = ExportTraceServiceRequest::decode(legacy.as_slice()).unwrap();
    let resource = &mut expected.resource_spans[0];
    let version = &mut resource.resource.as_mut().unwrap().attributes[1];
    assert_eq!(*version, attr("resonance.version", IntValue(1)));
    *version = attr("resonance.version", IntValue(3));
    let span = &mut resource.scope_spans[0].spans[0];
    assert_eq!(span.attributes.len(), 7);
    assert!(span
        .attributes
        .contains(&attr("resonance.input_tokens", IntValue(28))));
    assert!(span
        .attributes
        .contains(&attr("resonance.output_tokens", IntValue(19))));
    assert!(span
        .attributes
        .contains(&attr("resonance.cost_usd_micros", IntValue(250000))));
    assert!(span.events.is_empty());
    span.attributes.extend([
        attr("resonance.fresh_input_tokens", IntValue(20)),
        attr("resonance.cache_read_tokens", IntValue(3)),
        attr("resonance.cache_write_tokens", IntValue(5)),
        attr("resonance.text_output_tokens", IntValue(11)),
        attr("resonance.reasoning_tokens", IntValue(8)),
        attr("resonance.requests", IntValue(1)),
        attr("resonance.tool_calls", IntValue(2)),
        attr("resonance.compactions", IntValue(1)),
    ]);
    span.events = vec![
        Event {
            name: "request".into(),
            time_unix_nano: 1_010_000_000,
            attributes: vec![
                attr("resonance.duration_us", IntValue(90000)),
                attr("resonance.first_token_us", IntValue(15000)),
            ],
            ..Default::default()
        },
        Event {
            name: "tool".into(),
            time_unix_nano: 1_050_000_000,
            attributes: vec![
                attr("resonance.duration_us", IntValue(30000)),
                attr("resonance.class", StringValue("agent".into())),
                attr("resonance.outcome", StringValue("success".into())),
                attr("resonance.mode", StringValue("background".into())),
            ],
            ..Default::default()
        },
        Event {
            name: "tool".into(),
            time_unix_nano: 1_060_000_000,
            attributes: vec![
                attr("resonance.duration_us", IntValue(10000)),
                attr("resonance.class", StringValue("other".into())),
                attr("resonance.outcome", StringValue("failure".into())),
            ],
            ..Default::default()
        },
    ];
    let wire = body();
    assert!(!String::from_utf8_lossy(&wire).contains("private"));
    assert_eq!(wire, expected.encode_to_vec());
}

fn pilot_span(row: &Record) -> Span {
    let wire = encode(row, "demo", Some("demo")).unwrap();
    let mut request = ExportTraceServiceRequest::decode(wire.as_slice()).unwrap();
    request.resource_spans[0].scope_spans[0]
        .spans
        .pop()
        .unwrap()
}

#[test]
fn reopening_after_an_offline_drop_does_not_rebill_or_replay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.json");
    for offline in [true, false] {
        let store = Store::default();
        let (exporter, mut rx) = queue();
        if offline {
            rx.close();
        }
        assert!(store.export.set(Some(exporter)).is_ok());
        store.open(&path);
        store.record(play(&stream(), true));
        let stored: (u64, u64, u64) = store
            .jobs
            .get()
            .unwrap()
            .call(|state| {
                // Dropping Store only closes the mailbox. Finish WAL cleanup before reopening.
                let db = std::mem::replace(state, Err("closed".into())).unwrap();
                let totals = db
                    .query_row(
                        "SELECT count(*), sum(input_tokens), sum(output_tokens) FROM turns",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .unwrap();
                db.close().unwrap();
                totals
            })
            .unwrap();
        assert_eq!(stored, (1, 20, 11));
        assert_eq!(store.dropped.load(Ordering::Relaxed), 0);
        assert!(rx.is_empty());
        let exporter = store.export.get().unwrap().as_ref().unwrap();
        let mut window = Window::new();
        window.collect(&exporter.observations, &exporter.projects);
        let health: serde_json::Value = serde_json::from_str(&window.header(0, 0)).unwrap();
        assert_eq!(health["dropped"], u64::from(offline));
    }
}

#[test]
fn omit_missing_or_inconsistent_buckets_instead_of_exporting_zero() {
    let mut row = turn();
    row.meter = Meter::inclusive(&json!({
        "inputTokens":10, "cachedInputTokens":9, "cachedWriteTokens":2,
        "outputTokens":5, "reasoningOutputTokens":0
    }))
    .unwrap();
    let span = pilot_span(&row);
    assert!(!span
        .attributes
        .iter()
        .any(|a| a.key == "resonance.cache_write_tokens"));
    assert!(span
        .attributes
        .contains(&attr("resonance.reasoning_tokens", IntValue(0))));
    assert!(span.events.is_empty());
    let mut events = stream();
    events.insert(
        events.len() - 1,
        (
            "session.step.ended",
            json!({"_created":1150,
        "tokens":{"input":1,"cache":{"read":2,"write":0},"output":1}}),
        ),
    );
    let span = pilot_span(&play(&events, true));
    assert!(span
        .attributes
        .contains(&attr("resonance.fresh_input_tokens", IntValue(21))));
    assert!(!span.attributes.iter().any(|a| matches!(
        a.key.as_str(),
        "resonance.text_output_tokens" | "resonance.reasoning_tokens"
    )));
}

#[test]
fn never_synthesize_times_or_attach_stale_or_out_of_range_evidence() {
    let mut events = stream();
    events[2].1["_created"] = 1101.into();
    events[5].1["started"] = 999.into();
    events[7].1["_created"] = 1201.into();
    let end = events.pop().unwrap();
    events.extend([
        ("session.tool.called", json!({"id":"a","_created":1150})),
        ("session.tool.success", json!({"id":"a","_created":1149})),
        ("session.tool.called", json!({"id":"b","_created":1150})),
        ("session.tool.success", json!({"id":"b"})),
        (
            "session.tool.called",
            json!({"id":"c","_created":1150,"executionID":"wrong"}),
        ),
        ("session.tool.success", json!({"id":"c","_created":1160})),
        ("session.tool.called", json!({"id":"d","_created":1170})),
        ("session.tool.success", json!({"id":"e","_created":1180})),
        end,
    ]);
    let span = pilot_span(&play(&events, true));
    assert_eq!(span.events.len(), 1);
    assert_eq!(
        span.events[0].attributes,
        vec![attr("resonance.duration_us", IntValue(90000))]
    );
    assert!(span
        .attributes
        .contains(&attr("resonance.tool_calls", IntValue(5))));
}

#[test]
fn cap_combined_events_but_count_all_starts() {
    let mut events = stream();
    let end = events.pop().unwrap();
    for n in 0..300 {
        events.push((
            "session.tool.called",
            json!({"id":n.to_string(),"name":"bash","_created":1200}),
        ));
        events.push((
            "session.tool.success",
            json!({"id":n.to_string(),"_created":1200}),
        ));
    }
    events.push(end);
    let span = pilot_span(&play(&events, true));
    assert_eq!(span.events.len(), 256);
    assert!(span
        .events
        .last()
        .unwrap()
        .attributes
        .contains(&attr("resonance.duration_us", IntValue(0))));
    assert!(span
        .attributes
        .contains(&attr("resonance.tool_calls", IntValue(302))));
}

#[test]
#[ignore = "manual matched execution overhead"]
fn matched_execution() {
    use std::hint::black_box;
    let events = stream();
    for stalled in [false, true] {
        let mut times = [vec![], vec![]];
        for round in 0..22 {
            for order in 0..2 {
                let i = (round + order) % 2;
                let enabled = i == 1;
                let (exporter, mut rx) = queue();
                if stalled {
                    for _ in 0..64 {
                        exporter.submit(play(&events, enabled));
                    }
                }
                let mut elapsed = Duration::ZERO;
                for _ in 0..1024 {
                    let start = Instant::now();
                    let row = play(black_box(&events), enabled);
                    elapsed += start.elapsed();
                    exporter.submit(row);
                    if !stalled {
                        let row = rx.try_recv().unwrap();
                        black_box(encode(&row, "demo", enabled.then_some("demo")).unwrap());
                    }
                }
                if round > 1 {
                    times[i].push(elapsed.as_nanos() / 1024);
                }
            }
        }
        for (i, samples) in times.iter_mut().enumerate() {
            samples.sort_unstable();
            let enabled = i == 1;
            let bytes = encode(&play(&events, enabled), "demo", enabled.then_some("demo"))
                .unwrap()
                .len();
            println!(
                "stalled={stalled} pilot={enabled} bytes={bytes} median={} p95={} ns/turn",
                (samples[9] + samples[10]) / 2,
                samples[18]
            );
        }
    }
}

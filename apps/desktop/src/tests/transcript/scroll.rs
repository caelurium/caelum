use super::*;
use crate::latency::scroll::{DISTANCE, STEPS, background, workspace};
use serde_json::json;
use std::time::Instant;

fn runtime() -> Runtime<Workspace> {
    mounted(workspace())
}

fn mounted(state: Workspace) -> Runtime<Workspace> {
    mount(state, (800.0, 948.0), 2.0, 0.6)
}

fn add_media_history(state: &mut Workspace) {
    use caelum_core::application::{Attachment, Provider};
    let image = Attachment::image(
        "icon.png".into(),
        include_bytes!("../../../assets/icon.png"),
    )
    .unwrap();
    let turns: Vec<_> = (0..100).map(|n| {
        let mut content = vec![json!({"type":"text","text":"Review this change."})];
        if n % 20 == 19 {
            content.push(json!({"type":"image","url":image.content,"name":image.path}));
        }
        json!({"id":format!("media-{n}"),"status":"completed","items":[
            {"id":format!("user-{n}"),"type":"userMessage","content":content},
            {"id":format!("patch-{n}"),"type":"fileChange","status":"completed",
             "changes":[{"path":"src/main.rs","kind":{"type":"update"},"diff":"@@ -1 +1 @@\n-old\n+new\n"}]},
            {"id":format!("reply-{n}"),"type":"agentMessage","text":"Updated the source."}
        ]})
    }).collect();
    let conversation = &mut state.live.as_mut().unwrap().app.sessions[1].conversation;
    *conversation = Default::default();
    conversation.history(Provider::Codex, &turns, false);
    assert!(conversation.entries.iter().any(|e| !e.media.is_empty()));
}

#[test]
#[ignore = "opt-in session cycling and process RSS profile; run alone"]
fn transcript_residency_profile() {
    use crate::latency::{Scenario, workspace as fixture};
    use crate::live::transcript::work_fold::Row;
    let rss = || procwatch::usage().resident;
    for (name, scenario) in [
        ("small", Scenario::Small),
        ("large", Scenario::Scroll { streaming: true }),
        ("media", Scenario::Scroll { streaming: true }),
    ] {
        let before = rss();
        let start = Instant::now();
        let mut state = fixture(scenario);
        if name == "media" {
            add_media_history(&mut state);
        }
        let mut rt = mounted(state);
        let open_ms = start.elapsed().as_secs_f64() * 1000.;
        let mut samples = vec![rss()];
        let mut switches = Vec::new();
        let mut inputs = Vec::new();
        let count = rt.state.live.as_ref().unwrap().app.sessions.len();
        for _ in 0..10 {
            for index in (1..count).chain([0]) {
                let start = Instant::now();
                rt.update(|s, _| crate::live::select_session(s, index));
                rt.frame(1. / 60.);
                switches.push(start.elapsed().as_secs_f64() * 1000.);
                assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(index));
                if index == 0 {
                    click(&mut rt, "live-draft-0");
                    let start = Instant::now();
                    rt.paste("x");
                    rt.frame(1. / 60.);
                    inputs.push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
            for index in 1..count {
                rt.update(|s, _| crate::ui::tabs::close(s, &format!("local-{index}")));
                rt.frame(1. / 60.);
            }
            if count > 2 {
                rt.update_if(|s, _| background(s.live.as_mut().unwrap()));
                rt.frame(1. / 60.);
            }
            samples.push(rss());
        }
        assert_eq!(rt.state.live.as_ref().unwrap().drafts[0].text, "xxxxxxxxxx");
        drop(rt);
        let p95 = |mut times: Vec<f64>| {
            times.sort_by(f64::total_cmp);
            times[times.len() * 95 / 100]
        };
        eprintln!(
            "{}",
            json!({"workload":name,"open_ms":open_ms,"switch_p95_ms":p95(switches),
            "input_p95_ms":p95(inputs),"row_bytes":size_of::<Row>(),"rss_before":before,
            "rss_cycles":samples,"rss_after_drop":rss()})
        );
    }
}

#[test]
#[ignore = "opt-in release scroll CPU profile; run alone"]
fn transcript_scrollback_profile() {
    for streaming in [false, true] {
        let mut rt = runtime();
        if std::env::var_os("CAELUM_PROFILE_MONITOR").is_some() {
            rt.update(|s, tx| {
                crate::monitor::toggle(
                    s,
                    Some(caelum_core::application::MonitorKind::Performance),
                    tx,
                )
            });
            advance(&mut rt, 0.3);
        }

        let [left, top, _, height] = element(&rt, "live-transcript-0").rect;
        let (x, y) = (left + 2.0, top + height / 2.0);
        let commits = rt.stats.commits;
        let start_y = rt.state.live.as_ref().unwrap().reading_position(0).offset[1];
        let mut frames = Vec::new();
        let mut committed = Vec::new();
        let mut midpoint_y = start_y;
        for step in 0..STEPS {
            let start = Instant::now();
            if streaming && step % 6 == 0 {
                rt.update_if(|s, _| background(s.live.as_mut().unwrap()));
            }
            let before = rt.stats.commits;
            rt.wheel(
                x,
                y,
                if step < STEPS / 2 {
                    DISTANCE
                } else {
                    -DISTANCE
                },
            );
            rt.frame(1.0 / 120.0);
            let elapsed = start.elapsed().as_secs_f64() * 1000.0;
            if step == STEPS / 2 - 1 {
                midpoint_y = rt.state.live.as_ref().unwrap().reading_position(0).offset[1];
            }
            frames.push(elapsed);
            if rt.stats.commits != before {
                committed.push(elapsed);
            }
        }
        let end_y = rt.state.live.as_ref().unwrap().reading_position(0).offset[1];
        assert!(
            start_y - midpoint_y > 10_000.0,
            "outward pass must scroll the transcript"
        );
        assert!(
            end_y - midpoint_y > 10_000.0,
            "return pass must scroll the transcript"
        );
        let stats = |mut values: Vec<f64>| {
            if values.is_empty() {
                return serde_json::Value::Null;
            }
            values.sort_by(f64::total_cmp);
            json!({"count":values.len(),"p50_ms":values[values.len()/2],"p95_ms":values[values.len()*95/100],"p99_ms":values[values.len()*99/100],"max_ms":values.last().unwrap(),"over_8_33_ms":values.iter().filter(|t| **t > 1000.0/120.0).count()})
        };
        eprintln!(
            "{}",
            json!({"workload":if streaming {"scroll-streaming"} else {"scroll"},"frames":stats(frames),"committed_frames":stats(committed),"commits":rt.stats.commits-commits,"start_y":start_y,"midpoint_y":midpoint_y,"end_y":end_y})
        );
    }
}

//! Completed-turn work folding fixtures.
use crate::Workspace;

pub(super) fn fold(s: &mut Workspace, name: &str) {
    use caelum_core::application::Provider;
    use serde_json::json;

    let now = caelum_core::application::presentation::now();
    let l = s.live.as_mut().unwrap();
    let session = &mut l.app.sessions[0];
    session.scope.provider = Provider::OpenCode;
    session.remote_id = Some("ses_work_fold".into());
    session.conversation = Default::default();
    let messages = match name {
        "work-fold-live" => vec![
            json!({"id":"prompt","type":"user","text":"Trace the retry timer and keep the fallback when a manual disconnect arrives.","time":{"created":0}}),
            json!({"id":"work","type":"assistant","time":{"created":1000},"content":[
                {"id":"think","type":"reasoning","text":"Check where the retry timer is armed, then verify the fallback before editing.","time":{"completed":3000}},
                {"id":"read","type":"tool","name":"read","state":{"status":"completed","input":{"filePath":"src/retry.rs"},"content":[{"type":"text","text":"fn arm(session: &Session) { timer.arm(); }"}],"time":{"start":2000,"end":5000}}},
                {"id":"run","type":"tool","name":"bash","state":{"status":"completed","input":{"command":"cargo test retry"},"metadata":{"exit":0,"durationMs":48000},"content":[{"type":"text","text":"test result: ok. 18 passed; 0 failed"}],"time":{"start":6000,"end":54000}}},
                {"id":"patch","type":"tool","name":"apply_patch","state":{"status":"completed","input":{"path":"src/retry.rs","patch":"@@ -42,3 +42,3 @@\n-    timer.arm();\n+    timer.arm_after_disconnect();"},"content":[{"type":"text","text":"Updated src/retry.rs"}],"time":{"start":55000,"end":74000}}},
                {"id":"verify","type":"tool","name":"bash","state":{"status":"running","input":{"command":"cargo test --workspace"},"time":{"start":now.saturating_sub(12_000)},"content":[{"type":"text","text":"Compiling caelum-core…\nRunning retry tests…"}]}}
            ]}),
        ],
        "work-fold-failed" => vec![
            json!({"id":"prompt","type":"user","text":"Trace the retry timer and keep the fallback when a manual disconnect arrives.","time":{"created":0}}),
            json!({"id":"work","type":"assistant","time":{"created":1000,"completed":82000},"content":[
                {"id":"failed","type":"tool","name":"bash","state":{"status":"error","input":{"command":"cargo test retry"},"error":"The retry test failed before the timer was re-armed.","metadata":{"exit":101,"durationMs":7000},"content":[{"type":"text","text":"test result: FAILED. 17 passed; 1 failed"}],"time":{"start":2000,"end":9000}}},
                {"id":"think","type":"reasoning","text":"The first attempt ran too early; re-check the disconnect path before re-arming.","time":{"completed":12000}},
                {"id":"read","type":"tool","name":"read","state":{"status":"completed","input":{"filePath":"src/retry.rs"},"content":[{"type":"text","text":"fn disconnect(session: &mut Session) { session.stop(); }"}],"time":{"start":13000,"end":16000}}},
                {"id":"run","type":"tool","name":"bash","state":{"status":"completed","input":{"command":"cargo test retry"},"metadata":{"exit":0,"durationMs":43000},"content":[{"type":"text","text":"test result: ok. 18 passed; 0 failed"}],"time":{"start":17000,"end":60000}}},
                {"type":"text","text":"The first attempt fired before the timer was re-armed. The fallback now waits for the disconnect path, and the retry tests pass.","time":{"completed":82000}}
            ]}),
            json!({"id":"idle","type":"idle","time":{"created":82000}}),
        ],
        _ => vec![
            json!({"id":"prompt","type":"user","text":"Trace the retry timer and keep the fallback when a manual disconnect arrives.","time":{"created":0}}),
            json!({"id":"work","type":"assistant","time":{"created":1000,"completed":75000},"content":[
                {"id":"think","type":"reasoning","text":"Check where the retry timer is armed, then verify the fallback before editing.","time":{"completed":3000}},
                {"id":"read","type":"tool","name":"read","state":{"status":"completed","input":{"filePath":"src/retry.rs"},"content":[{"type":"text","text":"fn arm(session: &Session) { timer.arm(); }"}],"time":{"start":2000,"end":5000}}},
                {"id":"run","type":"tool","name":"bash","state":{"status":"completed","input":{"command":"cargo test retry"},"metadata":{"exit":0,"durationMs":48000},"content":[{"type":"text","text":"test result: ok. 18 passed; 0 failed"}],"time":{"start":6000,"end":54000}}},
                {"id":"patch","type":"tool","name":"apply_patch","state":{"status":"completed","input":{"path":"src/retry.rs","patch":"@@ -42,3 +42,3 @@\n-    timer.arm();\n+    timer.arm_after_disconnect();"},"content":[{"type":"text","text":"Updated src/retry.rs"}],"time":{"start":55000,"end":74000}}},
                {"type":"text","text":"The retry timer now waits for a manual disconnect before it re-arms. The fallback stays available and the retry tests pass.","time":{"completed":75000}}
            ]}),
            json!({"id":"idle","type":"idle","time":{"created":75000}}),
        ],
    };
    session
        .conversation
        .history(Provider::OpenCode, &messages, false);
    if name == "work-fold-exit" {
        let run = session
            .conversation
            .entries
            .iter_mut()
            .find(|entry| entry.id == "opencode-tool-run")
            .unwrap();
        run.error.clear();
        run.metadata["exit"] = 1.into();
        run.output = "test result: FAILED. 17 passed; 1 failed".into();
    }
    if name == "work-fold-live" {
        session.conversation.set_working(true);
    }
    if name == "work-fold-expanded" {
        let entry = session
            .conversation
            .entries
            .iter()
            .find(|entry| {
                matches!(
                    entry.kind(),
                    caelum_core::application::EntryKind::Tool
                        | caelum_core::application::EntryKind::Reasoning
                )
            })
            .unwrap();
        let key = crate::live::transcript::work_fold::key(session, entry);
        l.expanded.insert((0, key));
    }
    l.sync_editors();
}

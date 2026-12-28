//! Work grouped before and after the reply arrives.
use crate::Workspace;

pub(super) fn scheduled_watch(s: &mut Workspace) {
    super::scene(s, "composer-empty");
    let session = &mut crate::live::live_mut(s).app.sessions[0];
    session.scope.provider = caelum_core::application::Provider::OpenCode;
    session.remote_id = Some("ses_fixture".into());
    let now = caelum_core::application::presentation::now();
    session.background_tasks = vec![caelum_core::opencode::BackgroundTask {
        name: "Merge watch".into(),
        next: Some(now + 45_000),
        last: Some(now - 15_000),
        expires: Some(now + 3_600_000),
        ..Default::default()
    }];
}

pub(super) fn expired_shell(s: &mut Workspace) {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    use caelum_core::opencode::ShellEnd;

    super::scene(s, "shells");
    let l = crate::live::live_mut(s);
    l.app.sessions[0].shells[0].command =
        "nova run --no-artifacts -- nix develop -c cargo test --locked --workspace".into();
    crate::shells::open(l, 0, "shell_fixture");
    let (request, _) = l
        .app
        .commands()
        .into_iter()
        .find(|(_, cmd)| matches!(cmd, Command::Task(Task::Shell { stop: false, .. })))
        .unwrap();
    l.apply(Event::Completed(
        request,
        Ok(Reply::Task(TaskReply::ShellEnded(
            ShellEnd::Released,
            String::new(),
        ))),
    ));
}

pub(super) fn codex(s: &mut Workspace) {
    use caelum_core::application::{Provider, presentation};
    use serde_json::json;

    let l = crate::live::live_mut(s);
    let session = &mut l.app.sessions[0];
    session.scope.provider = Provider::Codex;
    session.remote_id = Some("codex-work".into());
    let c = &mut session.conversation;
    *c = Default::default();
    let mut items = vec![
        json!({"id":"prompt","type":"userMessage","content":[{"text":"Check the retry timer and run the tests."}]}),
        json!({"id":"list","type":"commandExecution","command":["/bin/zsh","-lc","ls src"],
            "commandActions":[{"type":"listFiles","path":"src"}]}),
        json!({"id":"search","type":"commandExecution","command":"/bin/zsh -lc 'rg retry src'",
            "commandActions":[{"type":"search","query":"retry","path":"src"}]}),
        json!({"id":"image","type":"imageView","path":"assets/timer.png"}),
        json!({"id":"web","type":"webSearch","query":"Rust timer resolution"}),
        json!({"id":"mcp","type":"mcpToolCall","server":"docs","tool":"lookup",
            "arguments":{"symbol":"Instant"},"result":"Monotonically nondecreasing clock."}),
        json!({"id":"git","type":"commandExecution","command":"/bin/bash -lc 'git status'",
            "commandActions":[{"type":"unknown","command":"git status"}]}),
    ];
    for name in [
        "lib", "retry", "session", "clock", "timer", "client", "poll", "error", "tests",
    ] {
        let path = format!("src/{name}.rs");
        items.push(
            json!({"id":name,"type":"commandExecution","command":["cat",path],
            "commandActions":[{"type":"read","path":path}]}),
        );
    }
    c.history(
        Provider::Codex,
        &[json!({"id":"turn","status":"completed","items":items})],
        false,
    );
    c.apply(Provider::Codex, "item/started", &json!({
        "_created":presentation::now().saturating_sub(12_000), "turnId":"turn",
        "item":{"id":"verify","type":"commandExecution","command":["/bin/zsh","-lc","cargo test"]}
    }));
    l.sync_editors();
}

pub(super) fn fold(s: &mut Workspace, name: &str) {
    use caelum_core::application::Provider;
    use serde_json::json;

    if name == "work-fold-codex" {
        return codex(s);
    }
    let now = caelum_core::application::presentation::now();
    let l = s.live.as_mut().unwrap();
    let start = l.feed.displayed_at().saturating_sub(195_000);
    let session = &mut l.app.sessions[0];
    session.scope.provider = Provider::OpenCode;
    session.remote_id = Some("ses_work_fold".into());
    session.conversation = Default::default();
    let messages = match name {
        "work-fold-fetch" => vec![
            json!({"id":"prompt","type":"user","text":"Check Tokio’s timer docs against our retry loop.","time":{"created":start}}),
            json!({"id":"work","type":"assistant","time":{"created":start+1000},"content":[
                {"id":"read","type":"tool","name":"read","state":{"status":"completed","input":{"filePath":"src/retry.rs"},"time":{"start":start+1000,"end":start+1200}}},
                {"id":"guide","type":"tool","name":"web_fetch","state":{"status":"error","input":{"url":"https://tokio.rs/tokio/tutorial/timers/"},"error":"Page not found","metadata":{"statusCode":404},"time":{"start":start+1200,"end":start+1500}}},
                {"id":"docs","type":"tool","name":"webfetch","state":{
                    "status":"completed","metadata":{"statusCode":200},"time":{"start":start+1500,"end":start+1900},
                    "input":{"url":"https://docs.rs/tokio/latest/tokio/?search=tokio%3A%3Atime%3A%3Asleep&filter-crate=tokio#modules","format":"markdown"},
                    "content":[{"type":"text","text":"## Timers\n\nUse `sleep` for a single delay. **Intervals** track a recurring schedule."}]
                }},
                {"id":"sleep","type":"tool","name":"webFetch","state":{"status":"running","input":{"url":"https://docs.rs/tokio/latest/tokio/time/fn.sleep.html"},"time":{"start":now.saturating_sub(2_000)}}}
            ]}),
        ],
        "work-fold-live" => vec![
            json!({"id":"prompt","type":"user","text":"Trace the retry timer and keep the fallback when a manual disconnect arrives.","time":{"created":0}}),
            json!({"id":"work","type":"assistant","time":{"created":1000},"content":[
                {"id":"think","type":"reasoning","text":"Check where the retry timer is armed, then verify the fallback before editing.","time":{"completed":3000}},
                {"id":"read","type":"tool","name":"read","state":{"status":"completed","input":{"filePath":"src/retry.rs"},"content":[{"type":"text","text":"fn arm(session: &Session) { timer.arm(); }"}],"time":{"start":2000,"end":5000}}},
                {"id":"test","type":"tool","name":"read_file","state":{"status":"completed","input":{"filePath":"tests/disconnect.rs"},"content":[{"type":"text","text":"assert!(session.fallback_available());"}],"time":{"start":3000,"end":6000}}},
                {"id":"run","type":"tool","name":"bash","state":{"status":"completed","input":{"command":"cargo test retry"},"metadata":{"exit":0,"durationMs":48000},"content":[{"type":"text","text":"test result: ok. 18 passed; 0 failed"}],"time":{"start":6000,"end":54000}}},
                {"id":"patch","type":"tool","name":"apply_patch","state":{"status":"completed","input":{"path":"src/retry.rs","patch":"@@ -42,3 +42,3 @@\n-    timer.arm();\n+    timer.arm_after_disconnect();"},"content":[{"type":"text","text":"Updated src/retry.rs"}],"time":{"start":55000,"end":74000}}},
                {"id":"verify","type":"tool","name":"bash","state":{"status":"running","input":{"command":"cargo test --workspace"},"time":{"start":now.saturating_sub(12_000)},"content":[{"type":"text","text":"Compiling caelum-core…\nRunning retry tests…"}]}}
            ]}),
        ],
        "work-fold-failed" => vec![
            json!({"id":"prompt","type":"user","text":"Trace the retry timer and keep the fallback when a manual disconnect arrives.","time":{"created":start}}),
            json!({"id":"work","type":"assistant","time":{"created":start+1000,"completed":start+82000},"content":[
                {"id":"search","type":"tool","name":"grep","state":{"status":"error","input":{"path":"crates/caelum-core/src/application","pattern":"retry(?!ing)"},"error":{"type":"tool.execution","message":"Invalid regex pattern: rg: regex parse error:\nretry(?!ing)\nlook-around is not supported"},"time":{"start":start+1000,"end":start+1005}}},
                {"id":"failed","type":"tool","name":"bash","state":{"status":"error","input":{"command":"cargo test retry"},"error":"The retry test failed before the timer was re-armed.","metadata":{"exit":101,"durationMs":7000},"content":[{"type":"text","text":"test result: FAILED. 17 passed; 1 failed"}],"time":{"start":start+2000,"end":start+9000}}},
                {"id":"think","type":"reasoning","text":"The first attempt ran too early; re-check the disconnect path before re-arming.","time":{"completed":start+12000}},
                {"id":"read","type":"tool","name":"read","state":{"status":"completed","input":{"filePath":"src/retry.rs"},"content":[{"type":"text","text":"fn disconnect(session: &mut Session) { session.stop(); }"}],"time":{"start":start+13000,"end":start+16000}}},
                {"id":"run","type":"tool","name":"bash","state":{"status":"completed","input":{"command":"cargo test retry"},"metadata":{"exit":0,"durationMs":43000},"content":[{"type":"text","text":"test result: ok. 18 passed; 0 failed"}],"time":{"start":start+17000,"end":start+60000}}},
                {"type":"text","text":"The first attempt fired before the timer was re-armed. The fallback now waits for the disconnect path, and the retry tests pass.","time":{"completed":start+82000}}
            ]}),
            json!({"id":"idle","type":"idle","time":{"created":start+82000}}),
        ],
        _ => vec![
            json!({"id":"prompt","type":"user","text":"Trace the retry timer and keep the fallback when a manual disconnect arrives.","time":{"created":start}}),
            json!({"id":"work","type":"assistant","time":{"created":start+1000,"completed":start+75000},"content":[
                {"id":"think","type":"reasoning","text":"Check where the retry timer is armed, then verify the fallback before editing.","time":{"completed":start+3000}},
                {"id":"read","type":"tool","name":"read","state":{"status":"completed","input":{"filePath":"src/retry.rs"},"content":[{"type":"text","text":"fn arm(session: &Session) { timer.arm(); }"}],"time":{"start":start+2000,"end":start+5000}}},
                {"id":"run","type":"tool","name":"bash","state":{"status":"completed","input":{"command":"cargo test retry"},"metadata":{"exit":0,"durationMs":48000},"content":[{"type":"text","text":"test result: ok. 18 passed; 0 failed"}],"time":{"start":start+6000,"end":start+54000}}},
                {"id":"patch","type":"tool","name":"apply_patch","state":{"status":"completed","input":{"path":"src/retry.rs","patch":"@@ -42,3 +42,3 @@\n-    timer.arm();\n+    timer.arm_after_disconnect();"},"content":[{"type":"text","text":"Updated src/retry.rs"}],"time":{"start":start+55000,"end":start+74000}}},
                {"type":"text","text":"The retry timer now waits for a manual disconnect before it re-arms. The fallback stays available and the retry tests pass.","time":{"completed":start+75000}}
            ]}),
            json!({"id":"idle","type":"idle","time":{"created":start+75000}}),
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
        run.input = json!({"command":"python3 -c 'import subprocess\nresult = subprocess.run([\"cargo\", \"test\", \"retry\"])\nraise SystemExit(result.returncode)'"}).to_string();
        run.metadata["exit"] = 1.into();
        run.output = "test result: FAILED. 17 passed; 1 failed".into();
    }
    if matches!(name, "work-fold-live" | "work-fold-fetch") {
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

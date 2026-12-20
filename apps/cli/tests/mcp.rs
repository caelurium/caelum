use caelum_api::Server;
use caelum_core::application::{Provider, Scope, Workspace};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

#[test]
fn stdio_client_can_discover_and_prompt_an_existing_session() {
    let mut app = Workspace::default();
    let i = app.new_session(Scope {
        provider: Provider::Codex,
        project: "/one".into(),
    });
    let visible = app.new_session(Scope {
        provider: Provider::OpenCode,
        project: "/two".into(),
    });
    let history: Vec<_> = (1..=51)
        .map(|n| json!({"id":n.to_string(),"type":"user","text":n.to_string()}))
        .collect();
    app.sessions[visible]
        .conversation
        .history(Provider::OpenCode, &history, false);
    let state = std::env::temp_dir().join(format!("{}.json", app.sessions[i].local_id));
    let (tx, rx) = mpsc::channel();
    let mut server = Server::start(state.with_extension("api.json"), move || {
        let _ = tx.send(());
    })
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_caelum"))
        .env("CAELUM_STATE", state)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut request = |method: &str, params: Value| {
        let message = json!({"jsonrpc":"2.0","id":5,"method":method,"params":params});
        writeln!(input, "{message}").unwrap();
        if method == "tools/call" {
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            server.poll(&mut app, false);
        }
        let reply: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(reply["id"], 5);
        let result = &reply["result"];
        if method == "tools/call" {
            assert_eq!(result["isError"], false, "{reply}");
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
        } else {
            result.clone()
        }
    };
    let init = request("initialize", json!({"protocolVersion":"2025-06-18"}));
    assert_eq!(init["protocolVersion"], "2025-06-18");
    let tools = request("tools/list", json!({}));
    let tools = tools["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 8);
    let read = tools
        .iter()
        .find(|tool| tool["name"] == "sessions_read")
        .unwrap();
    assert_eq!(
        read["inputSchema"]["properties"]["cursor"]["type"],
        "string"
    );
    let create = tools
        .iter()
        .find(|tool| tool["name"] == "sessions_create")
        .unwrap();
    assert_eq!(
        create["inputSchema"]["required"],
        json!(["worktree", "provider"])
    );
    assert_eq!(
        create["inputSchema"]["properties"]["machine"]["type"],
        "string"
    );
    let list = request("tools/call", json!({"name":"sessions_list"}));
    let chat = &list[1]["id"];
    let latest = request(
        "tools/call",
        json!({"name":"sessions_read","arguments":{"id":chat}}),
    );
    let older = request(
        "tools/call",
        json!({"name":"sessions_read","arguments":{"id":chat,"cursor":latest["next_cursor"]}}),
    );
    assert_eq!(older["messages"].as_array().unwrap().len(), 1);
    assert_eq!(older["messages"][0]["text"], "1");
    assert!(older["next_cursor"].is_null());
    let id = &list[0]["id"];
    let sent = request(
        "tools/call",
        json!({"name":"sessions_send","arguments":{"id":id,"prompt":"review"}}),
    );
    assert_eq!(sent["id"], *id);
    assert_eq!(app.selected, Some(visible));
    assert!(app.sessions[i].submitting());
    drop(input);
    assert!(child.wait().unwrap().success());
}

use caelum_api::Server;
use caelum_core::application::{Provider, Scope, Workspace};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

#[cfg(unix)]
#[test]
fn chat_exposes_its_own_stdio_adapter_only_for_a_live_desktop() {
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let agy = root.join("agy");
    fs::write(
        &agy,
        include_str!("../../../crates/caelum-core/src/antigravity/tests/fixtures/server.py"),
    )
    .unwrap();
    fs::set_permissions(&agy, fs::Permissions::from_mode(0o755)).unwrap();
    let cli = Path::new(env!("CARGO_BIN_EXE_caelum"))
        .canonicalize()
        .unwrap();
    let state = root.join("custom workspace.json");
    let api = state.with_extension("api.json");
    let chat = |input: &[u8]| {
        let mut child = Command::new(&cli)
            .current_dir(&root)
            .env("HOME", &root)
            .env("CAELUM_ANTIGRAVITY_BIN", &agy)
            .env_remove("CAELUM_STATE")
            .env("CAELUM_RUNE_STATE", "custom workspace.json")
            .args(["chat", "--provider", "antigravity"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let server = Server::start(api.clone(), || {}).unwrap();
    let (out, err) = chat(b"need-permission-mcp-once\n/quit\n");
    assert!(out.contains("permission:allow"));
    assert!(!err.contains("Allow this action"));
    let stale = fs::read(&api).unwrap();
    drop(server);
    fs::write(api, stale).unwrap();
    let (out, err) = chat(b"need-permission-mcp\nalways\nneed-permission-once\nalways\n/quit\n");
    assert!(out.contains("permission:remember"));
    assert!(out.contains("permission:deny"));
    assert_eq!(err.matches("[y/N/always]").count(), 1);
    assert_eq!(err.matches("[y/N]").count(), 1);

    let requests: Vec<Value> = fs::read_to_string(root.join("mcp.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        json!(requests),
        json!([
            ["session/new", [{
                "name": "caelum", "command": cli, "args": ["mcp"],
                "env": [{"name": "CAELUM_STATE", "value": state}]
            }]],
            ["session/new", []]
        ])
    );
}

#[test]
fn stdio_client_can_discover_prompt_and_manage_sessions() {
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
    let root = state.with_extension("projects");
    let [primary, member] = ["primary", "member"].map(|name| {
        let path = root.join(name);
        assert!(Command::new("git")
            .args(["init", "-q"])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let path = path.canonicalize().unwrap();
        app.projects
            .push(serde_json::from_value(json!({"path":path,"name":name})).unwrap());
        path
    });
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
    let mut rpc = |method: &str, params: Value| {
        let message = json!({"jsonrpc":"2.0","id":5,"method":method,"params":params});
        writeln!(input, "{message}").unwrap();
        if method == "tools/call" {
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            server.poll(&mut app, false);
        }
        let reply: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(reply["id"], 5);
        reply["result"].clone()
    };
    let mut request = |method: &str, params: Value| {
        let result = rpc(method, params);
        if method == "tools/call" {
            assert_eq!(result["isError"], false, "{result}");
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
        } else {
            result
        }
    };
    let init = request("initialize", json!({"protocolVersion":"2025-06-18"}));
    assert_eq!(init["protocolVersion"], "2025-06-18");
    let tools = request("tools/list", json!({}));
    let tools = tools["tools"].as_array().unwrap();
    let mut names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let mut expected = caelum_core::desktop::MCP_TOOLS.to_vec();
    names.sort_unstable();
    expected.sort_unstable();
    assert_eq!(names, expected);
    let archive = tools
        .iter()
        .find(|tool| tool["name"] == "sessions_archive")
        .unwrap();
    let schema = &archive["inputSchema"];
    assert_eq!(schema["required"], json!(["id"]));
    assert_eq!(schema["properties"]["id"]["format"], "uuid");
    assert_eq!(schema["properties"]["archived"]["type"], "boolean");
    assert_eq!(schema["properties"]["archived"]["default"], true);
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
    let schema = &create["inputSchema"];
    assert_eq!(schema["if"]["required"], json!(["machine"]));
    assert!(schema["properties"]["provider"]["enum"]
        .as_array()
        .unwrap()
        .contains(&json!("antigravity")));
    assert_eq!(
        schema["then"]["properties"]["provider"]["enum"],
        json!(["opencode", "codex"])
    );
    for key in ["model", "effort", "variant", "title", "expected_branch"] {
        assert_eq!(schema["else"]["properties"][key], false);
    }
    assert_eq!(
        schema["properties"]["projects"]["items"]["properties"]["access"]["enum"],
        json!(["read", "write"])
    );
    for route in ["then", "else"] {
        let branch = &schema[route];
        assert_eq!(
            branch["if"]["properties"]["provider"]["enum"],
            json!(["codex"])
        );
        assert_eq!(
            branch["else"]["properties"]["projects"]["items"]["properties"]["access"]["enum"],
            json!(["write"])
        );
    }
    let list = &tools
        .iter()
        .find(|tool| tool["name"] == "worktrees_list")
        .unwrap()["inputSchema"];
    assert_eq!(list["if"]["required"], json!(["worktree"]));
    assert_eq!(list["then"]["required"], json!(["machine"]));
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
    let projects = json!([{"worktree":member,"access":"read"}]);
    let group = json!({"worktree":primary,"projects":projects});
    request(
        "tools/call",
        json!({"name":"groups_save","arguments":{"name":"pair","group":group}}),
    );
    let groups = request("tools/call", json!({"name":"groups_list"}));
    assert_eq!(groups["pair"], group);
    let created = request(
        "tools/call",
        json!({"name":"sessions_create","arguments":{
            "provider":"codex","worktree":primary,"group":"pair"
        }}),
    );
    let session = &created["id"];
    assert_eq!(created["projects"], projects);
    let updated = request(
        "tools/call",
        json!({"name":"sessions_projects","arguments":{
            "id":session,"projects":[{"worktree":member,"access":"write"}]
        }}),
    );
    assert_eq!(updated["id"], *session);
    request(
        "tools/call",
        json!({"name":"groups_delete","arguments":{"name":"pair"}}),
    );
    let status = request(
        "tools/call",
        json!({"name":"sessions_status","arguments":{"id":session}}),
    );
    assert_eq!(status["projects"][0]["access"], "write");
    let archived = request(
        "tools/call",
        json!({"name":"sessions_archive","arguments":{"id":session}}),
    );
    assert_eq!(archived["id"], *session);
    assert_eq!(archived["status"], "archived");
    assert_eq!(
        request(
            "tools/call",
            json!({"name":"sessions_status","arguments":{"id":session}}),
        ),
        archived
    );
    let restored = request(
        "tools/call",
        json!({"name":"sessions_archive","arguments":{"id":session,"archived":false}}),
    );
    assert_eq!(restored, status);
    let busy = rpc(
        "tools/call",
        json!({"name":"sessions_archive","arguments":{"id":id,"archived":true}}),
    );
    assert_eq!(busy["isError"], true);
    assert!(busy["content"][0]["text"]
        .as_str()
        .unwrap()
        .starts_with("409"));
    std::fs::remove_dir_all(root).unwrap();
    assert_eq!(app.selected, Some(visible));
    assert!(app.sessions[i].submitting());
    drop(input);
    assert!(child.wait().unwrap().success());
}

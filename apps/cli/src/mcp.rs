//! Line-delimited MCP stdio adapter. The desktop owns all session state.
use caelum_core::application::Store;
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, Write},
    path::Path,
    time::Duration,
};

type Error = Box<dyn std::error::Error>;

pub fn run(register: bool) -> Result<(), Error> {
    if register {
        let status = std::process::Command::new("opencode")
            .args(["mcp", "add", "caelum", "--global", "--"])
            .arg(std::env::current_exe()?)
            .arg("mcp")
            .status()?;
        if !status.success() {
            return Err(format!("OpenCode registration failed: {status}").into());
        }
        return Ok(());
    }
    let path = Store::default_path().with_extension("api.json");
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?;
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let reply = match serde_json::from_str(&line) {
            Ok(request) => dispatch(request, &client, &path),
            Err(_) => Some(failure(Value::Null, -32700, "Parse error")),
        };
        if let Some(reply) = reply {
            writeln!(out, "{reply}")?;
            out.flush()?;
        }
    }
    Ok(())
}

fn tools() -> Value {
    let id = json!({"type":"string","format":"uuid"});
    let prompt = json!({"type":"string","minLength":1});
    let definitions=[
        ("sessions_list","List sessions across all Caelum projects",json!({}),json!([])),
        ("sessions_status","Get status, queue depth and errors for a session",json!({"id":id}),json!(["id"])),
        ("sessions_read","Read recent messages; pass next_cursor as cursor for older messages until null. Retry the same arguments if loading. Legacy offset cannot be combined with cursor.",
            json!({"id":id,"cursor":{"type":"string","minLength":1},"offset":{"type":"integer","minimum":0}}),json!(["id"])),
        ("sessions_create","Create a background session in an available worktree, optionally with an initial prompt",
            json!({"worktree":{"type":"string"},"provider":{"type":"string","enum":["codex","opencode","antigravity"]},"prompt":prompt}),json!(["worktree","provider"])),
        ("sessions_send","Submit a literal prompt to an existing session. Busy sessions queue the work.",
            json!({"id":id,"prompt":prompt}),json!(["id","prompt"])),
        ("worktrees_list","List open Caelum checkout paths and availability",json!({}),json!([])),
    ];
    Value::Array(definitions.into_iter().map(|(name,description,properties,required)|
        json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})
    ).collect())
}

fn failure(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn dispatch(request: Value, client: &Client, path: &Path) -> Option<Value> {
    if request["jsonrpc"] != "2.0" || !request["method"].is_string() {
        return Some(failure(Value::Null, -32600, "Invalid request"));
    }
    let id = request.get("id")?.clone();
    let params = &request["params"];
    let result = match request["method"].as_str()? {
        "initialize" => {
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| ["2024-11-05", "2025-03-26", "2025-06-18"].contains(v))
                .unwrap_or("2025-11-25");
            json!({"protocolVersion":version,"capabilities":{"tools":{}},
                "serverInfo":{"name":"caelum","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":tools()}),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Some(failure(id, -32602, "Missing tool name"));
            };
            let (text, error) = match call(client, path, name, &params["arguments"]) {
                Ok(value) => (value.to_string(), false),
                Err(error) => (error.to_string(), true),
            };
            json!({"content":[{"type":"text","text":text}],"isError":error})
        }
        _ => return Some(failure(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

fn call(client: &Client, path: &Path, name: &str, args: &Value) -> Result<Value, Error> {
    // Re-read on every call so the MCP process survives a desktop restart.
    let record: Value = serde_json::from_slice(
        &fs::read(path).map_err(|_| "Open Caelum Desktop to use session tools")?,
    )?;
    let port = record["port"]
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())
        .ok_or("Invalid desktop port")?;
    let token = record["token"].as_str().ok_or("Missing desktop token")?;
    let base = format!("http://127.0.0.1:{port}/api");
    let session = || {
        let id = args["id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
            .ok_or("Invalid session id")?;
        Ok::<_, Error>(format!("{base}/sessions/{id}"))
    };
    let request = match name {
        "sessions_list" => client.get(format!("{base}/sessions")),
        "worktrees_list" => client.get(format!("{base}/worktrees")),
        "sessions_create" => client.post(format!("{base}/sessions")).json(args),
        "sessions_status" => client.get(session()?),
        "sessions_read" => {
            let read = client.get(format!("{}/messages", session()?));
            match (args.get("cursor"), args.get("offset")) {
                (None, None) => read,
                (Some(cursor), None) => {
                    read.query(&[("cursor", cursor.as_str().ok_or("Invalid cursor")?)])
                }
                (None, Some(offset)) => {
                    read.query(&[("offset", offset.as_u64().ok_or("Invalid offset")?)])
                }
                (Some(_), Some(_)) => return Err("Expected either cursor or offset".into()),
            }
        }
        "sessions_send" => client
            .post(format!("{}/prompt", session()?))
            .json(&json!({"prompt":args["prompt"]})),
        _ => return Err("Unknown Caelum tool".into()),
    };
    let response = request.bearer_auth(token).send()?;
    let status = response.status();
    let data: Value = response.json()?;
    if !status.is_success() {
        return Err(format!(
            "{status}: {}",
            data["error"].as_str().unwrap_or("Desktop request failed")
        )
        .into());
    }
    Ok(data)
}

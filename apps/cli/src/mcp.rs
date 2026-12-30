//! Line-delimited MCP stdio adapter. The desktop owns all session state.
use caelum_core::application::Store;
use reqwest::blocking::Client;
use serde_json::{json, Map, Value};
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
    let client = client(Duration::from_secs(15))?;
    // Independent JSON-RPC IDs may complete out of order. Keep a slow SSH
    // handshake from blocking status and follow-up calls on this same client.
    let (send, receive) = std::sync::mpsc::sync_channel::<String>(16);
    let receive = std::sync::Mutex::new(receive);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| -> io::Result<()> {
                    loop {
                        let line = receive.lock().unwrap().recv();
                        let Ok(line) = line else { return Ok(()) };
                        let reply = match serde_json::from_str(&line) {
                            Ok(request) => dispatch(request, &client, &path),
                            Err(_) => Some(failure(Value::Null, -32700, "Parse error")),
                        };
                        if let Some(reply) = reply {
                            let mut out = io::stdout().lock();
                            writeln!(out, "{reply}")?;
                            out.flush()?;
                        }
                    }
                })
            })
            .collect();
        for line in io::stdin().lock().lines() {
            send.send(line?)?;
        }
        drop(send);
        for worker in workers {
            worker.join().expect("MCP worker panicked")?;
        }
        Ok(())
    })
}

fn tools() -> Value {
    let id = json!({"type":"string","format":"uuid"});
    let prompt = json!({"type":"string","minLength":1});
    let remote = caelum_api::ssh_schema("ssh_sessions_create");
    let mut create = remote["properties"].clone();
    create["provider"]["enum"] = json!(["codex", "opencode", "antigravity"]);
    create["worktree"] = json!({"type":"string","minLength":1,"description":"Open local checkout or absolute remote Git root with machine"});
    let add = caelum_api::ssh_schema("worktrees_create");
    let group = caelum_api::group_schema();
    create["group"]["description"] = json!("Saved group. Supply the primary worktree on the selected machine. Explicit projects replace the saved list.");
    let definitions=[
        ("groups_list","List saved project groups and their machines",json!({}),json!([])),
        ("groups_save","Save or replace a named group of checkouts on one machine",json!({"machine":create["machine"],"name":{"type":"string"},"group":group}),json!(["name","group"])),
        ("groups_delete","Forget a group without changing sessions or checkouts",json!({"name":{"type":"string"}}),json!(["name"])),
        ("sessions_projects","Replace additional checkouts on the idle session’s machine. Read-only requires Codex. Use [] to clear.",json!({"id":id,"projects":create["projects"]}),json!(["id","projects"])),
        ("sessions_list","List sessions across all Caelum projects",json!({}),json!([])),
        ("sessions_status","Get status, queue depth and errors for a session",json!({"id":id}),json!(["id"])),
        ("sessions_read","Read recent messages; pass next_cursor as cursor for older messages until null. Retry the same arguments if loading. Legacy offset cannot be combined with cursor.",
            json!({"id":id,"cursor":{"type":"string","minLength":1},"offset":{"type":"integer","minimum":0}}),json!(["id"])),
        ("sessions_create","Create a Desktop session. Remote: supply machine ID, absolute worktree and opencode or codex. SSH only: model, effort or variant, title and expected_branch. Read-only requires Codex. Never switches branches.",
            create,json!(["worktree","provider"])),
        ("sessions_send","Submit a literal prompt to an existing session. Busy sessions queue the work.",
            json!({"id":id,"prompt":prompt}),json!(["id","prompt"])),
        ("sessions_archive","Archive an idle session by ID. Set archived to false to restore it. Returns the updated session summary.",
            json!({"id":id,"archived":{"type":"boolean","default":true}}),json!(["id"])),
        ("machines_list","List saved SSH machines and registered Boat VMs with their IDs",json!({}),json!([])),
        ("worktrees_list","List open local checkouts, or with machine discover SSH repositories and linked worktrees or list registered Boat checkouts. Supply worktree with machine to inspect one absolute remote path.",caelum_api::ssh_schema("ssh_worktrees_list")["properties"].take(),json!([])),
        ("worktrees_create","Create a fresh linked worktree and branch from base on the saved SSH machine. Returns its absolute path.",add["properties"].clone(),add["required"].clone()),
    ];
    Value::Array(definitions.into_iter().map(|(name,description,properties,required)| {
        // Keep the flat property list for clients that only read the object shape.
        let mut schema = json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
        match name {
            "sessions_create" => {
                schema["if"] = json!({"required":["machine"]});
                schema["then"] = json!({
                    "properties":{"provider":remote["properties"]["provider"],"worktree":remote["properties"]["worktree"]},
                    "not":{"required":["effort","variant"]}
                });
                schema["else"] = json!({"properties":{
                    "model":false,"effort":false,"variant":false,"title":false,"expected_branch":false
                }});
                // Apply the same access rule on both routes without a top-level
                // allOf, which some tool clients reject.
                for route in ["then", "else"] {
                    schema[route]["if"] = json!({"properties":{"provider":{"enum":["codex"]}}});
                    schema[route]["else"] = json!({"properties":{"projects":{
                        "type":"array","items":{"type":"object","properties":{"access":{"enum":["write"]}}}
                    }}});
                }
            }
            "worktrees_list" => {
                schema["if"] = json!({"required":["worktree"]});
                schema["then"] = json!({"required":["machine"]});
            }
            _ => {}
        }
        json!({"name":name,"description":description,"inputSchema":schema})
    }).collect())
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
            Value::Object(Map::from_iter([
                (
                    "content".to_owned(),
                    Value::Array(vec![Value::Object(Map::from_iter([
                        ("type".to_owned(), Value::String("text".to_owned())),
                        ("text".to_owned(), Value::String(text)),
                    ]))]),
                ),
                ("isError".to_owned(), Value::Bool(error)),
            ]))
        }
        _ => return Some(failure(id, -32601, "Method not found")),
    };
    Some(Value::Object(Map::from_iter([
        ("jsonrpc".to_owned(), Value::String("2.0".to_owned())),
        ("id".to_owned(), id),
        ("result".to_owned(), result),
    ])))
}

fn client(timeout: Duration) -> reqwest::Result<Client> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .build()
}

fn endpoint(path: &Path) -> Result<(String, String), Error> {
    let record: Value = serde_json::from_slice(
        &fs::read(path).map_err(|_| "Open Caelum Desktop to use session tools")?,
    )?;
    let port = record["port"]
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())
        .ok_or("Invalid desktop port")?;
    let token = record["token"].as_str().ok_or("Missing desktop token")?;
    Ok((format!("http://127.0.0.1:{port}/api"), token.to_owned()))
}

/// A stale discovery record after a crash should not affect standalone CLI sessions.
pub fn available(store: &Path) -> bool {
    let Ok((base, token)) = endpoint(&store.with_extension("api.json")) else {
        return false;
    };
    client(Duration::from_secs(1))
        .and_then(|client| client.get(format!("{base}/info")).bearer_auth(token).send())
        .and_then(|response| response.error_for_status()?.json::<Value>())
        .is_ok_and(|info| info["version"].is_string())
}

fn call(client: &Client, path: &Path, name: &str, args: &Value) -> Result<Value, Error> {
    // Re-read on every call so the MCP process survives a desktop restart.
    let (base, token) = endpoint(path)?;
    let session = || {
        let id = args["id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
            .ok_or("Invalid session id")?;
        Ok::<_, Error>(format!("{base}/sessions/{id}"))
    };
    let request = match name {
        "groups_list" => client.get(format!("{base}/groups")),
        "groups_save" => client
            .post(format!("{base}/groups"))
            .json(args)
            .timeout(Duration::from_secs(100)),
        "groups_delete" => client.post(format!("{base}/groups/delete")).json(args),
        "sessions_projects" => client
            .post(format!("{}/projects", session()?))
            .json(args)
            .timeout(Duration::from_secs(100)),
        "sessions_list" => client.get(format!("{base}/sessions")),
        "machines_list" => client.get(format!("{base}/machines")),
        "worktrees_list" if args.get("machine").is_some() || args.get("worktree").is_some() => {
            client
                .post(format!("{base}/ssh/worktrees"))
                .json(args)
                .timeout(Duration::from_secs(100))
        }
        "worktrees_list" => client.get(format!("{base}/worktrees")),
        "worktrees_create" => client
            .post(format!("{base}/ssh/worktrees/create"))
            .json(args)
            .timeout(Duration::from_secs(100)),
        // Use a distinct route: an older Desktop must never ignore `machine`
        // and launch in a similarly named local checkout.
        "sessions_create" if args.get("machine").is_some() => client
            .post(format!("{base}/ssh/sessions"))
            .json(args)
            .timeout(Duration::from_secs(100)),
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
        "sessions_archive" => {
            let mut body = args.as_object().ok_or("Invalid archive arguments")?.clone();
            body.remove("id");
            client
                .post(format!("{}/archive", session()?))
                .json(&body)
                .timeout(Duration::from_secs(100))
        }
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

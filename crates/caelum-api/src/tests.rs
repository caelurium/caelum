use super::*;
use caelum_core::application::{Command, Event, FeedSession, Provider, Reply as CoreReply, Scope};
use reqwest::blocking::Client;
use std::os::unix::fs::PermissionsExt;

#[test]
#[ignore = "opt-in UI-thread cost of API requests in a populated workspace"]
fn api_frame_profile() {
    let mut app = Workspace::default();
    for i in 0..221 {
        let path = format!("/worktrees/evaluation/task-{i}");
        app.projects
            .push(serde_json::from_value(json!({"name":"task","path":path})).unwrap());
        if i < 48 {
            app.new_session(Scope {
                project: path,
                provider: Provider::Codex,
            });
        }
    }
    let mut measure = |name: &str, request: fn() -> routes::Request| {
        let mut times = Vec::new();
        for _ in 0..120 {
            let call = request();
            let start = std::time::Instant::now();
            std::hint::black_box(call.apply(&mut app));
            times.push(start.elapsed());
        }
        times.sort();
        eprintln!(
            "api {name} median {:?} p95 {:?} max {:?}",
            times[60], times[114], times[119]
        );
    };
    measure("sessions", || routes::Request::List);
    measure("worktrees", || routes::Request::Worktrees);
}

#[test]
fn project_groups_snapshot_membership_and_reject_invalid_changes_atomically() {
    let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let mut app = Workspace::default();
    let [primary, second, third] = ["primary", "second", "reference"].map(|name| {
        let path = root.join(name);
        fs::create_dir_all(path.join(".git")).unwrap();
        let path = path.canonicalize().unwrap();
        app.projects
            .push(serde_json::from_value(json!({"name":name,"path":path})).unwrap());
        path
    });
    let post = |app: &mut Workspace, uri: &str, body: Value| match routes::Request::parse(
        &hyper::Method::POST,
        &uri.parse().unwrap(),
        &serde_json::to_vec(&body).unwrap(),
    ) {
        Ok(req) => req.apply(app),
        Err(reply) => reply,
    };
    let projects = json!([{"worktree":second,"access":"write"},{"worktree":third,"access":"read"}]);
    let group = json!({"worktree":primary,"projects":projects});
    assert_eq!(
        post(
            &mut app,
            "/api/groups",
            json!({"name":"test","group":group})
        )
        .0,
        200
    );
    let launch = json!({"worktree":primary,"provider":"codex","group":"test"});
    let (code, created) = post(&mut app, "/api/sessions", launch.clone());
    assert_eq!(code, 201, "{created}");
    let id = created["id"].as_str().unwrap();
    let update = format!("/api/sessions/{id}/projects");
    let mut unsupported = launch.clone();
    unsupported["provider"] = json!("opencode");
    assert_eq!(post(&mut app, "/api/sessions", unsupported).0, 409);
    assert_eq!(
        post(
            &mut app,
            &update,
            json!({"projects":[projects[0], projects[0]]})
        )
        .0,
        409
    );
    assert_eq!(
        post(
            &mut app,
            &update,
            json!({"projects":[{"worktree":third,"access":"admin"}]})
        )
        .0,
        400
    );
    assert_eq!(app.sessions.len(), 1);
    assert!(app.session_matches(&app.sessions[0], "reference"));
    let snapshot = serde_json::to_vec(&app.snapshot()).unwrap();
    let mut restored = Workspace::default();
    restored.enable_store(root.join("state"));
    let (load, _) = restored.commands().pop().unwrap();
    restored.apply(Event::Completed(
        load,
        Ok(CoreReply::Snapshot(Some(
            serde_json::from_slice(&snapshot).unwrap(),
        ))),
    ));
    assert_eq!(restored.preferences.project_groups.len(), 1);
    assert_eq!(restored.sessions[0].local_id.to_string(), id);
    assert_eq!(
        routes::summary(&restored, &restored.sessions[0])["projects"],
        projects
    );
    assert!(!restored
        .commands()
        .iter()
        .any(|(_, c)| matches!(c, Command::Start(..) | Command::Send(..))));
    for provider in ["opencode", "antigravity"] {
        let mut args = launch.clone();
        args["provider"] = json!(provider);
        let (code, reason) = post(&mut app, "/api/sessions", args.clone());
        assert_eq!(code, 409, "{reason}");
        assert!(reason["error"].as_str().unwrap().contains("read-only"));
        args["projects"] = json!([projects[0]]);
        let (code, session) = post(&mut app, "/api/sessions", args);
        assert_eq!(code, 201, "{session}");
        assert_eq!(session["projects"], json!([projects[0]]));
    }
    assert_eq!(
        post(&mut app, "/api/groups/delete", json!({"name":"test"})).0,
        200
    );
    assert_eq!(
        routes::summary(&app, &app.sessions[0])["projects"],
        projects
    );
    fs::remove_dir_all(&third).unwrap();
    assert_eq!(post(&mut app, &update, json!({"projects":projects})).0, 409);
    assert_eq!(
        post(&mut app, &update, json!({"projects":[]})).1["projects"],
        json!([])
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn authenticated_requests_reach_the_live_workspace_and_stop_with_it() {
    let path = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let (tx, rx) = std::sync::mpsc::channel();
    let mut server = Server::start(path.clone(), move || {
        let _ = tx.send(());
    })
    .unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut app = Workspace::default();
    let index = app.new_session(Scope {
        project: "/repo".into(),
        provider: Provider::Codex,
    });
    let worker = thread::spawn(move || {
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let url = format!("http://127.0.0.1:{}/api/sessions", record["port"]);
        let token = record["token"].as_str().unwrap();
        assert_eq!(client.get(&url).send().unwrap().status(), 401);
        let sessions: Value = client
            .get(&url)
            .bearer_auth(token)
            .send()
            .unwrap()
            .json()
            .unwrap();
        let id = sessions[0]["id"].as_str().unwrap();
        let result = client
            .post(format!("{url}/{id}/prompt"))
            .bearer_auth(token)
            .json(&json!({"prompt":"review"}))
            .send()
            .unwrap();
        assert_eq!(result.status(), 202);
    });
    for _ in 0..2 {
        rx.recv_timeout(Duration::from_secs(8)).unwrap();
        server.poll(&mut app, false);
    }
    worker.join().unwrap();
    assert!(app.sessions[index].submitting());
    drop(server);
    assert!(!path.exists());
}

fn archive(app: &mut Workspace, id: Uuid, body: &[u8]) -> Reply {
    let uri = format!("/api/sessions/{id}/archive").parse().unwrap();
    match routes::Request::parse(&hyper::Method::POST, &uri, body) {
        Ok(request) => request.apply(app),
        Err(reply) => reply,
    }
}

#[test]
fn archiving_moves_the_session_between_sidebars_and_survives_restore() {
    let mut app = Workspace::default();
    app.projects
        .push(serde_json::from_value(json!({"name":"repo","path":"/repo"})).unwrap());
    let scope = Scope {
        project: "/repo".into(),
        provider: Provider::Codex,
    };
    let other = app.new_session(scope.clone());
    let i = app.new_session(scope);
    let id = app.sessions[i].local_id;
    app.sessions[i].draft = "Keep this draft".into();
    let original = routes::Request::Get(id).apply(&mut app);
    let (code, archived) = archive(&mut app, id, b"");
    assert_eq!(code, 200);
    assert_eq!(archived["status"], "archived");
    assert_eq!(archived["id"], id.to_string());
    assert_eq!(archive(&mut app, id, b"{}"), (200, archived.clone()));
    assert_eq!(routes::Request::List.apply(&mut app).1[i], archived);
    assert_eq!(app.selected, Some(other));
    assert_eq!(app.last_archived(), Some(i));
    assert_eq!(
        app.sidebar_sessions(None, "", false),
        [FeedSession::Local(other)]
    );
    assert_eq!(
        app.sidebar_sessions(None, "", true),
        [FeedSession::Local(i)]
    );
    assert_eq!(
        routes::Request::Prompt(id, "busy".into()).apply(&mut app).0,
        409
    );

    let mut restored = Workspace::default();
    restored.enable_store("unused-archive-test.json".into());
    let (load, _) = restored.commands().pop().unwrap();
    restored.apply(Event::Completed(
        load,
        Ok(CoreReply::Snapshot(Some(Box::new(app.snapshot())))),
    ));
    assert_eq!(
        routes::Request::Get(id).apply(&mut restored),
        (200, archived)
    );
    assert_eq!(restored.sessions[i].draft, "Keep this draft");
    for _ in 0..2 {
        assert_eq!(
            archive(&mut restored, id, br#"{"archived":false}"#),
            original
        );
    }
    assert_eq!(restored.selected, Some(other));
    assert!(!restored.snapshot().sessions[i].archived);
    assert_eq!(restored.sidebar_sessions(None, "", false).len(), 2);
    assert!(restored.sidebar_sessions(None, "", true).is_empty());
    assert_eq!(archive(&mut restored, id, br#"{"archived":true}"#).0, 200);
    assert_eq!(restored.last_archived(), Some(i));
    restored.undo_archive();
    assert_eq!(routes::Request::Get(id).apply(&mut restored), original);
}

#[test]
fn invalid_or_blocked_archive_requests_leave_the_session_alone() {
    let mut app = Workspace::default();
    let i = app.new_session(Scope {
        project: "/repo".into(),
        provider: Provider::Codex,
    });
    let id = app.sessions[i].local_id;
    for body in [
        "{",
        "null",
        "[]",
        "true",
        r#"{"archived":null}"#,
        r#"{"archived":"false"}"#,
        r#"{"archive":false}"#,
    ] {
        assert_eq!(archive(&mut app, id, body.as_bytes()).0, 400, "{body}");
    }
    assert_eq!(archive(&mut app, Uuid::new_v4(), b"").0, 404);
    app.sessions[i].conversation.set_working(true);
    assert_eq!(archive(&mut app, id, b"{}").0, 409);
    app.send_background(i, "queued".into()).unwrap();
    app.sessions[i].conversation.set_working(false);
    assert_eq!(archive(&mut app, id, b"").0, 409);
    assert_eq!(app.sessions[i].queue.len(), 1);
    assert!(!app.sessions[i].archived());
    assert_eq!(app.selected, Some(i));
    assert_eq!(app.last_archived(), None);
    app.sessions[i].queue.clear();
    assert_eq!(archive(&mut app, id, b"{}").0, 200);
    assert!(app.delete_archived_session(i));
    assert_eq!(archive(&mut app, id, br#"{"archived":false}"#).0, 404);
}

#[test]
fn http_archive_waits_for_provider_success_and_reports_failures() {
    let mut app = Workspace::default();
    let i = app.new_background_session(Scope {
        project: "/repo".into(),
        provider: Provider::OpenCode,
    });
    app.sessions[i].remote_id = Some("ses_example".into());
    let id = app.sessions[i].local_id;
    let path = std::env::temp_dir().join(id.to_string());
    let (tx, rx) = std::sync::mpsc::channel();
    let mut server = Server::start(path.clone(), move || tx.send(()).unwrap()).unwrap();
    let record: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let url = format!(
        "http://127.0.0.1:{}/api/sessions/{id}/archive",
        record["port"]
    );
    for (archived, success) in [(true, true), (false, false), (false, true)] {
        let mut request = client
            .post(&url)
            .bearer_auth(record["token"].as_str().unwrap());
        if !archived {
            request = request.json(&json!({"archived":false}));
        }
        let worker = thread::spawn(move || request.send().unwrap());
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(server.poll(&mut app, false));
        assert!(app.sessions[i].archiving());
        assert_eq!(app.snapshot().sessions[i].archived, !archived);
        assert_eq!(archive(&mut app, id, b"{}").0, 409);
        let commands = app.commands();
        assert_eq!(commands.len(), 1);
        let (request, command) = &commands[0];
        assert!(
            matches!(command, Command::Archive(key, value) if key.id == "ses_example" && *value == archived)
        );
        if success {
            app.apply(Event::Completed(*request, Ok(CoreReply::Done)));
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            server.poll(&mut app, true);
            let response = worker.join().unwrap();
            assert_eq!(response.status(), 200);
            assert_eq!(
                response.json::<Value>().unwrap(),
                routes::summary(&app, &app.sessions[i])
            );
            assert_eq!(app.sessions[i].archived(), archived);
        } else {
            app.apply(Event::Completed(*request, Err("Provider refused".into())));
            let response = worker.join().unwrap();
            assert_eq!(response.status(), 409);
            assert_eq!(
                response.json::<Value>().unwrap()["error"],
                "Provider refused"
            );
            assert!(app.sessions[i].archived());
        }
        assert!(!app.sessions[i].archiving());
        assert_eq!(app.selected, None);
    }
}

#[test]
fn openapi_describes_the_optional_archive_body_and_conflicts() {
    let spec = routes::spec();
    let op = &spec["paths"]["/api/sessions/{id}/archive"]["post"];
    assert_eq!(op["operationId"], "sessions_archive");
    assert_eq!(op["parameters"][0]["name"], "id");
    assert_eq!(op["parameters"][0]["required"], true);
    let body = &op["requestBody"];
    assert_eq!(body["required"], false);
    let schema = &body["content"]["application/json"]["schema"];
    assert_eq!(schema["properties"]["archived"]["type"], "boolean");
    assert_eq!(schema["properties"]["archived"]["default"], true);
    for status in ["200", "404", "409"] {
        assert!(op["responses"][status].is_object());
    }
    assert_eq!(
        spec["paths"]["/api/sessions/{id}/prompt"]["post"]["requestBody"]["required"],
        true
    );
}

#[test]
fn creation_rejects_a_missing_local_provider_before_allocating_a_session() {
    let mut app = Workspace::default();
    app.projects
        .push(serde_json::from_value(json!({"name":"repo","path":"/repo"})).unwrap());
    app.set_installed_providers(vec![Provider::Codex]);
    let scope = Scope {
        project: "/repo".into(),
        provider: Provider::OpenCode,
    };
    assert!(app.checkout_available("/repo"));
    let reply = routes::Request::Create(scope, Some("prompt".into()), None, None).apply(&mut app);
    assert_eq!(reply.0, 409);
    assert!(app.sessions.is_empty());
    assert!(app.commands().is_empty());
}

fn messages(app: &mut Workspace, id: Uuid, query: &str) -> Reply {
    let uri = format!("/api/sessions/{id}/messages{query}")
        .parse()
        .unwrap();
    match routes::Request::parse(&hyper::Method::GET, &uri, &[]) {
        Ok(request) => request.apply(app),
        Err(reply) => reply,
    }
}

fn stream(app: &mut Workspace, i: usize, id: &str, delta: &str) {
    app.sessions[i].conversation.apply(
        Provider::Codex,
        "item/agentMessage/delta",
        &json!({"itemId":id,"delta":delta}),
    );
}

#[test]
fn cursor_pages_return_the_original_hundred_messages_once_while_streaming() {
    let mut app = Workspace::default();
    let i = app.new_session(Scope {
        project: "/repo".into(),
        provider: Provider::Codex,
    });
    let id = app.sessions[i].local_id;
    let items: Vec<_> = (1..=100)
        .map(|n| json!({"id":n.to_string(),"type":"agentMessage","text":n.to_string()}))
        .collect();
    app.sessions[i]
        .conversation
        .history(Provider::Codex, &[json!({"items":items})], false);
    let (code, latest) = messages(&mut app, id, "");
    assert_eq!(code, 200);
    assert_eq!(latest["next_offset"], 50);
    let query = format!("?cursor={}", latest["next_cursor"].as_str().unwrap());
    stream(&mut app, i, "101", "10");
    stream(&mut app, i, "101", "1");
    let (code, older) = messages(&mut app, id, &query);
    assert_eq!(code, 200);
    assert_eq!(older["next_cursor"], Value::Null);
    assert_eq!(older["next_offset"], Value::Null);
    for (page, first) in [(&latest, 51), (&older, 1)] {
        let ids: Vec<_> = page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            (first..first + 50)
                .map(|n| format!("codex-{n}"))
                .collect::<Vec<_>>()
        );
    }
    let (_, legacy) = messages(&mut app, id, "?offset=50");
    assert_eq!(legacy["messages"][49]["text"], "51");
    assert_eq!(legacy["next_offset"], 100);
    assert_eq!(messages(&mut app, id, &format!("{query}&offset=0")).0, 400);

    app.sessions[i].conversation.entries.truncate(80);
    assert_eq!(messages(&mut app, id, &query).1, older);
    app.sessions[i].conversation.entries.truncate(50);
    assert_eq!(messages(&mut app, id, &query).0, 409);
}

#[test]
fn cursors_are_bound_to_one_session_and_provider_even_when_ids_repeat() {
    let mut app = Workspace::default();
    let scope = Scope {
        project: "/repo".into(),
        provider: Provider::OpenCode,
    };
    let rows: Vec<_> = (1..=51)
        .map(|n| json!({"id":n.to_string(),"type":"user","text":n.to_string()}))
        .collect();
    let create = |app: &mut Workspace| {
        let i = app.new_session(scope.clone());
        let session = &mut app.sessions[i];
        session.remote_id = Some(format!("session-{i}"));
        session
            .conversation
            .history(Provider::OpenCode, &rows, false);
        (i, session.local_id)
    };
    let (i, id) = create(&mut app);
    let (_, other) = create(&mut app);
    let (_, latest) = messages(&mut app, id, "");
    let query = format!("?cursor={}", latest["next_cursor"].as_str().unwrap());
    assert_eq!(messages(&mut app, other, &query).0, 409);
    assert_eq!(messages(&mut app, id, "?cursor=invalid").0, 409);
    assert!(app.switch_provider(i, Provider::Codex));
    assert_eq!(messages(&mut app, id, &query).0, 409);

    let mut restarted = Workspace::default();
    let (_, new_id) = create(&mut restarted);
    assert_eq!(messages(&mut restarted, id, &query).0, 404);
    assert_eq!(messages(&mut restarted, new_id, &query).0, 409);
}

#[test]
fn messages_wait_for_previous_provider_history_and_keep_message_ids_stable() {
    let mut original = Workspace::default();
    let i = original.new_session(Scope {
        project: "/repo".into(),
        provider: Provider::OpenCode,
    });
    let old = &mut original.sessions[i];
    old.remote_id = Some("original".into());
    let row = json!({"id":"question","type":"user","text":"First question"});
    old.conversation
        .history(Provider::OpenCode, std::slice::from_ref(&row), false);
    let id = old.local_id;
    let (_, before) = messages(&mut original, id, "");
    assert!(original.switch_provider(i, Provider::Codex));

    let mut snapshot = original.snapshot();
    snapshot.selected = None;
    let mut app = Workspace::default();
    app.enable_store("unused-api-test.json".into());
    let (load, _) = app.commands().pop().unwrap();
    app.apply(Event::Completed(
        load,
        Ok(CoreReply::Snapshot(Some(Box::new(snapshot)))),
    ));
    let id = app.sessions[i].local_id;
    stream(&mut app, i, "live", "partial");
    let (code, latest) = messages(&mut app, id, "");
    assert_eq!(code, 200);
    assert_eq!(latest["messages"][0]["text"], "partial");
    let cursor = latest["next_cursor"].as_str().unwrap();
    let query = format!("?cursor={cursor}");
    for _ in 0..2 {
        assert_eq!(
            messages(&mut app, id, &query),
            (202, json!({"status":"loading","cursor":cursor}))
        );
        stream(&mut app, i, "live", " more");
    }
    assert_eq!(
        messages(&mut app, id, "?offset=1"),
        (202, json!({"status":"loading","offset":1}))
    );
    let reads: Vec<_> = app
        .commands()
        .into_iter()
        .filter_map(|(r, c)| {
            matches!(c, Command::History(key, None) if key.id == "original").then_some(r)
        })
        .collect();
    assert_eq!(reads.len(), 1);
    stream(&mut app, i, "new", "new message");
    let page = serde_json::from_value(json!({"data":[row]})).unwrap();
    app.apply(Event::Completed(reads[0], Ok(CoreReply::History(page))));
    let (code, after) = messages(&mut app, id, &query);
    assert_eq!(code, 200);
    assert_eq!(after["messages"].as_array().unwrap().len(), 1);
    assert_eq!(after["messages"][0]["text"], "First question");
    assert_eq!(after["messages"][0]["id"], before["messages"][0]["id"]);
    assert!(after["next_offset"].is_null());
    assert!(after["next_cursor"].is_null());
}

#[test]
fn invalid_creation_and_stale_handles_cannot_target_another_session() {
    use routes::Request;
    let mut app = Workspace::default();
    let scope = Scope {
        provider: Provider::OpenCode,
        project: "/unknown".into(),
    };
    assert_eq!(
        Request::Create(scope.clone(), None, None, None)
            .apply(&mut app)
            .0,
        409
    );
    assert!(app.sessions.is_empty());
    let index = app.new_session(scope);
    assert_eq!(
        Request::Prompt(Uuid::new_v4(), "wrong".into())
            .apply(&mut app)
            .0,
        404
    );
    assert!(!app.sessions[index].working());
    assert_eq!(
        routes::spec()["paths"]["/api/sessions"]["post"]["operationId"],
        "sessions_create"
    );
}
#[test]
fn boat_members_must_match_the_exact_account_machine_and_registered_root() {
    use caelum_core::remote::{Checkout, Host, Machine, MachineId, Phase, Source};
    let mut app = Workspace::default();
    for (name, account) in [("caelum", "team"), ("nova", "team"), ("foreign", "other")] {
        app.remote.saved.checkouts.insert(
            name.into(),
            Checkout {
                source: Source {
                    project: format!("/src/{name}"),
                    account: account.into(),
                    repository: format!("team/{name}"),
                    base: "main".into(),
                    publish: None,
                    published_tip: None,
                    environment: None,
                },
                phase: Phase::Ready {
                    machine: Machine {
                        key: MachineId {
                            host: Host::Boat,
                            account: account.into(),
                            id: "vm1".into(),
                        },
                        name: "dev".into(),
                        state: "ready".into(),
                        auto_stop_unix: None,
                    },
                    branch: "main".into(),
                },
                root: Some(format!("/work/{name}")),
                thread: Default::default(),
                other_threads: vec![],
                opencode_runner: true,
                pinned_stats: false,
                defaults: None,
                lifetime: Default::default(),
            },
        );
    }
    let host = "boat:team:vm1";
    app.save_ssh_machine(None, host, "personal.fixture", None)
        .unwrap();
    assert!(crate::boat::is_host(&app, host));
    let mut args = json!({"worktree":"/work/caelum","provider":"codex","projects":[{"worktree":"/work/foreign","access":"read"}]});
    let launch = |app: &mut Workspace, args| {
        crate::boat::dispatch(app, "ssh_sessions_create", host, args).unwrap_or_else(|r| r)
    };
    assert_eq!(launch(&mut app, args.clone()).0, 409);
    assert!(app.sessions.is_empty());
    args["projects"][0]["worktree"] = json!("/work/nova");
    let (code, session) = launch(&mut app, args.clone());
    assert_eq!(code, 201, "{session}");
    assert_eq!(session["machine"], host);
    assert_eq!(session["projects"], args["projects"]);
    assert_eq!(app.sessions[0].scope.project, "boat://checkout/caelum");
    args["provider"] = json!("opencode");
    assert_eq!(launch(&mut app, args.clone()).0, 409);
    args["projects"][0]["access"] = json!("write");
    assert_eq!(launch(&mut app, args).0, 201);
    assert_eq!(
        app.sessions[1].scope.project,
        "boat://checkout/caelum/opencode"
    );
}

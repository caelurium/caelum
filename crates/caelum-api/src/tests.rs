use super::*;
use caelum_core::application::{Command, Event, Provider, Reply as CoreReply, Scope};
use reqwest::blocking::Client;
use std::os::unix::fs::PermissionsExt;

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
    let reply = routes::Request::Create(scope, Some("prompt".into())).apply(&mut app);
    assert_eq!(reply.0, 409);
    assert!(app.sessions.is_empty());
    assert!(app.commands().is_empty());
}

#[test]
fn messages_wait_for_previous_provider_history_and_keep_message_ids_stable() {
    use routes::Request;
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
    let (_, before) = Request::Messages(id, 0).apply(&mut original);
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
    for _ in 0..2 {
        assert_eq!(Request::Messages(id, 0).apply(&mut app).0, 202);
    }
    let reads: Vec<_> = app
        .commands()
        .into_iter()
        .filter_map(|(r, c)| {
            matches!(c, Command::History(key, None) if key.id == "original").then_some(r)
        })
        .collect();
    assert_eq!(reads.len(), 1);
    let page = serde_json::from_value(json!({"data":[row]})).unwrap();
    app.apply(Event::Completed(reads[0], Ok(CoreReply::History(page))));
    let (code, after) = Request::Messages(id, 0).apply(&mut app);
    assert_eq!(code, 200);
    assert_eq!(after["messages"][0]["text"], "First question");
    assert_eq!(after["messages"][0]["id"], before["messages"][0]["id"]);
    assert!(after["next_offset"].is_null());
}

#[test]
fn invalid_creation_and_stale_handles_cannot_target_another_session() {
    use routes::Request;
    let mut app = Workspace::default();
    let scope = Scope {
        provider: Provider::OpenCode,
        project: "/unknown".into(),
    };
    assert_eq!(Request::Create(scope.clone(), None).apply(&mut app).0, 409);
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

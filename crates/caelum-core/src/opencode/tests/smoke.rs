use super::*;

#[test]
#[ignore = "requires a registered OpenCode v2 service and a working default model"]
fn real_external_turn_detaches_reattaches_and_follows_original_client() {
    use crate::application::{ExternalSession, Provider, Runtime, Scope, SessionKey, Workspace};

    let directory = TestDirectory::new();
    let path = directory
        .0
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .to_string();
    // Independent HTTP client: no Caelum session, subscription or process owner.
    let original = discover_service(&service_file().unwrap()).expect("registered service");
    let created = original
        .request_json(
            Method::POST,
            "/api/session",
            &[],
            Some(json!({"location":{"directory":path}})),
        )
        .unwrap();
    let id = created["data"]["id"].as_str().unwrap();
    let route = format!("/api/session/{id}");
    original.request_json(Method::POST, &format!("{route}/prompt"), &[],
        Some(json!({"text":"Run just `sleep 20` in the shell, then reply done. Do not read or change files."}))).unwrap();
    let key = SessionKey {
        scope: Scope {
            project: path,
            provider: Provider::OpenCode,
        },
        id: id.into(),
    };
    let mut app = Workspace::default();
    let mut providers = crate::application::ProviderRuntime::default();
    Arc::get_mut(&mut providers.opencode.inner)
        .unwrap()
        .service_file = service_file();
    let mut runtime = Runtime::with_providers(providers, || {});
    let deadline = Instant::now() + Duration::from_secs(35);
    let mut pump = |app: &mut Workspace| {
        assert!(Instant::now() < deadline, "external event deadline");
        for (request, command) in app.commands() {
            assert!(!matches!(
                command,
                crate::application::Command::Start(..)
                    | crate::application::Command::Send(..)
                    | crate::application::Command::Cancel(..)
            ));
            runtime.submit(request, command).unwrap();
        }
        thread::sleep(Duration::from_millis(30));
        for event in runtime.drain() {
            app.apply(event);
        }
    };
    while !original.active_sessions().unwrap().contains(id) {
        pump(&mut app);
    }
    let i = app.attach_external(key.clone()).unwrap();
    app.select(i);
    for attempt in 0..2 {
        while app.sessions[i].loading() {
            pump(&mut app);
        }
        let s = &app.sessions[i];
        assert_eq!(
            s.external(),
            Some(ExternalSession::Interactive),
            "{:?}",
            s.error
        );
        assert!(s.working());
        assert_eq!(s.key().as_ref(), Some(&key));
        if attempt == 0 {
            original
                .request_json(
                    Method::PATCH,
                    &route,
                    &[],
                    Some(json!({"title":"Original client edit"})),
                )
                .unwrap();
            while app.sessions[i].title != "Original client edit" {
                pump(&mut app);
            }
            app.detach_external(i);
            pump(&mut app);
            assert!(original.active_sessions().unwrap().contains(id));
            assert_eq!(app.attach_external(key.clone()), Some(i));
        }
    }
    original
        .request_json(Method::POST, &format!("{route}/interrupt"), &[], None)
        .unwrap();
    while app.sessions[i].working() || app.sessions[i].loading() {
        pump(&mut app);
    }
    assert_eq!(
        app.sessions[i]
            .conversation
            .entries
            .iter()
            .filter(
                |e| e.text.contains("sleep 20") && e.kind() == crate::application::EntryKind::User
            )
            .count(),
        1
    );
    drop(runtime);
    original
        .request_json(Method::PATCH, &route, &[], Some(json!({"archived":true})))
        .unwrap();
}

// An isolated HOME must not compete with the user's service for its default port.
fn real_service() -> Arc<ServiceHome> {
    let home = ServiceHome::new(find_opencode_executable().unwrap());
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let config = home.root.path().join(".config/opencode");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("service.json"),
        json!({"port": listener.local_addr().unwrap().port()}).to_string(),
    )
    .unwrap();
    home
}

#[cfg(unix)]
#[test]
#[ignore = "requires OpenCode V2; no model inference"]
fn real_concurrent_sessions_survive_provider_restart() {
    let directory = TestDirectory::new();
    let home = real_service();
    let provider = home.provider();
    let ids = thread::scope(|scope| {
        let start = || provider.start_session(&directory.0).unwrap().session.id;
        let first = scope.spawn(start);
        let second = start();
        [first.join().unwrap(), second]
    });
    assert_ne!(ids[0], ids[1]);
    provider.shutdown();
    drop(provider);
    let other = TestDirectory::new();
    let restarted = home.provider();
    assert!(restarted
        .list_sessions(&other.0)
        .unwrap()
        .sessions
        .is_empty());
    thread::scope(|scope| {
        for id in &ids {
            let provider = &restarted;
            let path = &directory.0;
            scope.spawn(move || {
                let restored = provider.resume_session(path, id).unwrap();
                assert_eq!(&restored.session.id, id);
                provider.set_session_archived(path, id, true).unwrap();
            });
        }
    });
    restarted.shutdown();
    assert_eq!(home.children.lock().unwrap().len(), 1);
    home.stop();
    assert!(home.registration().is_file());
    let recovered = home.provider();
    assert_eq!(
        recovered
            .list_archived_sessions(&directory.0)
            .unwrap()
            .sessions
            .len(),
        2
    );
    assert_eq!(home.children.lock().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
#[ignore = "requires a locally installed OpenCode V2; runs an isolated shell without model inference"]
fn real_background_shell_lifecycle_smoke() {
    let directory = TestDirectory::new();
    let project = Project::open(&directory.0).unwrap();
    let path = project.path().to_string_lossy().into_owned();
    let provider = real_service().provider();
    let session = provider.start_session(&path).unwrap().session.id;
    let server = provider.server(&project).unwrap();
    let query = [("location[directory]", path.clone())];
    let created = server.request_json(Method::POST, "/api/shell", &query,
        Some(json!({"command":"echo caelum-shell-ready; sleep 30", "timeout":45000, "metadata":{"sessionID":session}}))).unwrap();
    let shell = created["data"]["id"].as_str().unwrap();
    assert!(provider
        .background_shells(&path, &session)
        .unwrap()
        .iter()
        .any(|s| s.id == shell));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if provider
            .shell_action(&path, &session, shell, false)
            .unwrap()
            .contains("caelum-shell-ready")
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "shell output did not arrive"
        );
        thread::sleep(Duration::from_millis(40));
    }
    assert!(provider
        .shell_action(&path, &session, shell, true)
        .unwrap()
        .contains("caelum-shell-ready"));
    assert!(provider
        .background_shells(&path, &session)
        .unwrap()
        .is_empty());
    server
        .request_json(
            Method::PATCH,
            &format!("/api/session/{session}"),
            &[],
            Some(json!({"archived":true})),
        )
        .unwrap();
    provider.shutdown();
}

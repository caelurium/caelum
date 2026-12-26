use super::*;

#[cfg(unix)]
#[test]
fn concurrent_checkouts_share_one_service_but_have_independent_streams() {
    use std::{os::unix::fs::PermissionsExt, sync::Barrier};

    let directory = TestDirectory::new();
    let home = ServiceHome::mock(&directory.0, include_str!("fixtures/reads_server.py"));
    let providers = [home.provider(), home.provider()];
    let projects: Vec<_> = (0..10)
        .map(|index| {
            let path = directory.0.join(format!("checkout-{index}"));
            fs::create_dir(&path).unwrap();
            Project::open(path).unwrap()
        })
        .collect();
    let start = Barrier::new(projects.len());
    let connections = thread::scope(|scope| {
        let mut workers = Vec::new();
        for (index, project) in projects.iter().enumerate() {
            let provider = &providers[index % 2];
            let start = &start;
            workers.push(scope.spawn(move || {
                start.wait();
                provider.server(project).unwrap()
            }));
        }
        workers
            .into_iter()
            .map(|w| w.join().unwrap())
            .collect::<Vec<_>>()
    });

    let children = home.children.lock().unwrap();
    assert_eq!(children.len(), 1);
    let pid = u64::from(children[0].id());
    drop(children);
    assert!(connections.iter().all(|s| s.registered_pid == Some(pid)));
    assert_eq!(
        fs::metadata(home.registration())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    connections[0].remember_session("ses_first");
    assert!(!connections[2].owns_session("ses_first"));
    providers[0].release_checkout(projects[0].path());
    assert!(!connections[0].alive.load(Ordering::Acquire));
    assert!(connections[1..]
        .iter()
        .all(|s| s.alive.load(Ordering::Acquire)));
    assert!(connections[2].active_sessions().is_ok());
}

#[cfg(unix)]
#[test]
fn drop_and_shutdown_leave_the_service_for_the_next_provider() {
    let directory = TestDirectory::new();
    let home = ServiceHome::mock(&directory.0, include_str!("fixtures/reads_server.py"));
    let project = Project::open(&directory.0).unwrap();
    let provider = home.provider();
    assert!(provider.shared_server(&project).is_err());
    assert!(home.children.lock().unwrap().is_empty());

    let first = provider.server(&project).unwrap();
    drop(provider);
    assert!(!first.alive.load(Ordering::Acquire));
    let surviving = discover_service(&home.registration()).unwrap();
    assert_eq!(surviving.registered_pid, first.registered_pid);

    // Healthy discovery must work even when the CLI is no longer installed.
    fs::remove_file(&home.executable).unwrap();
    let restarted = home.provider();
    let second = restarted.server(&project).unwrap();
    assert_eq!(second.registered_pid, first.registered_pid);
    assert_eq!(second.base_url, first.base_url);
    assert!(second.alive.load(Ordering::Acquire));
    restarted.shutdown();
    assert!(!second.alive.load(Ordering::Acquire));
    assert!(surviving.active_sessions().is_ok());
    assert_eq!(home.children.lock().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn dead_service_registration_is_replaced_on_the_next_launch() {
    let directory = TestDirectory::new();
    let home = ServiceHome::mock(&directory.0, include_str!("fixtures/reads_server.py"));
    let project = Project::open(&directory.0).unwrap();
    let first = home.provider().server(&project).unwrap();
    home.stop();
    let file = home.registration();
    assert!(file.is_file());
    assert!(discover_service(&file).is_none());

    let restarted = home.provider();
    assert!(restarted.shared_server(&project).is_err());
    let replacement = restarted.server(&project).unwrap();
    assert_ne!(replacement.registered_pid, first.registered_pid);
    assert_eq!(
        replacement.registered_pid,
        discover_service(&file).unwrap().registered_pid
    );
    assert_eq!(home.children.lock().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn failed_service_start_does_not_forward_output_or_block_a_retry() {
    let directory = TestDirectory::new();
    let home = ServiceHome::managed(&directory.0);
    let project = Project::open(&directory.0).unwrap();
    let provider = home.provider();
    crate::test_support::write_executable(
        &home.executable,
        "#!/bin/sh\necho 'server password secret'\necho secret >&2\nexit 1\n",
    );
    match provider.server(&project) {
        Err(OpenCodeError::ServerNotReady(message)) => assert!(!message.contains("secret")),
        _ => panic!("expected a service startup error"),
    }
    crate::test_support::write_executable(&home.executable, include_str!("fixtures/service.py"));
    assert!(provider.server(&project).is_ok());
}

#[cfg(unix)]
#[test]
fn initial_effort_is_admitted_without_a_model_switch_before_the_first_prompt() {
    let directory = TestDirectory::new();
    let project = directory.0.join("project");
    fs::create_dir_all(&project).unwrap();
    let provider = ServiceHome::managed(&project).provider();
    let requests = || {
        fs::read_to_string(project.join("requests.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|request| !request["path"].as_str().unwrap().contains("permission"))
            .collect::<Vec<_>>()
    };
    for (model, effort) in [
        (Some("local/model/a"), Some("max")),
        (None, Some("high")),
        (None, Some("")),
        (Some("local/model/a"), None),
    ] {
        let before = requests().len();
        let session = provider
            .start_session_with_options(&project, model, effort, Some("plan"))
            .unwrap()
            .session;
        assert_eq!(session.model.as_deref(), Some("local/model/a"));
        assert_eq!(session.effort.as_deref(), Some(effort.unwrap_or("")));
        assert_eq!(session.agent.as_deref(), Some("plan"));
        provider
            .send_prompt_with_options(&project, &session.id, "Hello", None, model, effort)
            .unwrap();
        let sent = requests();
        assert_eq!(sent.len(), before + 2, "unexpected model switch: {sent:?}");
        assert_eq!(sent[before]["path"], "/api/session");
        assert_eq!(
            sent[before]["body"]["model"],
            model_ref("local/model/a", effort).unwrap()
        );
        assert_eq!(sent[before + 1]["path"], "/api/session/ses_fake/prompt");
        assert_eq!(sent[before + 1]["body"], json!({"text":"Hello", "id":null}));
    }
    provider.shutdown();
}

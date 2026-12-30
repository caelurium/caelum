use super::*;
use crate::application::{
    Command as AppCommand, Event, Provider, ProviderRuntime, Reply, Runtime, Scope, SessionKey,
};
use crate::test_support::git;

struct Service {
    provider: OpenCodeProvider,
    server: Arc<OpenCodeServer>,
    directory: TestDirectory,
}

impl Service {
    fn new() -> Self {
        let directory = TestDirectory::new();
        let provider =
            ServiceHome::mock(&directory.0, include_str!("fixtures/reads_server.py")).provider();
        let server = provider
            .server(&Project::open(&directory.0).unwrap())
            .unwrap();
        let service = Self {
            provider,
            server,
            directory,
        };
        service.requests();
        service
    }

    fn configure(&self, config: Value) {
        self.server
            .request_json(Method::POST, "/test/config", &[], Some(config))
            .unwrap();
    }

    fn requests(&self) -> Vec<String> {
        serde_json::from_value(
            self.server
                .request_json(Method::GET, "/test/requests", &[], None)
                .unwrap(),
        )
        .unwrap()
    }

    fn path(&self) -> &Path {
        &self.directory.0
    }

    fn runtime(&self) -> impl FnMut(AppCommand) -> Result<Reply, String> {
        let mut providers = ProviderRuntime::default();
        providers.opencode = self.provider.clone();
        let (wake, wakes) = mpsc::channel();
        let mut runtime = Runtime::with_providers(providers, move || {
            let _ = wake.send(());
        });
        move |command| {
            runtime.submit(1, command).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                for event in runtime.drain() {
                    if let Event::Completed(1, reply) = event {
                        return reply;
                    }
                }
                wakes
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap();
            }
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.provider.shutdown();
    }
}

#[test]
fn released_shell_is_terminal_only_for_the_exact_command_after_session_validation() {
    let service = Service::new();
    let update = |stop| {
        service.provider.shell_update(
            service.path().to_str().unwrap(),
            "ses_read",
            "sh_read",
            stop,
        )
    };
    let missing = json!({"_tag":"ShellNotFoundError", "id":"sh_read", "message":"Shell command not found: sh_read"});
    for failure in [
        json!({"message":"Shell command not found: sh_read"}),
        json!({"error":"Shell command not found: sh_read"}),
    ] {
        service.configure(json!({"fail_request":"GET /api/shell/sh_read", "failure":failure}));
        assert!(matches!(update(false).unwrap().1, Some(ShellEnd::Released)));
        assert_eq!(
            service.requests(),
            ["GET /api/session/ses_read", "GET /api/shell/sh_read"]
        );
    }
    for (endpoint, output) in [
        ("GET /api/shell/sh_read", ""),
        ("GET /api/shell/sh_read/output", ""),
        ("DELETE /api/shell/sh_read", "tool output"),
    ] {
        service.configure(json!({"fail_request": endpoint, "failure": missing}));
        let (tail, end) = update(true).unwrap();
        assert!(matches!(end, Some(ShellEnd::Released)));
        assert_eq!(tail, output);
        let requests = service.requests();
        assert_eq!(requests[0], "GET /api/session/ses_read");
        assert_eq!(requests.last().unwrap(), endpoint);
    }
    for (endpoint, failure, status) in [
        ("GET /api/session/ses_read", missing.clone(), 404),
        (
            "GET /api/shell/sh_read",
            json!({"message":"Route not found"}),
            404,
        ),
        (
            "GET /api/shell/sh_read",
            json!({"message":"Shell command not found: sh_read_other"}),
            404,
        ),
        (
            "GET /api/shell/sh_read",
            json!({"_tag":"ShellNotFoundError", "id":"sh_other", "message":"Shell command not found: sh_read"}),
            404,
        ),
        ("GET /api/shell/sh_read/output", missing, 503),
    ] {
        service.configure(
            json!({"fail_request": endpoint, "failure": failure, "failure_status": status}),
        );
        assert!(update(false).is_err());
        assert_eq!(service.requests().last().unwrap(), endpoint);
    }
}

#[test]
fn shell_stop_checks_identity_and_reads_an_already_exited_command_without_deleting_it() {
    let service = Service::new();
    let stop = || {
        service.provider.shell_update(
            service.path().to_str().unwrap(),
            "ses_read",
            "sh_read",
            true,
        )
    };
    for shell in [
        json!({"id": "sh_other"}),
        json!({"metadata":{"sessionID":"ses_other"}}),
        json!({"status":"invalid"}),
    ] {
        service.configure(json!({"shell": shell}));
        assert!(stop().is_err());
        assert_eq!(
            service.requests(),
            ["GET /api/session/ses_read", "GET /api/shell/sh_read"]
        );
    }
    service.configure(json!({"shell": {"status":"exited", "exit":101, "time":{"completed":2500}}}));
    let (tail, end) = stop().unwrap();
    assert_eq!(tail, "tool output");
    assert!(matches!(
        end,
        Some(ShellEnd::Finished {
            exit: Some(101),
            completed: Some(2500),
            ..
        })
    ));
    assert_eq!(
        service.requests().last().unwrap(),
        "GET /api/shell/sh_read/output"
    );
    service.configure(json!({"fail_request": "GET /api/shell/sh_read/output",
        "failure":{"_tag":"ShellNotFoundError", "id":"sh_read", "message":"Shell command not found: sh_read"}}));
    assert!(matches!(
        stop().unwrap().1,
        Some(ShellEnd::Finished {
            exit: Some(101),
            ..
        })
    ));
    assert_eq!(
        service.requests().last().unwrap(),
        "GET /api/shell/sh_read/output"
    );
}

#[test]
fn fork_respects_the_exact_message_boundary_and_rejects_a_changed_tip() {
    let service = Service::new();
    let fork = |message: &str, before| {
        service.provider.fork_session(
            service.path().to_str().unwrap(),
            "ses_read",
            message,
            before,
        )
    };
    assert!(fork("msg_older_tip", false).is_err());
    service.configure(json!({"active":true}));
    assert!(fork("msg_next", true).is_err());
    assert!(service.requests().iter().all(|r| r.starts_with("GET ")));
    service.configure(json!({"active":false}));
    assert_eq!(fork("msg_next", true).unwrap().session.id, "ses_child");
    assert_eq!(fork("msg_tip", false).unwrap().session.id, "ses_child");
    service.configure(json!({"actual_boundary":"msg_wrong"}));
    assert!(fork("msg_next", true).is_err());
}

#[test]
fn conversation_controls_reject_other_checkouts_stale_tips_and_existing_reverts() {
    let svc = Service::new();
    let path = svc.path().to_str().unwrap();
    let rewind = |tip: &str, files: bool| {
        svc.provider
            .rewind(path, "ses_read", "msg_before", tip, files)
    };
    svc.configure(json!({"directory":"/elsewhere"}));
    assert!(svc
        .provider
        .set_title(path, "ses_read", "Named café")
        .is_err());
    assert!(rewind("msg_tip", true).is_err());
    assert!(svc.requests().iter().all(|s| s.starts_with("GET ")));
    svc.configure(json!({"directory":path,"revert":{"messageID":"another"}}));
    assert!(rewind("msg_tip", false).is_err());
    svc.configure(json!({"revert":null}));
    assert!(rewind("stale", true).is_err());
    assert!(svc.requests().iter().all(|s| s.starts_with("GET ")));
    svc.provider
        .set_title(path, "ses_read", "Named café")
        .unwrap();
    assert_eq!(
        svc.provider
            .checkpoint_files(path, "ses_read", "msg_before", "msg_latest_user")
            .unwrap(),
        ["src/example.rs"]
    );
    for files in [true, false] {
        rewind("msg_tip", files).unwrap();
        let requests = svc.requests();
        let writes: Vec<_> = requests
            .iter()
            .filter(|s| s.starts_with("POST"))
            .map(String::as_str)
            .collect();
        assert_eq!(
            writes,
            [
                "POST /api/session/ses_read/revert/stage",
                "POST /api/session/ses_read/revert/commit"
            ]
        );
    }
    svc.configure(json!({"commit_error":true}));
    assert!(rewind("msg_tip", false)
        .unwrap_err()
        .to_string()
        .contains("staged revert"));
    svc.requests();
    assert!(rewind("msg_tip", false).is_err());
    assert!(svc.requests().iter().all(|r| r.starts_with("GET ")));
}

#[test]
fn runtime_resume_returns_metadata_and_history_with_three_reads() {
    let service = Service::new();
    service.configure(json!({"active": true}));
    let mut run = service.runtime();
    let key = SessionKey {
        scope: Scope {
            provider: Provider::OpenCode,
            project: service.path().to_string_lossy().into_owned(),
        },
        id: "ses_read".into(),
    };
    let Reply::Resumed(summary, page) = run(AppCommand::Resume(key.clone())).unwrap() else {
        panic!("resume must include history")
    };
    assert_eq!(summary.key, key);
    assert!(summary.working);
    assert_eq!(summary.options.model.as_deref(), Some("local/original"));
    assert_eq!(page.model, summary.options.model);
    assert_eq!(page.effort.as_deref(), Some("high"));
    assert_eq!(page.agent.as_deref(), Some("build"));
    assert_eq!(page.is_working, Some(true));
    assert_eq!(page.data[0]["id"], "older");
    assert_eq!(page.data[1]["id"], "newer");
    assert_eq!(page.next_cursor.as_deref(), Some("opaque/+?="));
    assert_eq!(
        service.requests(),
        [
            "GET /api/session/ses_read",
            "GET /api/session/active",
            "GET /api/session/ses_read/message",
        ]
    );
}

#[test]
fn resume_failure_and_older_pages_read_fresh_metadata_and_activity() {
    let service = Service::new();
    let provider = &service.provider;
    service.configure(json!({"history_error": true}));
    assert!(provider
        .resume_with_history(service.path(), "ses_read")
        .is_err());
    service.configure(json!({"history_error": false, "active": true, "model": "replacement"}));
    let (session, first) = provider
        .resume_with_history(service.path(), "ses_read")
        .unwrap();
    assert!(session.session.is_working);
    assert_eq!(first.model.as_deref(), Some("local/replacement"));
    service.configure(json!({"active": false}));
    let older = provider
        .session_history(service.path(), "ses_read", first.next_cursor.as_deref())
        .unwrap();
    assert_eq!(older.is_working, Some(false));
    assert!(older.next_cursor.is_none());
    assert_eq!(
        service.requests(),
        [
            "GET /api/session/ses_read",
            "GET /api/session/active",
            "GET /api/session/ses_read/message",
        ]
        .repeat(3)
    );
}

#[test]
fn branch_details_skip_diff_but_public_details_keep_changes() {
    let service = Service::new();
    let mut run = service.runtime();
    let key = SessionKey {
        scope: Scope {
            provider: Provider::OpenCode,
            project: service.path().to_string_lossy().into_owned(),
        },
        id: "ses_read".into(),
    };
    service.configure(json!({"diff": [{"additions": 5, "deletions": 2}]}));
    let Reply::Details(details) = run(AppCommand::BranchDetails(key.clone())).unwrap() else {
        panic!("expected branch details");
    };
    assert_eq!((details.branch, details.changes), (None, None));
    assert_eq!(service.requests(), ["GET /api/session/ses_read"]);
    let Reply::Details(full) = run(AppCommand::Details(key)).unwrap() else {
        panic!("expected full details");
    };
    assert_eq!(
        full.changes,
        Some(LineChanges {
            additions: 5,
            deletions: 2
        })
    );
    let full_reads = [
        "GET /api/session/ses_read",
        "GET /api/session/ses_read/diff",
    ];
    assert_eq!(service.requests(), full_reads);
    let public = service
        .provider
        .session_details(service.path(), "ses_read")
        .unwrap();
    assert_eq!(public.changes, full.changes);
    assert_eq!(service.requests(), full_reads);
    service.configure(json!({"directory": "/another-checkout"}));
    assert!(matches!(
        service
            .provider
            .session_details_without_changes(service.path(), "ses_read"),
        Err(OpenCodeError::SessionNotInProject)
    ));
    assert_eq!(service.requests(), ["GET /api/session/ses_read"]);
}

#[test]
fn short_history_page_ignores_trailing_cursor() {
    let service = Service::new();
    let provider = &service.provider;
    service.configure(json!({"short_history": true}));
    let (_, page) = provider
        .resume_with_history(service.path(), "ses_read")
        .unwrap();
    assert_eq!(page.data.len(), 2);
    assert!(
        page.next_cursor.is_none(),
        "fewer than 50 messages must not prompt to load older messages"
    );
}

fn ownership_operations(
    provider: &OpenCodeProvider,
    path: &Path,
) -> Vec<Result<(), OpenCodeError>> {
    vec![
        provider.regenerate_title(path, "ses_read"),
        provider.session_details(path, "ses_read").map(|_| ()),
        provider.cancel_turn(path, "ses_read"),
        provider.select_agent(path, "ses_read", "plan"),
        provider.send_prompt_with_options(
            path,
            "ses_read",
            "Hello",
            None,
            Some("local/new"),
            Some("high"),
        ),
        provider.run_command(
            path,
            "ses_read",
            &OpenCodeCommandInput {
                name: "review".into(),
                text: String::new(),
                files: Vec::new(),
            },
            None,
            None,
        ),
        provider.enqueue_prompt(path, "ses_read", "msg_queued", "Next"),
        provider.inbox(path, "ses_read").map(|_| ()),
        provider.cancel_queued_prompt(path, "ses_read", "msg_queued"),
        provider
            .generate_from_context(path, "ses_read", "Question")
            .map(|_| ()),
        provider.background_shells(path, "ses_read").map(|_| ()),
        provider
            .shell_action(&path.to_string_lossy(), "ses_read", "sh_read", false)
            .map(|_| ()),
        provider
            .shell_action(&path.to_string_lossy(), "ses_read", "sh_read", true)
            .map(|_| ()),
    ]
}

#[test]
fn ownership_only_operations_do_not_depend_on_activity_reads() {
    let service = Service::new();
    service.configure(json!({"active_error": true}));
    let results = ownership_operations(&service.provider, service.path());
    let count = results.len();
    for result in results {
        result.unwrap();
    }
    let requests = service.requests();
    assert_eq!(
        requests
            .iter()
            .filter(|r| *r == "GET /api/session/ses_read")
            .count(),
        count
    );
    assert!(!requests.iter().any(|r| r.contains("/active")));
    assert!(requests.contains(&"POST /api/session/ses_read/model".into()));
    assert!(requests.contains(&"POST /api/session/ses_read/agent".into()));
    assert!(requests.contains(&"DELETE /api/shell/sh_read".into()));
}

#[test]
fn ownership_is_revalidated_before_history_and_every_operation() {
    let service = Service::new();
    let provider = &service.provider;
    provider
        .resume_with_history(service.path(), "ses_read")
        .unwrap();
    service.requests();

    for invalid in [
        json!({"directory": "/another-checkout"}),
        json!({"id": "ses_other"}),
        json!({"id": null}),
    ] {
        service.configure(json!({"directory": service.path(), "id": "ses_read"}));
        service.configure(invalid);
        assert!(provider
            .resume_with_history(service.path(), "ses_read")
            .is_err());
        let results = ownership_operations(provider, service.path());
        let count = results.len() + 1;
        assert!(results.into_iter().all(|result| result.is_err()));
        assert_eq!(service.requests(), vec!["GET /api/session/ses_read"; count]);
    }
    assert!(matches!(
        provider.resume_with_history(service.path(), "../invalid"),
        Err(OpenCodeError::InvalidSessionId)
    ));
    assert!(service.requests().is_empty());
}

#[test]
fn busy_checks_still_use_fresh_activity_and_fail_closed() {
    let service = Service::new();
    let provider = &service.provider;
    assert!(
        !provider
            .resume_session(service.path(), "ses_read")
            .unwrap()
            .session
            .is_working
    );
    service.configure(json!({"active": true, "archived": true}));
    service.requests();
    assert!(provider
        .set_session_archived(service.path(), "ses_read", true)
        .is_err());
    assert!(provider.delete_session(service.path(), "ses_read").is_err());
    assert!(provider.list_sessions(service.path()).unwrap().sessions[0].is_working);
    assert!(provider
        .ensure_checkout_idle(&service.path().canonicalize().unwrap())
        .is_err());
    let requests = service.requests();
    assert_eq!(
        requests
            .iter()
            .filter(|r| *r == "GET /api/session/active")
            .count(),
        4
    );
    assert!(requests.iter().all(|r| r.starts_with("GET ")));

    service.configure(json!({"active_error": true}));
    assert!(provider
        .set_session_archived(service.path(), "ses_read", true)
        .is_err());
    assert!(provider.delete_session(service.path(), "ses_read").is_err());
    assert_eq!(
        service.requests(),
        ["GET /api/session/ses_read", "GET /api/session/active"].repeat(2)
    );
    service.configure(json!({"active_error": false, "active": false}));
    provider
        .set_session_archived(service.path(), "ses_read", true)
        .unwrap();
    provider.delete_session(service.path(), "ses_read").unwrap();
    assert_eq!(
        service.requests(),
        [
            "GET /api/session/ses_read",
            "GET /api/session/active",
            "PATCH /api/session/ses_read",
            "GET /api/session/ses_read",
            "GET /api/session/active",
            "DELETE /api/session/ses_read",
        ]
    );
}

fn resume_reply(service: &Service, path: &Path) -> Result<Reply, String> {
    relocation_reply(
        service,
        AppCommand::Resume(SessionKey {
            scope: Scope {
                provider: Provider::OpenCode,
                project: path.to_string_lossy().into_owned(),
            },
            id: "ses_read".into(),
        }),
    )
}

fn relocation_reply(service: &Service, command: AppCommand) -> Result<Reply, String> {
    let mut run = service.runtime();
    let verify = matches!(command, AppCommand::VerifyOpenCodeMove { .. });
    let reply = run(command);
    let requests = service.requests();
    if verify {
        assert_eq!(requests, ["GET /api/session/ses_read"]);
    }
    assert!(requests.iter().all(|request| request.starts_with("GET ")));
    assert!(!requests.iter().any(|request| request.ends_with("/message")));
    reply
}

#[test]
fn relocation_from_discovery_verifies_the_id_and_directory_without_accessing_the_old_project() {
    for case in ["moved", "moved again", "different id", "relative directory"] {
        let service = Service::new();
        let destination = service
            .path()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let previous = service.path().join("deleted");
        let id = "ses_read";
        let from = SessionKey {
            scope: Scope {
                provider: Provider::OpenCode,
                project: previous.to_str().unwrap().into(),
            },
            id: id.into(),
        };
        let metadata = match case {
            "moved" => json!({"archived":true, "active_error":true}),
            "moved again" => json!({"directory": service.path().parent().unwrap()}),
            "different id" => json!({"id": "ses_other"}),
            _ => json!({"directory":"."}),
        };
        service.configure(metadata);
        let reply = relocation_reply(
            &service,
            AppCommand::VerifyOpenCodeMove {
                from: from.clone(),
                destination: destination.clone(),
            },
        );
        match case {
            "moved" => {
                let Ok(Reply::SessionMoved(change)) = reply else {
                    panic!("expected the verified destination")
                };
                assert_eq!(change.project.path, destination);
                assert_eq!(change.from, from);
                assert!(change.archived);
                assert!(!change.linked_worktree);
            }
            "moved again" => assert!(matches!(reply, Ok(Reply::Done))),
            _ => assert!(reply.is_err()),
        }
    }
}

fn repository(path: &Path) {
    git(path, &["init", "--quiet"]);
    fs::create_dir(path.join("src")).unwrap();
    fs::write(path.join("src/example.txt"), "fixture\n").unwrap();
    git(path, &["add", "src/example.txt"]);
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--quiet",
            "-m",
            "fixture",
        ],
    );
}

#[test]
fn resume_locates_a_moved_session_only_in_a_verified_linked_checkout() {
    let service = Service::new();
    repository(service.path());
    let destination = TestDirectory::new();
    git(
        service.path(),
        &[
            "worktree",
            "add",
            "--detach",
            destination.0.to_str().unwrap(),
        ],
    );
    service.configure(json!({"directory": destination.0}));

    assert!(matches!(
        service.provider.cancel_turn(service.path(), "ses_read"),
        Err(OpenCodeError::SessionNotInProject)
    ));
    assert!(matches!(
        service
            .provider
            .session_history(service.path(), "ses_read", None),
        Err(OpenCodeError::SessionNotInProject)
    ));
    service.requests();
    let Reply::SessionMoved(change) = resume_reply(&service, service.path()).unwrap() else {
        panic!("expected a verified relocation, not history under the old checkout")
    };
    assert!(change.linked_worktree);
    assert_eq!(change.from.id, "ses_read");
    assert_eq!(change.from.scope.project, service.path().to_string_lossy());
    assert_eq!(
        Path::new(&change.project.path),
        destination.0.canonicalize().unwrap()
    );
}

#[test]
fn cross_project_move_needs_an_open_destination_and_invalid_metadata_is_rejected() {
    for wrong in ["unrelated", "id", "missing"] {
        let service = Service::new();
        repository(service.path());
        let destination = TestDirectory::new();
        if wrong == "unrelated" {
            repository(&destination.0);
        } else {
            git(
                service.path(),
                &[
                    "worktree",
                    "add",
                    "--detach",
                    destination.0.to_str().unwrap(),
                ],
            );
        }
        service.configure(json!({"directory": destination.0}));
        if wrong == "id" {
            service.configure(json!({"id":"ses_other"}));
        }
        if wrong == "missing" {
            service.configure(json!({"directory":null}));
        }
        let reply = resume_reply(&service, service.path());
        if wrong == "unrelated" {
            let Ok(Reply::SessionMoved(change)) = reply else {
                panic!("expected an open-project hint, not a linked worktree")
            };
            assert!(!change.linked_worktree);
            assert_eq!(
                Path::new(&change.project.path),
                destination.0.canonicalize().unwrap()
            );
        } else {
            assert!(reply.is_err(), "{wrong}");
        }
    }
}

#[test]
fn relocation_keeps_repository_subdirectory_scopes() {
    for same_subpath in [true, false] {
        let service = Service::new();
        repository(service.path());
        let destination = TestDirectory::new();
        git(
            service.path(),
            &[
                "worktree",
                "add",
                "--detach",
                destination.0.to_str().unwrap(),
            ],
        );
        let source = service.path().join("src");

        let slot = Arc::new(ServerSlot::default());
        slot.connect(|_| Ok(service.server.clone())).unwrap();
        service
            .provider
            .inner
            .lock_servers()
            .as_mut()
            .unwrap()
            .insert(source.canonicalize().unwrap(), slot);
        service.configure(json!({"directory": if same_subpath { destination.0.join("src") } else { destination.0.clone() }}));
        let Ok(Reply::SessionMoved(change)) = resume_reply(&service, &source) else {
            panic!("expected a move")
        };
        assert_eq!(change.linked_worktree, same_subpath);
    }
}

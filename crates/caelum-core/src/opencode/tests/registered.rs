use super::*;

#[test]
fn registered_service_streams_external_work_and_survives_provider_shutdown() {
    if Command::new("python3").arg("--version").output().is_err() {
        return;
    }
    struct ExternalServer(std::process::Child);
    impl Drop for ExternalServer {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    for password in [None, Some("shared-secret")] {
        let directory = TestDirectory::new();
        let script = directory.0.join("service.py");
        fs::write(&script, include_str!("fixtures/registered_service.py")).unwrap();
        let mut command = Command::new("python3");
        command
            .arg(script)
            .current_dir(&directory.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(password) = password {
            command.env("TEST_PASSWORD", password);
        } else {
            command.env_remove("TEST_PASSWORD");
        }
        let mut external = ExternalServer(command.spawn().unwrap());
        let mut url = String::new();
        BufReader::new(external.0.stdout.take().unwrap())
            .read_line(&mut url)
            .unwrap();
        let url = url.trim();
        let registration = directory.0.join("service.json");
        let mut record =
            json!({ "url": url, "pid": external.0.id(), "version": "2.2.1", "password": password });

        record["pid"] = json!(external.0.id() + 1);
        fs::write(&registration, record.to_string()).unwrap();
        assert!(discover_service(&registration).is_none());
        record["pid"] = json!(external.0.id());
        record["version"] = json!("2.0.0");
        fs::write(&registration, record.to_string()).unwrap();
        assert!(discover_service(&registration).is_none());
        record["version"] = json!("2.2.1");
        fs::write(&registration, record.to_string()).unwrap();

        let mut provider =
            OpenCodeProvider::new(ApprovalBroker::default(), QuestionBroker::default());
        Arc::get_mut(&mut provider.inner).unwrap().service_file = Some(registration.clone());
        let events = provider.subscribe();
        let sessions = provider.list_sessions(&directory.0).unwrap();
        assert!(sessions.sessions[0].is_working);
        assert_eq!(
            provider
                .session_history(&directory.0, "ses_shared", None)
                .unwrap()
                .is_working,
            Some(true)
        );
        let server = provider
            .inner
            .lock_servers()
            .as_ref()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .current()
            .unwrap();
        assert_eq!(server.registered_pid, Some(u64::from(external.0.id())));
        let checkout = directory.0.canonicalize().unwrap();
        assert!(provider.ensure_checkout_idle(&checkout).is_err());

        server
            .request_json(Method::POST, "/external", &[], None)
            .unwrap();
        let event = events.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(event.event_type, "session.reasoning.delta");
        assert_eq!(event.data["delta"], "External thinking");
        assert!(events.try_recv().is_err());

        let attach = || provider.attach_session(checkout.to_str().unwrap(), "ses_shared");
        fs::remove_file(&registration).unwrap();
        assert!(
            attach().is_err(),
            "a cached stream is not proof of registration"
        );
        fs::write(&registration, record.to_string()).unwrap();
        fs::write(directory.0.join("moved"), "").unwrap();
        assert!(matches!(attach(), Err(OpenCodeError::SessionNotInProject)));
        fs::remove_file(directory.0.join("moved")).unwrap();
        fs::write(directory.0.join("view-only"), "").unwrap();
        let (session, _, interactive) = attach().unwrap();
        assert!(session.is_working && !interactive);
        fs::remove_file(directory.0.join("view-only")).unwrap();
        let (session, _, interactive) = attach().unwrap();
        assert!(session.is_working && interactive);
        let approvals = &provider.inner.approvals;
        let stale = approvals.pending().pop().expect("pre-existing approval");
        server
            .request_json(Method::POST, "/answer", &[], None)
            .unwrap();
        assert_eq!(
            events
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .event_type,
            "permission.replied"
        );
        assert!(approvals.pending().is_empty());
        assert!(approvals
            .resolve_prompt(&stale, ApprovalDecision::AllowOnce)
            .is_err());
        fs::remove_file(directory.0.join("answered")).unwrap();
        attach().unwrap();
        assert_eq!(approvals.pending().len(), 1);
        assert!(approvals
            .resolve_prompt(&stale, ApprovalDecision::Deny)
            .is_err());
        // A fresh read also retires permissions when the original client's
        // reply was missed rather than delivered over the event stream.
        fs::write(directory.0.join("answered"), "").unwrap();
        attach().unwrap();
        assert!(approvals.pending().is_empty());
        fs::remove_file(directory.0.join("answered")).unwrap();
        attach().unwrap();
        assert_eq!(approvals.pending().len(), 1);

        for _ in 0..3 {
            assert!(
                provider
                    .resume_session(&directory.0, "ses_shared")
                    .unwrap()
                    .session
                    .is_working
            );
            assert_eq!(
                provider
                    .session_history(&directory.0, "ses_shared", None)
                    .unwrap()
                    .is_working,
                Some(true)
            );
        }

        fs::write(directory.0.join("activity-error"), "").unwrap();
        assert!(matches!(
            provider.session_history(&directory.0, "ses_shared", None),
            Err(OpenCodeError::HttpStatus { status: 503, .. })
        ));
        fs::remove_file(directory.0.join("activity-error")).unwrap();
        fs::write(directory.0.join("activity-invalid"), "").unwrap();
        assert!(matches!(
            provider.list_sessions(&directory.0),
            Err(OpenCodeError::Protocol(_))
        ));
        fs::remove_file(directory.0.join("activity-invalid")).unwrap();
        fs::write(directory.0.join("idle"), "").unwrap();
        assert!(!provider.list_sessions(&directory.0).unwrap().sessions[0].is_working);
        assert_eq!(
            provider
                .session_history(&directory.0, "ses_shared", None)
                .unwrap()
                .is_working,
            Some(false)
        );
        provider.ensure_checkout_idle(&checkout).unwrap();
        provider.release_checkout(&checkout);
        assert!(provider.inner.lock_servers().as_ref().unwrap().is_empty());
        assert!(!server.alive.load(Ordering::Acquire));
        provider.shutdown();
        assert!(approvals.pending().is_empty());
        assert!(!directory.0.join("unexpected-write").exists());
        assert!(external.0.try_wait().unwrap().is_none());
        assert!(server
            .request_json(Method::GET, "/api/info", &[], None)
            .is_ok());
    }
}

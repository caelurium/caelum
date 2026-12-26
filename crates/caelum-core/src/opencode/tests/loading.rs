use super::*;

struct Service {
    child: std::process::Child,
    lines: Receiver<String>,
    url: String,
    directory: TestDirectory,
}

impl Service {
    fn new() -> Self {
        let directory = TestDirectory::new();
        for name in ["fast", "slow", "fresh", "hidden", "project-agent"] {
            fs::create_dir(directory.0.join(name)).unwrap();
        }
        let script = directory.0.join("service.py");
        fs::write(&script, include_str!("fixtures/loading_service.py")).unwrap();
        let mut child = Command::new("python3")
            .arg(script)
            .current_dir(&directory.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (send, lines) = mpsc::channel();
        let output = child.stdout.take().unwrap();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let url = lines.recv_timeout(Duration::from_secs(3)).unwrap();
        fs::write(
            directory.0.join("service.json"),
            json!({"url": url, "pid": child.id(), "version": "2.2.1"}).to_string(),
        )
        .unwrap();
        Self {
            child,
            lines,
            url,
            directory,
        }
    }

    fn provider(&self) -> OpenCodeProvider {
        let mut provider =
            OpenCodeProvider::new(ApprovalBroker::default(), QuestionBroker::default());
        Arc::get_mut(&mut provider.inner).unwrap().service_file =
            Some(self.directory.0.join("service.json"));
        provider
    }

    fn project(&self, name: &str) -> Project {
        Project::open(self.directory.0.join(name)).unwrap()
    }

    fn get(&self, route: &str) -> Value {
        Client::new()
            .get(format!("{}{route}", self.url))
            .send()
            .unwrap()
            .json()
            .unwrap()
    }

    fn blocked(&self) {
        assert_eq!(
            self.lines.recv_timeout(Duration::from_secs(3)).unwrap(),
            "blocked"
        );
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn configured_orchestrator_can_register_after_the_builtin_agents() {
    let service = Service::new();
    let path = service.directory.0.join("opencode.jsonc");
    let preset = config::patch_orchestrator_preset(None, true).unwrap();
    let original = format!("// Keep this config intact\n{preset}");
    fs::write(&path, &original).unwrap();
    let provider = service.provider();
    let choices = provider.choices(service.project("fresh").path()).unwrap();
    assert_eq!(
        choices
            .agents
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        ["build", "plan", "orchestrator"]
    );
    assert_eq!(choices.subagents[0].id, "orchestrator");
    let hidden = provider.choices(service.project("hidden").path()).unwrap();
    assert!(hidden.agents.iter().all(|a| a.id != "orchestrator"));
    assert!(hidden.subagents.is_empty());
    let counts = service.get("/test/counts");
    assert_eq!(counts["agents"]["hidden"], 3, "hidden is a settled result");
    assert_eq!(counts["models"], 2, "only the agents need to be retried");
    assert_eq!(fs::read_to_string(path).unwrap(), original);
    provider.shutdown();
}

#[test]
fn agent_discovery_respects_custom_code_mode_permissions() {
    let service = Service::new();
    let provider = service.provider();
    let path = service.directory.0.join("opencode.jsonc");
    for (checkout, effect) in [("fresh", "allow"), ("fast", "deny")] {
        let config = json!({
            "experimental": {"codemode_agents": true},
            "agents": {"orchestrator": {
                "mode": "all", "system": "Custom coordinator",
                "permissions": [{"action": "execute", "resource": "*", "effect": effect}]
            }}
        });
        let original = format!("// Keep the user's rules\n{config}\n");
        fs::write(&path, &original).unwrap();
        let choices = provider.choices(service.project(checkout).path()).unwrap();
        assert!(choices.agents.iter().any(|a| a.id == "orchestrator"));
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
    provider.shutdown();
}

#[test]
fn a_project_orchestrator_does_not_install_global_permissions() {
    let service = Service::new();
    let provider = service.provider();
    let choices = provider
        .choices(service.project("project-agent").path())
        .unwrap();
    assert!(choices.agents.iter().any(|a| a.id == "orchestrator"));
    assert!(!service.directory.0.join("opencode.jsonc").exists());
    provider.shutdown();
}

#[test]
fn explicitly_unavailable_orchestrator_is_not_reinstalled_or_awaited() {
    let service = Service::new();
    let provider = service.provider();
    let path = service.directory.0.join("opencode.jsonc");
    for (checkout, setting) in [("fresh", "disabled"), ("hidden", "hidden")] {
        let original = json!({"agents":{"orchestrator":{(setting):true}}}).to_string();
        fs::write(&path, &original).unwrap();
        let choices = provider.choices(service.project(checkout).path()).unwrap();
        assert!(choices.agents.iter().all(|a| a.id != "orchestrator"));
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert_eq!(service.get("/test/counts")["agents"][checkout], 1);
    }
    provider.shutdown();
}

#[test]
fn slow_project_initialization_does_not_block_existing_or_new_projects() {
    let service = Service::new();
    let provider = service.provider();
    provider.server(&service.project("fast")).unwrap();
    let slow = {
        let provider = provider.clone();
        let project = service.project("slow");
        thread::spawn(move || provider.server(&project))
    };
    service.blocked();
    let same_project = {
        let provider = provider.clone();
        let project = service.project("slow");
        thread::spawn(move || provider.server(&project))
    };
    let (send, replies) = mpsc::channel();
    let readers: Vec<_> = ["fast", "fresh"]
        .into_iter()
        .map(|name| {
            let provider = provider.clone();
            let project = service.project(name);
            let send = send.clone();
            thread::spawn(move || {
                send.send(provider.session_history(project.path(), &format!("ses_{name}"), None))
                    .unwrap();
            })
        })
        .collect();
    let first = replies.recv_timeout(Duration::from_secs(2));
    let second = replies.recv_timeout(Duration::from_secs(2));

    service.get("/test/release");
    for reader in readers {
        reader.join().unwrap();
    }
    let slow = slow.join().unwrap().unwrap();
    assert!(Arc::ptr_eq(&slow, &same_project.join().unwrap().unwrap()));
    for reply in [first, second] {
        let page = reply
            .expect("unrelated history must finish while startup is blocked")
            .unwrap();
        assert_eq!(page.data[0]["text"], "Saved");
        assert_eq!(page.next_cursor.as_deref(), Some("opaque"));
    }
    assert_eq!(service.get("/test/counts")["streams"], 3);
    provider.shutdown();
}

#[test]
fn retired_startup_cannot_replace_a_new_connection_or_restore_stale_questions() {
    for shutdown in [false, true] {
        let service = Service::new();
        let provider = service.provider();
        let project = service.project("slow");
        let old = {
            let provider = provider.clone();
            let project = project.clone();
            thread::spawn(move || provider.server(&project))
        };
        service.blocked();
        let slot = provider
            .inner
            .lock_servers()
            .as_ref()
            .unwrap()
            .get(project.path())
            .unwrap()
            .clone();
        let waiter = thread::spawn(move || slot.connect(|_| panic!("retired slot reconnected")));
        let replacement = if shutdown {
            provider.shutdown();
            assert!(matches!(
                provider.server(&project),
                Err(OpenCodeError::Closed)
            ));
            None
        } else {
            provider.release_checkout(project.path());
            Some(provider.server(&project).unwrap())
        };

        assert!(matches!(waiter.join().unwrap(), Err(OpenCodeError::Closed)));
        service.get("/test/release");
        assert!(matches!(old.join().unwrap(), Err(OpenCodeError::Closed)));
        if let Some(replacement) = replacement {
            assert!(Arc::ptr_eq(
                &provider.server(&project).unwrap(),
                &replacement
            ));
            assert!(replacement.alive.load(Ordering::Acquire));
            let questions = provider.inner.questions.pending();
            assert_eq!(questions.len(), 1);
            assert_eq!(questions[0].request_id, "frm_attempt_2");
        } else {
            assert!(provider.inner.questions.pending().is_empty());
            assert!(provider.inner.lock_servers().is_none());
        }
        provider.shutdown();
    }
}

#[test]
fn failed_and_disconnected_slots_can_retry_but_closed_slots_cannot() {
    let slot = ServerSlot::default();
    assert!(slot.connect(|_| Err(OpenCodeError::Closed)).is_err());
    let connect = |alive| {
        let mut server = OpenCodeServer::new("http://127.0.0.1:1".into(), None)?;
        server.alive = alive;
        Ok(Arc::new(server))
    };
    let first = slot.connect(connect).unwrap();
    first.alive.store(false, Ordering::Release);
    let second = slot.connect(connect).unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
    slot.close();
    assert!(!second.alive.load(Ordering::Acquire));
    assert!(matches!(slot.connect(connect), Err(OpenCodeError::Closed)));
}

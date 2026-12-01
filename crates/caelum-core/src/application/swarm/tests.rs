use super::*;
mod evidence;
mod lifecycle;
mod live;
mod mail;
mod messages;
mod notebook;
mod pool;
mod reports;
mod scheduling;
use crate::application::{Command, Event, Provider, Reply, Scope, Summary, Workspace};

fn lead() -> (Workspace, SessionKey) {
    let mut app = Workspace::default();
    let scope = Scope {
        project: "/projects/example".into(),
        provider: Provider::OpenCode,
    };
    app.new_session(scope.clone());
    app.sessions[0].remote_id = Some("ses_lead".into());
    (
        app,
        SessionKey {
            scope,
            id: "ses_lead".into(),
        },
    )
}

#[test]
fn fifty_legacy_workers_keep_stage_order_their_assignments_and_the_lead_draft() {
    let (mut app, lead) = lead();
    app.sessions[0].draft = "keep this draft".into();
    let setup = Setup {
        workers: 50,
        writers: 20,
        writer_model: Model {
            id: Some("example/writer".into()),
            effort: None,
        },
        ..Default::default()
    };
    app.start_swarm(0, "Migrate settings".into(), setup.clone())
        .unwrap();
    let (plan, _) = app.commands().pop().unwrap();
    let workers = (0..50)
        .map(|i| {
            let role = if i < 30 { Role::Explore } else { Role::Write };
            serde_json::from_value(serde_json::json!({
                "title": format!("Component {i}"), "brief": format!("Investigate component {i}"),
                "role": role, "model": setup.model(role), "state": "Queued", "report": ""
            }))
            .unwrap()
        })
        .collect();
    let reader = ProjectInfo {
        path: "/worktrees/reader".into(),
        name: "reader".into(),
    };
    app.apply(Event::Completed(
        plan,
        Ok(Reply::Swarm(Box::new(Outcome::Plan {
            title: Some("Settings API Migration".into()),
            base: "a".repeat(40),
            reader: Some(reader.clone()),
            workers,
        }))),
    ));
    assert_eq!(
        app.sessions[0].swarm.run.as_ref().unwrap().display_title(),
        "Settings API Migration"
    );
    let mut sent = 0;
    let mut explorers_completed = 0usize;
    let mut explorer_confirmed = false;
    let mut writer_confirmed = false;
    loop {
        let batch = app.commands();
        if batch.is_empty() {
            break;
        }
        for (request, cmd) in batch {
            match cmd {
                Command::Swarm(op) => match *op {
                    Operation::Confirm { stage, .. } => {
                        let summary = match stage {
                            Role::Explore => {
                                assert_eq!(explorers_completed, 30);
                                explorer_confirmed = true;
                                "Confirmed: prioritize settings loader migration".into()
                            }
                            Role::Write => {
                                writer_confirmed = true;
                                "Confirmed: all 20 writer edits align".into()
                            }
                        };
                        app.apply(Event::Completed(
                            request,
                            Ok(Reply::Swarm(Box::new(Outcome::Confirmation(
                                stage, summary,
                            )))),
                        ));
                    }
                    Operation::Create {
                        lead: owner,
                        id,
                        slot,
                        role,
                        model,
                        ..
                    } => {
                        assert_eq!(owner, lead);
                        let project = if slot < 30 {
                            assert_eq!(role, Role::Explore);
                            reader.clone()
                        } else {
                            assert_eq!(
                                explorers_completed, 30,
                                "writers must wait until all explorers complete"
                            );
                            assert!(
                                explorer_confirmed,
                                "writers must wait for orchestrator explorer confirmation"
                            );
                            assert_eq!(model, setup.writer_model);
                            ProjectInfo {
                                path: format!("/worktrees/{slot}"),
                                name: "writer".into(),
                            }
                        };
                        let key = SessionKey {
                            scope: Scope {
                                project: project.path.clone(),
                                provider: Provider::OpenCode,
                            },
                            id: format!("ses_swarm{id}w{slot}"),
                        };
                        app.apply(Event::Completed(
                            request,
                            Ok(Reply::Swarm(Box::new(Outcome::Created {
                                fresh: true,
                                key,
                                project,
                                options: Options {
                                    model: model.id,
                                    ..Default::default()
                                },
                            }))),
                        ));
                    }
                    _ => panic!("wrong effect"),
                },
                Command::SwarmAssignment(key, text, ..) => {
                    assert_ne!(key, lead);
                    assert!(text.contains("Migrate settings"));
                    let child = app
                        .sessions
                        .iter()
                        .position(|s| s.key().as_ref() == Some(&key))
                        .unwrap();
                    let (_, slot) = app.swarm_lead(child).unwrap();
                    if slot >= 30 {
                        assert!(
                            text.contains("Orchestrator-confirmed explorer findings"),
                            "writer prompt should include orchestrator confirmation"
                        );
                        assert!(text.contains("prioritize settings loader migration"));
                        assert!(
                            text.contains("Completed explorer findings"),
                            "writer prompt should include completed explorer findings"
                        );
                        assert!(text.contains("Finding from explorer 0"));
                    }
                    app.apply(Event::Completed(request, Ok(Reply::Sent(None))));
                    if slot < 30 {
                        app.sessions[child].conversation.entries.push(
                            crate::application::Entry::new(
                                format!("msg-{slot}"),
                                crate::application::EntryKind::Assistant,
                                format!("Finding from explorer {slot}"),
                                true,
                            ),
                        );
                        explorers_completed += 1;
                    } else {
                        app.sessions[child].conversation.entries.push(
                            crate::application::Entry::new(
                                format!("msg-{slot}"),
                                crate::application::EntryKind::Assistant,
                                format!("Applied fix {slot}"),
                                true,
                            ),
                        );
                    }
                    app.swarm_turn(child, Turn::Complete);
                    sent += 1;
                }
                _ => {}
            }
        }
    }
    assert!(explorer_confirmed);
    assert!(writer_confirmed);
    let replies = &app.sessions[0].conversation.entries;
    assert_eq!(
        replies.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(),
        [
            "Confirmed: prioritize settings loader migration",
            "Confirmed: all 20 writer edits align"
        ]
    );
    assert!(replies
        .iter()
        .all(|e| e.kind() == crate::application::EntryKind::Assistant && e.complete()));
    assert_eq!(sent, 50);
    assert_eq!(app.sessions.len(), 51);
    assert_eq!(app.selected, Some(0));
    assert_eq!(app.sessions[0].draft, "keep this draft");
    for slot in 0..50 {
        let child = app.swarm_child(0, slot).unwrap();
        assert_eq!(app.swarm_lead(child), Some((0, slot)));
        let key = app.sessions[child].key().unwrap();
        let mut event = caelum_protocol::OpenCodeEvent {
            project_path: key.scope.project,
            event_type: "session.execution.succeeded".into(),
            data: serde_json::json!({"sessionID":key.id}),
            location: None,
            id: None,
            created: None,
        };
        app.apply(Event::OpenCode(event.clone()));
        assert!(matches!(
            app.sessions[0].swarm.run.as_ref().unwrap().workers[slot].state,
            WorkerState::Child {
                turn: Turn::Complete,
                ..
            }
        ));
        event.event_type = "session.step.started".into();
        app.apply(Event::OpenCode(event));
    }
    let run = app.sessions[0].swarm.run.as_ref().unwrap();
    assert_eq!(
        run.workers
            .iter()
            .filter(|w| matches!(
                w.state,
                WorkerState::Child {
                    turn: Turn::Running,
                    ..
                }
            ))
            .count(),
        50
    );
    let mut restored = (**run).clone();
    restored.restore();
    assert!(restored.workers.iter().all(|w| matches!(
        w.state,
        WorkerState::Child {
            turn: Turn::Unconfirmed,
            ..
        }
    )));
    app.stop_swarm(0);
    assert_eq!(
        app.commands()
            .iter()
            .filter(|(_, cmd)| matches!(cmd, Command::Cancel(_)))
            .count(),
        50
    );
}

#[test]
fn cancelled_plans_and_wrong_provider_cannot_launch_workers() {
    let (mut app, lead) = lead();
    app.sessions[0].remote_id = None;
    app.start_swarm(0, "Map the repository".into(), Setup::default())
        .unwrap();
    let (id, _) = app.commands().pop().unwrap();
    app.stop_swarm(0);
    app.apply(Event::Completed(
        id,
        Ok(Reply::Session(Summary {
            key: lead,
            title: String::new(),
            working: false,
            updated_at: None,
            options: Default::default(),
        })),
    ));
    assert!(app.commands().is_empty());
    for provider in [Provider::Antigravity, Provider::Codex] {
        app.sessions[0].scope.provider = provider;
        assert!(app
            .start_swarm(0, "Map files".into(), Setup::default())
            .is_err());
    }
}

#[test]
fn stopping_drops_undispatched_assignments_and_ignores_late_worktree_results() {
    let (mut app, _) = lead();
    let setup = Setup {
        workers: 5,
        ..Default::default()
    };
    app.start_swarm(0, "Trace the config loader".into(), setup.clone())
        .unwrap();
    let (plan, _) = app.commands().pop().unwrap();
    let tasks: Vec<_> = (0..setup.workers)
        .map(|i| {
            serde_json::json!({
                "title": format!("Caller {i}"), "brief": "Trace the caller to the config loader",
                "acceptance": "Identify the caller", "depends_on": []
            })
        })
        .collect();
    let workers = backend::assignments(&serde_json::to_string(&tasks).unwrap(), &setup).unwrap();
    let project = ProjectInfo {
        path: "/worktrees/reader".into(),
        name: "reader".into(),
    };
    app.apply(Event::Completed(
        plan,
        Ok(Reply::Swarm(Box::new(Outcome::Plan {
            title: None,
            base: "a".repeat(40),
            reader: Some(project.clone()),
            workers,
        }))),
    ));
    let prepare = app.commands();
    assert_eq!(prepare.len(), 4);
    let created = |request, cmd| {
        let Command::Swarm(op) = cmd else {
            panic!("expected provisioning")
        };
        let Operation::Create { id, slot, .. } = *op else {
            panic!("expected a worker")
        };
        let key = SessionKey {
            scope: Scope {
                project: project.path.clone(),
                provider: Provider::OpenCode,
            },
            id: format!("ses_swarm{id}w{slot}"),
        };
        Event::Completed(
            request,
            Ok(Reply::Swarm(Box::new(Outcome::Created {
                fresh: true,
                key,
                project: project.clone(),
                options: Options::default(),
            }))),
        )
    };
    let mut responses = prepare.into_iter().map(|(n, cmd)| created(n, cmd));
    app.apply(responses.next().unwrap());
    let mut snapshot = app.snapshot();
    let child = app.swarm_child(0, 0).unwrap();
    assert!(app.sessions[child].submitting());
    assert!(snapshot.sessions[child].pending_submission.is_none());
    let saved = Arc::make_mut(snapshot.sessions[0].swarm.as_mut().unwrap());
    saved.restore();
    assert!(matches!(saved.phase, Phase::Paused { .. }));
    assert!(matches!(
        saved.workers[0].state,
        WorkerState::Child {
            turn: Turn::Unconfirmed,
            ..
        }
    ));
    assert!(saved.workers[1..]
        .iter()
        .all(|w| w.state == WorkerState::Queued));

    app.stop_swarm(0);
    for event in responses {
        app.apply(event);
    }
    app.resume_swarm(0);
    assert!(app.commands().iter().all(|(_, cmd)| !matches!(
        cmd,
        Command::SwarmAssignment(..) | Command::Swarm(_) | Command::Send(..)
    )));
    assert!(!app.sessions[child].working());
    assert!(app.sessions[0]
        .swarm
        .run
        .as_ref()
        .unwrap()
        .workers
        .iter()
        .all(|w| w.state.settled()));
}

#[test]
fn combined_review_includes_uncommitted_files_and_attributes_conflicts_without_touching_the_lead() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("repo");
    std::fs::create_dir(&project).unwrap();
    let root = project.to_str().unwrap();
    changes::git(root, &["init", "-q"]).unwrap();
    std::fs::write(project.join("settings"), "base\n").unwrap();
    changes::git(root, &["add", "."]).unwrap();
    changes::git(root, &["commit", "-qm", "base"]).unwrap();
    let base = changes::git(root, &["rev-parse", "HEAD"]).unwrap();
    let mut writers = Vec::new();
    for slot in 0..2 {
        let name = branch("example", Some(slot));
        let path = temp.path().join(format!("worker-{slot}"));
        changes::git(
            root,
            &[
                "worktree",
                "add",
                "-qb",
                &name,
                path.to_str().unwrap(),
                &base,
            ],
        )
        .unwrap();
        std::fs::write(path.join(format!("new-{slot}")), format!("change {slot}\n")).unwrap();
        writers.push((slot, path.to_str().unwrap().to_owned(), name));
    }
    let review = changes::review(root, &base, &writers).unwrap();
    assert_eq!(review.contributors, [(0, 1), (1, 1)]);
    assert!(review.patch.contains("+change 0") && review.patch.contains("+change 1"));
    for (n, p, _) in &writers {
        std::fs::write(
            std::path::Path::new(p).join("settings"),
            format!("choice {n}\n"),
        )
        .unwrap();
    }
    let conflict = changes::review(root, &base, &writers).unwrap();
    assert_eq!(conflict.conflicts.len(), 1);
    assert!(
        conflict.conflicts[0].contains("Worker 2") && conflict.conflicts[0].contains("settings")
    );
    assert_eq!(changes::git(root, &["status", "--porcelain"]).unwrap(), "");
    assert_eq!(changes::git(root, &["rev-parse", "HEAD"]).unwrap(), base);
    assert!(
        changes::git(&writers[0].1, &["diff", "--cached", "--name-only"])
            .unwrap()
            .is_empty()
    );
}

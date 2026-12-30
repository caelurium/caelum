use caelum_protocol::{
    ProjectInfo, WorktreeActivity, WorktreeLifecycle, WorktreeLifecycleFlag,
    WorktreeLifecycleSnapshot, WorktreePruneReport,
};

use super::worktree_lifecycle::{
    DEFAULT_WORKTREE_IDLE_DAYS, MAX_WORKTREE_IDLE_DAYS, MIN_WORKTREE_IDLE_DAYS,
};
use crate::application::{
    Attachment, Command, Event, Provider, QueuedPrompt, Reply, Scope, Task, TaskReply, Workspace,
};

const WEEK_MS: u64 = 7 * 24 * 60 * 60 * 1_000;

fn scope(project: &str) -> Scope {
    Scope {
        project: project.into(),
        provider: Provider::Codex,
    }
}

fn lifecycle(path: &str, flags: Vec<WorktreeLifecycleFlag>) -> WorktreeLifecycle {
    WorktreeLifecycle {
        path: path.into(),
        branch: Some("feature".into()),
        head_oid: "abc123".into(),
        pr_number: Some(42),
        flags,
    }
}

fn snapshot(project: &str, worktrees: Vec<WorktreeLifecycle>) -> WorktreeLifecycleSnapshot {
    WorktreeLifecycleSnapshot {
        project: project.into(),
        worktrees,
    }
}

fn completed(app: &mut Workspace, id: u64, reply: TaskReply) {
    app.apply(Event::Completed(id, Ok(Reply::Task(reply))));
}

fn find_task(app: &mut Workspace, predicate: impl Fn(&Task) -> bool) -> Option<(u64, Task)> {
    app.commands()
        .into_iter()
        .find_map(|(id, command)| match command {
            Command::Task(task) if predicate(&task) => Some((id, task)),
            _ => None,
        })
}

#[test]
fn refresh_carries_live_activity_and_accepts_the_current_generation() {
    let mut app = Workspace::default();
    app.projects.push(ProjectInfo {
        path: "/main".into(),
        name: "Main".into(),
    });
    app.project_roots.insert("/linked".into(), "/main".into());
    app.managed_worktrees.insert("/linked".into());
    let index = app.new_session(scope("/linked"));
    app.sessions[index].last_activity = Some(5_000);
    app.sessions[index].conversation.set_working(true);
    app.preferences.worktree_idle_days = 14;

    app.refresh_worktree_lifecycle("/linked");
    let (request, task) = find_task(&mut app, |task| {
        matches!(task, Task::WorktreeLifecycle { .. })
    })
    .expect("lifecycle refresh task");
    let Task::WorktreeLifecycle {
        project,
        managed,
        idle_days,
        activity,
        ..
    } = task
    else {
        unreachable!()
    };
    assert_eq!(project, "/main");
    assert_eq!(idle_days, 14);
    assert_eq!(
        managed,
        std::collections::BTreeSet::from(["/linked".into()])
    );
    assert_eq!(
        activity.get("/linked"),
        Some(&WorktreeActivity {
            last_activity_ms: Some(5_000),
            busy: true,
            ..Default::default()
        })
    );

    let snapshot = snapshot(
        "/main",
        vec![lifecycle(
            "/linked",
            vec![
                WorktreeLifecycleFlag::Merged,
                WorktreeLifecycleFlag::CleanIdle,
            ],
        )],
    );
    completed(
        &mut app,
        request,
        TaskReply::WorktreeLifecycle(snapshot.clone()),
    );
    assert_eq!(app.worktree_lifecycle("/linked"), Some(&snapshot));
    assert_eq!(
        app.session_merged_pull_request_number(&app.sessions[index]),
        Some(42)
    );
}

#[test]
fn refresh_during_an_in_flight_read_discards_the_old_reply_and_reads_again() {
    let mut app = Workspace::default();
    app.refresh_worktree_lifecycle("/main");
    let (request, _) = find_task(&mut app, |task| {
        matches!(task, Task::WorktreeLifecycle { .. })
    })
    .expect("first refresh");

    app.refresh_worktree_lifecycle("/main");
    assert!(
        find_task(&mut app, |task| matches!(
            task,
            Task::WorktreeLifecycle { .. }
        ))
        .is_none(),
        "a second read waits for the in-flight generation"
    );

    let stale = snapshot(
        "/main",
        vec![lifecycle("/linked", vec![WorktreeLifecycleFlag::Merged])],
    );
    completed(
        &mut app,
        request,
        TaskReply::WorktreeLifecycle(stale.clone()),
    );
    assert!(
        app.worktree_lifecycle("/main").is_none(),
        "a superseded snapshot must not replace newer state"
    );
    assert!(
        find_task(&mut app, |task| matches!(
            task,
            Task::WorktreeLifecycle { .. }
        ))
        .is_some(),
        "the deferred invalidation is retried"
    );
}

#[test]
fn batch_prune_reserves_turns_until_the_report_and_refreshes_afterward() {
    let mut app = Workspace::default();
    app.projects.push(ProjectInfo {
        path: "/main".into(),
        name: "Main".into(),
    });
    app.projects.push(ProjectInfo {
        path: "/linked".into(),
        name: "Linked".into(),
    });
    app.project_roots.insert("/linked".into(), "/main".into());
    app.managed_worktrees.insert("/linked".into());
    let index = app.new_session(scope("/linked"));

    let target = lifecycle(
        "/linked",
        vec![
            WorktreeLifecycleFlag::Merged,
            WorktreeLifecycleFlag::CleanIdle,
        ],
    );
    app.prune_merged_worktrees("/linked", vec![target]);
    let (request, task) =
        find_task(&mut app, |task| matches!(task, Task::PruneMerged { .. })).expect("prune task");
    let Task::PruneMerged {
        automatic,
        guard: Some(guard),
        ..
    } = task
    else {
        panic!("prune task carries the live reservation")
    };
    assert!(!automatic);
    assert!(!guard.busy("/linked"));
    // Completion processing must still report a reserved checkout with no prompts.
    app.advance_queue(index);
    assert!(app.sessions[index]
        .error
        .take()
        .is_some_and(|error| error.contains("cleaned up")));
    assert!(!app.send(index, "start a competing turn".into()));
    assert!(app.sessions[index]
        .error
        .as_deref()
        .is_some_and(|error| error.contains("cleaned up")));

    let report = WorktreePruneReport {
        project: "/main".into(),
        removed: vec!["/linked".into()],
        skipped: vec![("/other".into(), "running".into())],
        automatic: false,
    };
    app.apply(Event::Completed(
        request,
        Ok(Reply::Task(TaskReply::WorktreePruned(report.clone()))),
    ));
    assert_eq!(app.worktree_prune_report("/main"), Some(&report));
    assert!(!guard.is_reserved("/linked"));
    assert!(!app.projects.iter().any(|project| project.path == "/linked"));
    assert!(app.sessions[index].archived());
    assert!(
        find_task(&mut app, |task| matches!(
            task,
            Task::WorktreeLifecycle { .. }
        ))
        .is_some(),
        "a completed prune invalidates and refreshes the lifecycle snapshot"
    );
}

#[test]
fn running_targets_are_flagged_busy_for_the_worker_to_skip() {
    let mut app = Workspace::default();
    app.managed_worktrees.insert("/linked".into());
    app.project_roots.insert("/linked".into(), "/main".into());
    app.project_roots
        .insert("/linked/sub".into(), "/main".into());
    let index = app.new_session(scope("/linked/sub"));
    app.sessions[index].conversation.set_working(true);
    let target = lifecycle("/linked", vec![WorktreeLifecycleFlag::Merged]);
    app.prune_merged_worktrees("/main", vec![target]);
    let (_, task) =
        find_task(&mut app, |task| matches!(task, Task::PruneMerged { .. })).expect("prune task");
    let Task::PruneMerged {
        guard: Some(guard), ..
    } = task
    else {
        panic!("reservation")
    };
    assert!(guard.busy("/linked"));
    assert!(guard.is_reserved("/linked"));
    assert!(!app.send(index, "try to keep working".into()));
    assert!(app.sessions[index]
        .error
        .as_deref()
        .is_some_and(|error| error.contains("cleaned up")));
}

#[test]
fn manual_and_weekly_prune_recheck_unsent_work_after_an_idle_preview() {
    use WorktreeLifecycleFlag::{CleanIdle, Merged};

    for automatic in [false, true] {
        let mut app = Workspace::default();
        let targets = ["/draft", "/attachment", "/side", "/context", "/idle"].map(|path| {
            app.project_roots.insert(path.into(), "/main".into());
            app.managed_worktrees.insert(path.into());
            lifecycle(path, vec![Merged, CleanIdle])
        });
        app.refresh_worktree_lifecycle("/main");
        let (id, _) = find_task(&mut app, |task| {
            matches!(task, Task::WorktreeLifecycle { .. })
        })
        .unwrap();
        completed(
            &mut app,
            id,
            TaskReply::WorktreeLifecycle(snapshot("/main", targets.to_vec())),
        );

        let draft = app.new_session(scope("/draft"));
        app.sessions[draft].draft = "unsent".into();
        let attached = app.new_session(scope("/attachment"));
        app.sessions[attached].attachments.push(Attachment::new(
            "file.rs".into(),
            "context".into(),
            None,
            false,
        ));
        let side = app.new_session(scope("/side"));
        let context = app.new_session(scope("/context"));
        app.sessions[side].side_draft = "unsent question".into();
        app.sessions[context].side_attachments.push(Attachment::new(
            "side.rs".into(),
            "context".into(),
            None,
            false,
        ));
        assert!(app.worktree_in_use("/side"));
        assert!(app.worktree_in_use("/context"));

        if automatic {
            app.set_weekly_worktree_cleanup(true);
            app.poll_worktree_cleanup(0);
            app.poll_worktree_cleanup(WEEK_MS);
        } else {
            app.prune_merged_worktrees("/main", targets.to_vec());
        }
        let (_, task) =
            find_task(&mut app, |task| matches!(task, Task::PruneMerged { .. })).unwrap();
        let Task::PruneMerged {
            guard: Some(guard), ..
        } = task
        else {
            panic!("expected a prune reservation")
        };
        assert!(guard.busy("/draft"));
        assert!(guard.busy("/attachment"));
        assert!(guard.busy("/side"));
        assert!(guard.busy("/context"));
        assert!(guard.is_reserved("/idle"));
        assert!(!guard.busy("/idle"));
    }
}

#[test]
fn reserved_checkout_rejects_draft_retarget_and_general_attachment_until_release() {
    let mut app = Workspace::default();
    for path in ["/main", "/linked"] {
        app.projects.push(ProjectInfo {
            path: path.into(),
            name: path.into(),
        });
    }
    app.project_roots.insert("/linked".into(), "/main".into());
    app.managed_worktrees.insert("/linked".into());
    let draft = app.new_thread(scope("/main"), None);
    app.sessions[draft].sync_draft_text("keep this draft");
    let general = app.new_background_general_draft(Provider::Codex);
    app.sessions[general].sync_draft_text("general draft");
    app.prune_merged_worktrees(
        "/main",
        vec![lifecycle("/linked", vec![WorktreeLifecycleFlag::Merged])],
    );
    let (id, _) = find_task(&mut app, |task| matches!(task, Task::PruneMerged { .. })).unwrap();
    assert!(app.retarget_session(draft, "/linked").is_err());
    assert_eq!(app.sessions[draft].scope.project, "/main");
    assert!(!app.attach_to_project(general, "/linked".into()));
    assert!(app.sessions[general].unbound);

    app.apply(Event::Completed(id, Err("cleanup cancelled".into())));
    assert_eq!(app.retarget_session(draft, "/linked"), Ok(true));
    assert_eq!(app.sessions[draft].draft, "keep this draft");
    assert!(app.attach_to_project(general, "/linked".into()));
    assert_eq!(app.sessions[general].draft, "general draft");
}

#[test]
fn composer_activity_after_dispatch_protects_only_the_affected_reservations() {
    let mut app = Workspace::default();
    let paths = [
        "/typed", "/side", "/image", "/direct", "/home", "/summary", "/idle",
    ];
    let targets = paths.map(|path| {
        app.project_roots.insert(path.into(), "/main".into());
        app.managed_worktrees.insert(path.into());
        lifecycle(path, vec![WorktreeLifecycleFlag::Merged])
    });
    let typed = app.new_session(scope("/typed/sub"));
    let image = app.new_session(scope("/image"));
    let direct = app.new_session(scope("/direct"));
    let parent = app.new_session(scope("/summary"));
    app.projects.push(ProjectInfo {
        name: "Home target".into(),
        path: "/home".into(),
    });
    app.home_select_project("/home".into());
    app.home.draft.attachments.push(Attachment::new(
        "notes.rs".into(),
        "context".into(),
        None,
        false,
    ));
    app.prune_merged_worktrees("/main", targets.to_vec());
    let (_, task) = find_task(&mut app, |task| matches!(task, Task::PruneMerged { .. })).unwrap();
    let Task::PruneMerged {
        guard: Some(guard), ..
    } = task
    else {
        panic!("expected a prune reservation")
    };
    assert!(paths
        .iter()
        .all(|path| guard.is_reserved(path) && !guard.busy(path)));

    app.sessions[typed].sync_draft_text("new draft");
    let side = app.new_background_session(scope("/side"));
    app.sessions[side].sync_side_draft_text("new question");
    app.attach_image(image, "paste.png".into(), vec![1]);
    app.attach(
        direct,
        Attachment::new("file.rs".into(), "context".into(), None, false),
    );
    let transferred = app.home_project_draft().unwrap();
    assert_eq!(app.sessions[transferred].attachments.len(), 1);
    app.start_fresh_with_summary(parent).unwrap();

    assert!(guard.busy("/typed"));
    assert!(guard.busy("/side"));
    assert!(guard.busy("/image"));
    assert!(guard.busy("/direct"));
    assert!(guard.busy("/home"));
    assert!(guard.busy("/summary"));
    assert!(!guard.busy("/idle"));
}

#[test]
fn weekly_cleanup_schedules_refreshes_then_prunes_only_eligible_merged_worktrees() {
    let mut app = Workspace::default();
    let now = 1_000_000;
    assert_eq!(app.poll_worktree_cleanup(now), (false, None));

    app.set_weekly_worktree_cleanup(true);
    let (changed, next) = app.poll_worktree_cleanup(now);
    assert!(changed);
    assert_eq!(next, Some(now + WEEK_MS));
    assert_eq!(
        app.poll_worktree_cleanup(now + 1),
        (false, Some(now + WEEK_MS))
    );

    app.refresh_worktree_lifecycle("/main");
    let (read, _) = find_task(&mut app, |task| {
        matches!(task, Task::WorktreeLifecycle { .. })
    })
    .expect("lifecycle read");
    completed(
        &mut app,
        read,
        TaskReply::WorktreeLifecycle(snapshot(
            "/main",
            vec![
                lifecycle(
                    "/main/linked",
                    vec![
                        WorktreeLifecycleFlag::Merged,
                        WorktreeLifecycleFlag::CleanIdle,
                    ],
                ),
                lifecycle(
                    "/main/dirty",
                    vec![WorktreeLifecycleFlag::Merged, WorktreeLifecycleFlag::Dirty],
                ),
                lifecycle(
                    "/main/private",
                    vec![
                        WorktreeLifecycleFlag::Merged,
                        WorktreeLifecycleFlag::Ignored,
                    ],
                ),
            ],
        )),
    );

    let due = now + WEEK_MS;
    let (changed, next) = app.poll_worktree_cleanup(due);
    assert!(changed);
    assert!(next.is_some_and(|next| next > due));
    let (request, task) = find_task(&mut app, |task| matches!(task, Task::PruneMerged { .. }))
        .expect("automatic prune");
    let Task::PruneMerged {
        automatic, targets, ..
    } = task
    else {
        unreachable!()
    };
    assert!(automatic);
    assert_eq!(
        targets
            .iter()
            .map(|target| target.path.as_str())
            .collect::<Vec<_>>(),
        ["/main/linked"]
    );
    assert_eq!(app.preferences.worktree_cleanup_last_run_ms, Some(due));
    completed(
        &mut app,
        request,
        TaskReply::WorktreePruned(WorktreePruneReport {
            project: "/main".into(),
            removed: vec!["/main/linked".into()],
            skipped: Vec::new(),
            automatic: true,
        }),
    );
    let report = app.worktree_prune_report("/main").unwrap();
    assert_eq!(report.skipped[0].0, "/main/private");
    assert!(report.skipped[0].1.contains("ignored"));
}

#[test]
fn weekly_cleanup_reports_protected_paths_without_dispatching_a_prune() {
    let mut app = Workspace::default();
    app.set_weekly_worktree_cleanup(true);
    app.poll_worktree_cleanup(0);
    app.refresh_worktree_lifecycle("/main");
    let (id, _) = find_task(&mut app, |task| {
        matches!(task, Task::WorktreeLifecycle { .. })
    })
    .unwrap();
    completed(
        &mut app,
        id,
        TaskReply::WorktreeLifecycle(snapshot(
            "/main",
            vec![
                lifecycle(
                    "/private",
                    vec![
                        WorktreeLifecycleFlag::Merged,
                        WorktreeLifecycleFlag::Ignored,
                    ],
                ),
                lifecycle("/unknown", vec![WorktreeLifecycleFlag::Unavailable]),
            ],
        )),
    );
    app.poll_worktree_cleanup(WEEK_MS);
    assert!(find_task(&mut app, |task| matches!(task, Task::PruneMerged { .. })).is_none());
    let report = app.worktree_prune_report("/main").unwrap();
    assert!(report.automatic);
    assert!(report.removed.is_empty());
    assert_eq!(report.skipped[0].0, "/private");
    assert!(report.skipped[0].1.contains("ignored"));
    assert_eq!(report.skipped[1].0, "/unknown");
    assert!(report.skipped[1].1.contains("unavailable"));
}

#[test]
fn queued_work_and_checkout_commands_block_pruning_and_new_turns() {
    let mut app = Workspace::default();
    app.managed_worktrees.insert("/linked".into());
    let index = app.new_session(scope("/linked"));
    app.sessions[index].queue.push(QueuedPrompt {
        skills: Vec::new(),
        text: "next".into(),
        options: Default::default(),
        provider_command: false,
    });
    app.refresh_worktree_lifecycle("/linked");
    let (_, task) = find_task(&mut app, |task| {
        matches!(task, Task::WorktreeLifecycle { .. })
    })
    .expect("lifecycle refresh");
    let Task::WorktreeLifecycle { activity, .. } = task else {
        unreachable!()
    };
    assert!(activity
        .get("/linked")
        .is_some_and(|activity| activity.queued));

    let target = lifecycle("/linked", vec![WorktreeLifecycleFlag::Merged]);
    app.prune_merged_worktrees("/main", vec![target]);
    let (_, task) =
        find_task(&mut app, |task| matches!(task, Task::PruneMerged { .. })).expect("prune task");
    let Task::PruneMerged {
        guard: Some(guard), ..
    } = task
    else {
        panic!("reservation")
    };
    assert!(guard.busy("/linked"));
    assert!(app
        .run_checkout_command("/linked".into(), "make check".into())
        .is_none());
    assert!(app.services.checkouts["/linked"]
        .error
        .as_deref()
        .is_some_and(|error| error.contains("cleaned up")));
}

#[test]
fn running_checkout_commands_are_reported_as_active_activity() {
    let mut app = Workspace::default();
    app.managed_worktrees.insert("/linked".into());
    app.new_session(scope("/linked"));
    assert!(app
        .run_checkout_command("/linked".into(), "make check".into())
        .is_some());
    assert!(app
        .run_checkout_command("/linked/subproject".into(), "make build".into())
        .is_some());
    app.refresh_worktree_lifecycle("/linked");
    let (_, task) = find_task(&mut app, |task| {
        matches!(task, Task::WorktreeLifecycle { .. })
    })
    .expect("lifecycle refresh");
    let Task::WorktreeLifecycle { activity, .. } = task else {
        unreachable!()
    };
    assert!(activity
        .get("/linked")
        .is_some_and(|activity| activity.runner));
    assert!(activity
        .get("/linked/subproject")
        .is_some_and(|activity| activity.runner));
}

#[test]
fn prune_report_survives_an_intervening_refresh() {
    let mut app = Workspace::default();
    app.managed_worktrees.insert("/linked".into());
    app.project_roots.insert("/linked".into(), "/main".into());
    let index = app.new_session(scope("/linked"));
    let target = lifecycle("/linked", vec![WorktreeLifecycleFlag::Merged]);
    app.prune_merged_worktrees("/main", vec![target]);
    let (request, _) =
        find_task(&mut app, |task| matches!(task, Task::PruneMerged { .. })).expect("prune task");
    app.refresh_worktree_lifecycle("/main");
    let report = WorktreePruneReport {
        project: "/main".into(),
        removed: vec!["/linked".into()],
        skipped: Vec::new(),
        automatic: false,
    };
    completed(&mut app, request, TaskReply::WorktreePruned(report.clone()));
    assert_eq!(app.worktree_prune_report("/main"), Some(&report));
    assert!(app.sessions[index].archived());
    assert!(
        find_task(&mut app, |task| matches!(
            task,
            Task::WorktreeLifecycle { .. }
        ))
        .is_some(),
        "the post-prune refresh is still scheduled"
    );
}

#[test]
fn weekly_cleanup_starts_before_worktree_listings_are_loaded() {
    let mut app = Workspace::default();
    app.projects.push(ProjectInfo {
        path: "/main".into(),
        name: "Main".into(),
    });
    app.project_roots.insert("/linked".into(), "/main".into());
    app.managed_worktrees.insert("/linked".into());
    app.set_weekly_worktree_cleanup(true);
    let now = 10 * WEEK_MS;
    app.preferences.worktree_cleanup_last_run_ms = Some(now - WEEK_MS - 1);

    let (changed, next) = app.poll_worktree_cleanup(now);
    assert!(changed);
    assert_eq!(next, Some(now));
    let (changed, next) = app.poll_worktree_cleanup(now);
    assert!(changed);
    assert_eq!(next, Some(now + 60_000));
    assert_eq!(
        app.preferences.worktree_cleanup_last_run_ms,
        Some(now - WEEK_MS - 1)
    );
    let (_, task) = find_task(&mut app, |task| {
        matches!(task, Task::WorktreeLifecycle { .. })
    })
    .expect("cleanup refreshes eligibility before the first listing loads");
    let Task::WorktreeLifecycle { managed, .. } = task else {
        unreachable!()
    };
    assert_eq!(
        managed,
        std::collections::BTreeSet::from(["/linked".into()])
    );
}

#[test]
fn worktree_cleanup_settings_are_clamped_and_persisted() {
    let mut app = Workspace::default();
    assert_eq!(app.worktree_idle_days(), DEFAULT_WORKTREE_IDLE_DAYS);
    assert!(!app.weekly_worktree_cleanup());

    app.set_worktree_idle_days(0);
    assert_eq!(app.worktree_idle_days(), MIN_WORKTREE_IDLE_DAYS);
    app.set_worktree_idle_days(10_000);
    assert_eq!(app.worktree_idle_days(), MAX_WORKTREE_IDLE_DAYS);
    app.set_worktree_idle_days(14);
    app.set_weekly_worktree_cleanup(true);
    app.preferences.worktree_cleanup_last_run_ms = Some(123);

    let json = serde_json::to_string(&app.snapshot()).expect("serialize snapshot");
    let restored: crate::application::Snapshot =
        serde_json::from_str(&json).expect("deserialize snapshot");
    assert_eq!(restored.preferences.worktree_idle_days, 14);
    assert!(restored.preferences.weekly_worktree_cleanup);
    assert_eq!(restored.preferences.worktree_cleanup_last_run_ms, Some(123));
}

#[test]
fn side_question_is_blocked_while_worktree_prune_is_reserved() {
    let mut app = Workspace::default();
    app.projects.push(ProjectInfo {
        path: "/main".into(),
        name: "Main".into(),
    });
    app.project_roots.insert("/linked".into(), "/main".into());
    app.managed_worktrees.insert("/linked".into());
    let index = app.new_session(scope("/linked"));
    app.sessions[index].remote_id = Some("sess-1".into());
    app.commands();

    app.prune_merged_worktrees(
        "/main",
        vec![lifecycle("/linked", vec![WorktreeLifecycleFlag::Merged])],
    );
    assert!(
        !app.ask(index, "Explain this diff".into()),
        "side question must be blocked while /linked is reserved for pruning"
    );
    assert!(!app.sessions[index].generating_side_answer());
    assert!(app.sessions[index]
        .error
        .as_deref()
        .is_some_and(|e| e.contains("being cleaned up")));
}

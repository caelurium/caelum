//! Opt-in UI-thread profiles. See docs/performance/frame-update.md.
use super::*;
use caelum_core::{
    application::{MonitorKind, Task},
    checkpoints::TurnCheckpoint,
};
use caelum_protocol::{GitWorktree, GitWorktrees, ProjectInfo};
use rune::{Env, Runtime};
use std::time::{Duration, UNIX_EPOCH};

#[test]
#[ignore = "opt-in deadline queue growth probe"]
fn deadline_growth_profile() {
    for (label, weekly, jitter) in [
        ("false", false, false),
        ("true", true, false),
        ("jitter", false, true),
        ("cleanup", true, true),
    ] {
        let mut state = Workspace::live(None);
        live_mut(&mut state).app.set_weekly_worktree_cleanup(weekly);
        let mut rt = Runtime::new(state, |_, _| rune::col(), (800., 620.), Env::new(true, 1.));
        rt.set_wall_time(UNIX_EPOCH + Duration::from_secs(1_800_000_000));
        rt.poll = Some(|s, _, tx| {
            // Keep the same unrelated short timer in every case to exercise
            // inserts and removals ahead of the long cleanup deadline.
            tx.wake_after(Duration::from_secs(1));
            crate::checkouts::poll_cleanup(live_mut(s), tx.unix_ms() as u64, tx)
        });
        for pass in 0..6 {
            let mut times = vec![];
            for frame in 0..12000 {
                // Exact 120 Hz repeats just three sub-millisecond offsets.
                let dt = 1. / 120.
                    + if jitter {
                        ((frame * 7919 % 997) as f64 - 498.) * 0.000000319
                    } else {
                        0.
                    };
                let start = Instant::now();
                rt.frame(dt);
                times.push(start.elapsed().as_secs_f64() * 1000.);
            }
            eprintln!("weekly {label} {pass} {}", stats(times));
        }
    }
}

fn listing(l: &Live) -> GitWorktrees {
    let root = l.app.projects[0].clone();
    let mut trees = Vec::new();
    for i in 0..=220 {
        let project = if i == 0 {
            root.clone()
        } else {
            ProjectInfo {
                name: format!("task-{i}"),
                path: format!("/worktrees/evaluation/task-{i}"),
            }
        };
        trees.push(GitWorktree {
            path: project.path.clone(),
            project,
            label: None,
            main: i == 0,
            branch: Some(format!("topic/{i}")),
            locked: None,
            prunable: None,
            available: true,
        });
    }
    GitWorktrees {
        project: root,
        storage_directory: "/worktrees/evaluation".into(),
        branches: vec![],
        default_base: "main".into(),
        suggested_branch: None,
        worktrees: trees,
    }
}

fn populated() -> Workspace {
    let mut state = crate::evaluation::workspace();
    let l = live_mut(&mut state);
    l.evaluation = false;
    for i in 6..48 {
        let index = l.app.new_session(Scope {
            project: "/evaluation".into(),
            provider: Provider::OpenCode,
        });
        let s = &mut l.app.sessions[index];
        s.remote_id = Some(format!("ses_{i:024}"));
        s.title = format!("Check worktree {i}");
        s.attachments.push(Attachment::new(
            "main.rs".into(),
            "x".repeat(65536),
            None,
            false,
        ));
    }
    for s in &mut l.app.sessions {
        s.checkpoints = (0..32)
            .map(|i| TurnCheckpoint {
                id: format!("{i:032}"),
                tree_oid: format!("{i:040}"),
                ref_name: format!("refs/caelum/checkpoints/{i:032}"),
                prompt_excerpt: "Review the project changes and the new integration tests".into(),
                created_at: i,
                turn_id: Some(format!("turn-{i}")),
            })
            .collect::<Vec<_>>()
            .into();
    }
    l.app.sessions[0].conversation.set_working(true);
    l.app.select(0);
    l.sync_editors();
    l.poll(&mut Tx::default());
    l.feed.discover(&mut l.app);
    let trees = listing(l);
    l.app.task(Task::Worktrees {
        project: "/evaluation".into(),
        directory: String::new(),
    });
    let (id, _) = l
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| matches!(command, Command::Task(Task::Worktrees { .. })))
        .unwrap();
    let event = Event::Completed(id, Ok(Reply::Task(TaskReply::Worktrees(Some(trees)))));
    let start = Instant::now();
    l.apply_events([event]);
    let applied = Instant::now();
    l.feed.discover(&mut l.app);
    let discovered = Instant::now();
    l.poll(&mut Tx::default());
    let polled = Instant::now();
    let commands = l.app.commands();
    let end = Instant::now();
    eprintln!(
        "bulk apply={:?} discover={:?} poll={:?} commands={:?} count={}",
        applied - start,
        discovered - applied,
        polled - discovered,
        end - polled,
        commands.len()
    );
    assert_eq!(l.app.projects.len(), 221);
    let mut git = Vec::new();
    let mut prs = Vec::new();
    for (id, cmd) in commands {
        match cmd {
            Command::Task(Task::Git { project }) => git.push(Event::Completed(
                id,
                Ok(Reply::Task(TaskReply::Git(
                    caelum_protocol::GitRepositoryStatus {
                        project_path: project,
                        repository_root: None,
                        branch: Some("main".into()),
                        changes: vec![],
                    },
                    vec![],
                ))),
            )),
            Command::Task(Task::Discover { .. }) => prs.push(Event::Completed(
                id,
                Ok(Reply::Task(TaskReply::Discovered(None))),
            )),
            _ => {}
        }
    }
    assert_eq!((prs.len(), git.len()), (221, 220));
    for (label, events) in [("prs", prs), ("git", git)] {
        let count = events.len();
        let now = Instant::now();
        black_box(l.apply_events(events));
        eprintln!("{label} {count} {:?}", now.elapsed());
    }
    l.app.task(Task::Worktrees {
        project: "/evaluation".into(),
        directory: String::new(),
    });
    let (id, _) = l
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| matches!(command, Command::Task(Task::Worktrees { .. })))
        .unwrap();
    let event = Event::Completed(id, Ok(Reply::Task(TaskReply::Worktrees(Some(listing(l))))));
    let now = Instant::now();
    l.apply_events([event]);
    eprintln!("reapply {:?}", now.elapsed());
    for p in &l.app.projects {
        l.app.services.checkouts.entry(p.path.clone()).or_default();
        l.app.preferences.files.entry(p.path.clone()).or_default();
    }
    l.app
        .enable_store("/evaluation/unused-profile-state.json".into());
    for (id, command) in l.app.commands() {
        if matches!(command, Command::Load(_)) {
            l.app.apply(Event::Completed(id, Ok(Reply::Snapshot(None))));
        }
    }
    settle_store(l);
    state
}

fn stats(mut values: Vec<f64>) -> serde_json::Value {
    if values.is_empty() {
        return serde_json::Value::Null;
    }
    values.sort_by(f64::total_cmp);
    let n = values.len();
    json!({
        "n": n, "mean": values.iter().sum::<f64>() / n as f64,
        "p50": values[n/2], "p95": values[n*95/100], "p99": values[n*99/100],
        "max": values[n-1], "over": values.iter().filter(|v| **v > 1000./120.).count()
    })
}

fn measure(label: &str, mut action: impl FnMut()) {
    let mut times = vec![];
    for _ in 0..120 {
        let start = Instant::now();
        action();
        times.push(start.elapsed().as_secs_f64() * 1000.);
    }
    eprintln!("{label} {}", stats(times));
}

#[test]
#[ignore = "opt-in 120 Hz populated workspace profile; run alone"]
fn populated_frame_profile() {
    let mut state = populated();
    let l = live_mut(&mut state);
    for _ in 0..10 {
        l.poll(&mut Tx::default());
        settle_store(l);
    }
    measure("live", || {
        black_box(l.poll(&mut Tx::default()));
    });
    measure("feed", || {
        black_box(
            l.feed
                .poll(&mut l.app, &l.panels, &mut Tx::default(), true, Some(0)),
        );
    });
    measure("saved", || {
        assert!(black_box(l.app.commands()).is_empty());
    });
    measure("changed", || {
        l.app.sessions[0].reading += 1.;
        settle_store(l);
    });
    let snapshot = l.app.snapshot();
    measure("checkpoints", || {
        for (a, b) in l.app.sessions.iter().zip(&snapshot.sessions) {
            assert_eq!(black_box(&a.checkpoints), black_box(&b.checkpoints));
        }
    });
    measure("attachments", || {
        for (a, b) in l.app.sessions.iter().zip(&snapshot.sessions) {
            assert_eq!(black_box(&a.attachments), black_box(&b.attachments));
        }
    });
    drop(snapshot);
    measure("pr", || {
        l.app.refresh_feed_pull_requests(Some("/evaluation"));
    });
    measure("sidebar", || {
        black_box(l.app.sidebar_sessions(None, "", false));
    });
    let mut burst = vec![];
    for _ in 0..60 {
        let events: Vec<_> = (0..60)
            .map(|i| {
                Event::Codex(caelum_protocol::CodexEvent {
                    project_path: "/evaluation".into(),
                    method: "item/agentMessage/delta".into(),
                    params: json!({
                        "threadId": format!("thread-{}", 1+i%5),
                        "itemId": "active-answer", "delta": "text "
                    }),
                    request_id: None,
                })
            })
            .collect();
        let now = Instant::now();
        black_box(l.apply_events(events));
        burst.push(now.elapsed().as_secs_f64() * 1000.);
    }
    eprintln!("burst {}", stats(burst));
    let k = crate::theme::kit(true);
    let l = live(&state);
    let trees: Vec<_> = l
        .app
        .services
        .worktrees("/evaluation")
        .unwrap()
        .worktrees
        .iter()
        .skip(1)
        .collect();
    measure("managed", || {
        for tree in &trees {
            black_box(
                l.app
                    .managed_worktrees("/evaluation")
                    .any(|t| t.path == tree.path),
            );
        }
    });
    measure("available", || {
        for tree in &trees {
            black_box(l.app.checkout_available(&tree.project.path));
        }
    });
    measure("section", || {
        black_box(crate::checkouts::section(
            &state,
            &k,
            "/evaluation",
            &trees,
            &mut vec![],
            false,
        ));
    });
    let app = crate::spec();
    let mut rt = Runtime::new(state, app.view, (1280., 1000.), Env::new(true, 2.));
    rt.poll = Some(|s, now, tx| {
        let changed = crate::state::poll(s, now, tx);
        let l = live_mut(s);
        l.feed.discover(&mut l.app);
        settle_store(l);
        changed
    });
    for label in ["spinner", "monitor", "home", "overview", "worktrees"] {
        match label {
            "monitor" => {
                rt.update(|s, tx| crate::monitor::toggle(s, Some(MonitorKind::Performance), tx))
            }
            "home" => rt.update(|s, _| crate::home::open(s)),
            "overview" => rt.update(crate::overview::open),
            "worktrees" => {
                rt.update(|s, _| live_mut(s).overview.tab = crate::overview::Tab::Worktrees)
            }
            _ => {}
        }
        for _ in 0..72 {
            rt.frame(1. / 120.);
        }
        let start = (rt.stats.commits, rt.stats.rebuilds);
        let mut frames = vec![];
        let mut commits = vec![];
        let mut shaped = 0;
        for i in 0..600 {
            let previous = rt.stats.commits;
            let now = Instant::now();
            if i % 60 == 0 {
                rt.update(|_, _| ());
            }
            rt.frame(1. / 120.);
            let elapsed = now.elapsed().as_secs_f64() * 1000.;
            if rt.stats.commits != previous {
                commits.push(elapsed);
            } else {
                shaped += rt.stats.shaped;
            }
            frames.push(elapsed);
        }
        eprintln!(
            "{label} {} nodes {} commits {} rebuilds {shaped} shapes between commits; {} rebuilt {}",
            rt.stats.layout_nodes,
            rt.stats.commits - start.0,
            rt.stats.rebuilds - start.1,
            stats(frames),
            stats(commits)
        );
        let until = rt.clock() + 1.;
        let mut wakes = 0;
        while let Some(at) = rt.wake_deadline().filter(|at| *at <= until) {
            rt.frame((at - rt.clock()).max(1. / 120.));
            wakes += 1;
        }
        eprintln!("{label} wakes {wakes}");
    }
}

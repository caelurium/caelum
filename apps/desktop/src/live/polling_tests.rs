use super::*;
use caelum_core::application::{Attachment, Command, Provider, Reply, Scope};
use serde_json::json;
use std::{hint::black_box, time::Instant};

mod frames;

#[test]
fn switched_parent_restores_and_repaints_the_current_child_row() {
    use caelum_core::application::{Entry, EntryKind, FeedSession};
    let mut state = Workspace::live(None);
    let l = state.live.as_mut().unwrap();
    l.fixture = true;
    l.panels.screen = crate::panels::Screen::Conversation;
    let parent = l.app.new_session(Scope {
        project: "/project".into(),
        provider: Provider::Codex,
    });
    l.app.sessions[parent].remote_id = Some("old".into());
    assert!(l.app.switch_provider(parent, Provider::OpenCode));
    let scope = l.app.sessions[parent].scope.clone();
    let child = l.app.new_background_session(scope);
    l.app.sessions[child].remote_id = Some("ses_child".into());
    l.app.sessions[child].last_activity = Some(1);
    l.sync_editors();
    let mut task = Entry::new("task".into(), EntryKind::Tool, String::new(), true);
    task.name = "subagent".into();
    task.metadata = json!({"sessionID":"ses_child"});
    l.app.sessions[parent].conversation.entries.push(task);
    let row = (parent, "previous-1-task".to_owned());
    l.visible_entries.insert(row.clone());
    l.park_reading(Bookmark {
        prefix: "live",
        owner: FeedSession::Local(parent),
        entry: row.1.clone(),
        inset: 12.,
        settled: false,
    });
    let mut tx = Tx::default();
    l.enter_transcript("live", parent, &mut tx);
    assert!(l.settle_reading(&mut tx));

    let delta = || {
        Event::OpenCode(caelum_protocol::OpenCodeEvent {
            project_path: "/project".into(),
            event_type: "session.text.delta".into(),
            data: json!({"sessionID":"ses_child","assistantMessageID":"answer","delta":" hi","_created":1000}),
            id: None,
            created: Some(1000),
            location: None,
        })
    };
    assert!(l.apply_events([delta()]));
    assert!(!l.apply_events([delta()]));
    l.expanded.insert(row);
    assert!(l.apply_events([delta()]));
}

#[test]
fn cleanup_deadline_survives_motion_and_a_sleep_past_the_due_date() {
    use std::time::{Duration, UNIX_EPOCH};

    let mut state = Workspace::live(None);
    live_mut(&mut state).app.set_weekly_worktree_cleanup(true);
    let mut rt = rune::Runtime::new(
        state,
        |_, _| rune::col(),
        (800., 620.),
        rune::Env::default(),
    );
    rt.set_wall_time(UNIX_EPOCH + Duration::from_secs(1_800_000_000));
    rt.poll = Some(|s, _, tx| crate::checkouts::poll_cleanup(live_mut(s), tx.unix_ms() as u64, tx));
    rt.frame(0.);
    let week = Duration::from_secs(7 * 24 * 60 * 60);
    assert_eq!(rt.next_wake(), Some(week));
    for _ in 0..120 {
        rt.frame(1. / 120.);
    }
    rt.advance_wall_time(week);
    rt.notify_clock_change(rune::ClockChangeKind::SystemClockAdjusted);
    assert_eq!(rt.next_wake(), Some(Duration::ZERO));
    rt.frame(0.);
    assert!(
        live(&rt.state)
            .app
            .preferences
            .worktree_cleanup_last_run_ms
            .is_some()
    );
    assert_eq!(rt.next_wake(), Some(week));
}

#[test]
fn auto_resume_wake_tracks_visibility_and_cancellation() {
    use caelum_core::application::{AutoResumeReason, QueueState, QueuedPrompt, WaitingResume};
    use std::time::{Duration, UNIX_EPOCH};

    let base_ms = 1_800_000_000_000_u64;
    let deadline = base_ms + 10_500;
    let mut state = Workspace::live(None);
    {
        let l = live_mut(&mut state);
        let index = l.app.new_session(Scope {
            project: "/evaluation".into(),
            provider: Provider::Codex,
        });
        let session = &mut l.app.sessions[index];
        session.remote_id = Some("thread-auto-resume".into());
        session.queue.push(QueuedPrompt {
            skills: Vec::new(),
            provider_command: false,
            text: "Continue after rate limit".into(),
            options: Default::default(),
        });
        session.queue_state = QueueState::Waiting(WaitingResume {
            attempt: 1,
            reason: AutoResumeReason::RateLimited {
                reset_at_ms: Some(deadline),
            },
            resume_at_ms: deadline,
            retries: 0,
            detail: "HTTP 429 Too Many Requests".into(),
        });
        l.app.select(index);
        l.sync_editors();
    }
    let mut rt = rune::Runtime::new(
        state,
        |_, _| rune::col(),
        (800., 620.),
        rune::Env::default(),
    );
    rt.set_wall_time(UNIX_EPOCH + Duration::from_millis(base_ms));
    rt.poll =
        Some(|s, _, tx| crate::panels::poll_auto_resume(live_mut(s), tx.unix_ms() as u64, tx));
    rt.frame(0.);
    assert_eq!(rt.next_wake(), Some(Duration::from_secs(1)));
    for _ in 0..64 {
        rt.frame(1. / 64.);
    }
    assert_eq!(rt.next_wake(), Some(Duration::from_secs(1)));
    live_mut(&mut rt.state).panels.screen = crate::panels::Screen::Overview;
    rt.frame(0.);
    assert_eq!(rt.next_wake(), Some(Duration::from_millis(9_500)));
    assert!(live_mut(&mut rt.state).app.cancel_auto_resume(0));
    rt.frame(0.);
    assert_eq!(rt.next_wake(), None);
}

fn settle_store(live: &mut Live) {
    for (id, command) in live.app.commands() {
        if matches!(command, Command::Save(..)) {
            live.app.apply(Event::Completed(id, Ok(Reply::Done)));
        }
    }
}

/// UI-thread polling only: no renderer, providers, workers or filesystem writes.
#[test]
#[ignore = "opt-in release CPU profile; run alone"]
fn idle_polling_profile() {
    for (label, tools, populated, streaming) in [
        ("idle", false, false, false),
        ("tools", true, false, false),
        ("background-stream", true, false, true),
        ("populated", true, true, false),
    ] {
        let mut state = crate::evaluation::workspace();
        let l = state.live.as_mut().unwrap();
        l.evaluation = false;
        l.fixture = true;
        if tools {
            let c = &mut l.app.sessions[0].conversation;
            for i in 0..8 {
                let mut entry = caelum_core::application::Entry::new(
                    format!("profile-tool-{i}"),
                    caelum_core::application::EntryKind::Tool,
                    String::new(),
                    true,
                );
                entry.name = if i % 2 == 0 { "apply_patch" } else { "shell" }.into();
                entry.input = if i % 2 == 0 {
                    json!({"path":format!("src/file-{i}.rs"),"patch":format!(
                        "@@ -1,100 +1,100 @@\n{}", "-old();\n+new();\n".repeat(100)
                    )})
                    .to_string()
                } else {
                    json!({"command":"cargo test","cwd":"/evaluation"}).to_string()
                };
                entry.output = "test output row\n".repeat(4096);
                l.visible_entries.insert((0, entry.id.clone()));
                c.entries.push(entry);
            }
        }
        if populated {
            for _ in l.app.sessions.len()..120 {
                l.app.new_session(Scope {
                    project: "/evaluation".into(),
                    provider: Provider::Codex,
                });
            }
            for session in &mut l.app.sessions {
                session.draft = "draft context\n".repeat(512);
                session.attachments.push(Attachment::new(
                    "src/context.rs".into(),
                    "context\n".repeat(8192),
                    None,
                    false,
                ));
            }
        }
        l.app.select(0);
        l.sync_editors();
        l.app
            .enable_store("/evaluation/unused-profile-state.json".into());
        for (id, command) in l.app.commands() {
            if matches!(command, Command::Load(_)) {
                l.app.apply(Event::Completed(id, Ok(Reply::Snapshot(None))));
            }
        }
        for _ in 0..20 {
            l.poll(&mut Tx::default());
            settle_store(l);
        }
        let mut polls = Vec::new();
        let mut persistence = Vec::new();
        for _ in 0..360 {
            if streaming {
                for session in &mut l.app.sessions[1..6] {
                    session
                        .conversation
                        .entries
                        .last_mut()
                        .unwrap()
                        .text
                        .push_str(" delta");
                }
            }
            let start = Instant::now();
            black_box(l.poll(&mut Tx::default()));
            polls.push(start.elapsed().as_secs_f64() * 1_000.0);
            let start = Instant::now();
            let commands = black_box(l.app.commands());
            persistence.push(start.elapsed().as_secs_f64() * 1_000.0);
            assert!(commands.is_empty());
        }
        let stats = |mut samples: Vec<f64>| {
            samples.sort_by(f64::total_cmp);
            json!({"p50_ms":samples[180],"p95_ms":samples[342],"max_ms":samples[359]})
        };
        eprintln!(
            "{}",
            json!({"workload":label,"poll":stats(polls),"persistence":stats(persistence)})
        );
    }
}

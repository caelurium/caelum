use super::{Feed, Recency, State, age};
use crate::panels::{Panels, Screen};
use caelum_core::application::{
    Command, Event, FeedSession, Provider, Reply, Scope, SessionScope, Task, TaskReply, Workspace,
};

#[test]
fn relative_time_has_exact_deadlines_and_handles_unknown_or_future_timestamps() {
    assert_eq!(age(None, 1000), (String::new(), None));
    assert_eq!(age(Some(1000), 500), ("now".into(), Some(61_000)));
    assert_eq!(age(Some(1000), 61_000), ("1m".into(), Some(121_000)));
    assert_eq!(age(Some(1000), 3_601_000), ("1h".into(), Some(7_201_000)));
    assert_eq!(
        age(Some(1000), 86_401_000),
        ("1d".into(), Some(172_801_000))
    );
}

#[test]
fn feed_discovers_all_open_scopes_once_and_forgets_closed_projects() {
    let mut app = Workspace::default();
    let mut state = State::default();
    for path in ["/first", "/second"] {
        app.projects.push(caelum_protocol::ProjectInfo {
            path: path.into(),
            name: path.into(),
        });
    }
    state.discover(&mut app);
    let commands = app.commands();
    assert_eq!(
        commands
            .iter()
            .filter(|(_, c)| matches!(c, Command::List(_)))
            .count(),
        6
    );
    assert_eq!(
        commands
            .iter()
            .filter(|(_, c)| matches!(c, Command::ListArchived(_)))
            .count(),
        6
    );
    for (request, _) in commands {
        app.apply(Event::Completed(request, Ok(Reply::Sessions(vec![]))));
    }
    state.discover(&mut app);
    assert!(app.commands().is_empty());
    app.projects.reverse();
    state.discover(&mut app);
    assert!(
        app.commands().is_empty(),
        "reordering cannot restart discovery"
    );
    app.close_project("/second");
    add_project(&mut app, "/replacement");
    state.discover(&mut app);
    assert_eq!(state.discovered, ["/first", "/replacement"]);
    assert_eq!(
        app.commands()
            .iter()
            .filter(|(_, c)| matches!(c, Command::List(_)))
            .count(),
        3
    );
}

#[test]
fn recency_polling_changes_only_visible_labels_and_hidden_feeds_stop_scheduling() {
    let mut app = Workspace::default();
    app.projects.push(caelum_protocol::ProjectInfo {
        path: "/first".into(),
        name: "First".into(),
    });
    let index = app.new_session(Scope {
        project: "/first".into(),
        provider: Provider::Codex,
    });
    let mut state = State::default();
    let mut tx = rune::Tx::default();
    let panels = Panels::default();
    state.poll(&mut app, &panels, &mut tx, false, None);
    let now = caelum_core::application::presentation::now();
    app.sessions[index].last_activity = Some(now - 90_000);
    state.set_display_clock(now - 60_000);
    state
        .visible
        .update(None, vec![FeedSession::Local(index)], true);
    assert!(state.poll(&mut app, &panels, &mut tx, true, None));
    assert!(!state.poll(&mut app, &panels, &mut tx, true, None));
    assert!(matches!(
        state.recency,
        Recency::Showing {
            wake_at: Some(_),
            ..
        }
    ));
    state.hidden();
    assert!(!state.poll(&mut app, &panels, &mut tx, true, None));
    assert!(matches!(
        state.recency,
        Recency::Showing { wake_at: None, .. }
    ));
}

#[test]
fn project_clocks_follow_the_visible_sections_as_the_feed_scrolls_and_folds() {
    use crate::tests::{advance, click, design_runtime, reveal};
    let mut rt = design_runtime("session-feed-many", (800., 620.));
    let visible = |rt: &rune::Runtime<crate::Workspace>, index| {
        super::live(&rt.state)
            .feed
            .visible
            .rows()
            .any(|row| *row == FeedSession::Local(index))
    };
    assert!(visible(&rt, 3));
    assert!(!visible(&rt, 0));
    reveal(&mut rt, "live-session-0");
    advance(&mut rt, 0.4);
    assert!(visible(&rt, 0));
    assert!(!visible(&rt, 3));
    click(&mut rt, "thread-group-project-/projects/caelum");
    assert!(!visible(&rt, 0));
}

#[test]
fn pull_requests_refresh_on_scope_and_navigation_changes_but_not_search_or_idle_frames() {
    let mut app = Workspace::default();
    for path in ["/first", "/second"] {
        add_project(&mut app, path);
        app.new_session(Scope {
            project: path.into(),
            provider: Provider::Codex,
        });
    }
    app.select(0);
    let mut state = State::default();
    let mut tx = rune::Tx::default();
    let mut panels = Panels::default();
    state.poll(&mut app, &panels, &mut tx, false, None);
    assert_eq!(finish_refreshes(&mut app), ["/first", "/second"]);
    for (query, archived) in [("", false), ("search", false), ("", true)] {
        panels.sessions.replace_text(query);
        panels.archived = archived;
        state.poll(&mut app, &panels, &mut tx, false, None);
        assert!(app.commands().is_empty());
    }
    app.preferences.session_scope = SessionScope::CurrentProject;
    state.poll(&mut app, &panels, &mut tx, false, None);
    assert_eq!(finish_refreshes(&mut app), ["/first"]);
    app.select(1);
    state.poll(&mut app, &panels, &mut tx, false, None);
    assert_eq!(finish_refreshes(&mut app), ["/second"]);
    app.preferences.session_scope = SessionScope::AllProjects;
    state.poll(&mut app, &panels, &mut tx, false, None);
    assert_eq!(finish_refreshes(&mut app), ["/first", "/second"]);
    app.select(0);
    state.poll(&mut app, &panels, &mut tx, false, None);
    assert_eq!(finish_refreshes(&mut app), ["/first"]);
    app.close_project("/second");
    state.poll(&mut app, &panels, &mut tx, false, None);
    assert!(app.commands().is_empty());
}

#[test]
fn editing_and_clearing_a_sidebar_search_only_filters_local_results() {
    use crate::tests::{click, design_runtime, fill};
    let mut rt = design_runtime("session-feed", (800., 620.));
    let app = &mut super::live_mut(&mut rt.state).app;
    for (request, command) in app.commands() {
        if let Command::Task(Task::Git { project }) = command {
            let status = app.services.checkouts[&project].git.clone().unwrap();
            app.apply(Event::Completed(
                request,
                Ok(Reply::Task(TaskReply::Git(status, vec![]))),
            ));
        }
    }
    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "focus");
    click(&mut rt, "session-search-close");
    let commands = super::live_mut(&mut rt.state).app.commands();
    assert!(
        !commands
            .iter()
            .any(|(_, cmd)| matches!(cmd, Command::Task(Task::Git { .. } | Task::Discover { .. })))
    );
}

#[test]
fn pull_requests_refresh_when_projects_restore_after_initial_poll() {
    let mut app = Workspace::default();
    let mut state = State::default();
    let mut tx = rune::Tx::default();
    let panels = Panels::default();

    // First poll happens before snapshot restore populates app.projects.
    state.poll(&mut app, &panels, &mut tx, false, None);
    assert!(app.commands().is_empty());

    for path in ["/first", "/second"] {
        add_project(&mut app, path);
    }
    state.poll(&mut app, &panels, &mut tx, false, None);
    assert_eq!(finish_refreshes(&mut app), ["/first", "/second"]);

    // Adding two linked checkouts refreshes their whole group, not unrelated roots.
    for path in ["/linked-a", "/linked-b"] {
        add_project(&mut app, path);
        app.project_roots.insert(path.into(), "/first".into());
    }
    state.poll(&mut app, &panels, &mut tx, false, None);
    assert_eq!(
        finish_refreshes(&mut app),
        ["/first", "/linked-a", "/linked-b"]
    );

    // Subsequent idle polls do not re-trigger refreshes.
    app.projects.reverse();
    state.poll(&mut app, &panels, &mut tx, false, None);
    assert!(app.commands().is_empty());
}

#[test]
fn polling_tracks_the_home_destination_independently_of_the_active_project() {
    let mut app = Workspace::default();
    for path in ["/active", "/destination"] {
        add_project(&mut app, path);
        app.new_session(Scope {
            project: path.into(),
            provider: Provider::Codex,
        });
    }
    let general = app.new_session(Scope {
        project: "/scratch/chat".into(),
        provider: Provider::Codex,
    });
    app.sessions[general].unbound = true;
    app.select(0);
    app.leave_conversation();
    app.preferences.session_scope = SessionScope::CurrentProject;
    let mut panels = Panels::default();
    let mut state = State::default();
    let mut tx = rune::Tx::default();

    for (screen, destination, expected_row, expected_projects) in [
        (Screen::Conversation, None, 0, vec!["/active"]),
        (Screen::Home, None, 0, vec![]),
        (Screen::Home, Some("/destination"), 1, vec!["/destination"]),
        (
            Screen::Conversation,
            Some("/destination"),
            0,
            vec!["/active"],
        ),
    ] {
        panels.screen = screen;
        app.home.draft.project = destination.map(str::to_owned);
        if screen != Screen::Home || destination.is_some() {
            state.visible.update(
                None,
                (0..app.sessions.len()).map(FeedSession::Local).collect(),
                true,
            );
        }
        state.poll(&mut app, &panels, &mut tx, false, None);
        assert!(state.visible.rows().eq([&FeedSession::Local(expected_row)]));
        assert_eq!(finish_refreshes(&mut app), expected_projects);
        state.poll(&mut app, &panels, &mut tx, false, None);
        assert!(app.commands().is_empty());
    }
}

#[test]
fn relocation_restore_separates_the_project_thread_from_remaining_chats() {
    let mut app = Workspace::default();
    app.preferences.session_scope = SessionScope::CurrentProject;
    add_project(&mut app, "/repo");
    app.project_roots.insert("/tree".into(), "/repo".into());
    let scratch = app.new_general_session(Provider::OpenCode);
    app.sessions[scratch].remote_id = Some("ses_chat".into());
    let moved = app.new_session(Scope {
        project: "/tree".into(),
        provider: Provider::OpenCode,
    });
    app.sessions[moved].remote_id = Some("ses_moved".into());
    app.sessions[moved].unbound = true;

    let mut restored = Workspace::default();
    restored.enable_store("unused-sidebar-test.json".into());
    let load = restored.commands().pop().unwrap().0;
    restored.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(app.snapshot())))),
    ));
    let feed = Feed::for_screen(&restored, Screen::Conversation, restored.selected);
    assert!(feed.includes_project(&restored, "/repo"));
    assert_eq!(feed.rows(&restored, "", false), [FeedSession::Local(moved)]);
    restored.select(scratch);
    let feed = Feed::for_screen(&restored, Screen::Conversation, restored.selected);
    assert!(feed == Feed::General);
    assert_eq!(
        feed.rows(&restored, "", false),
        [FeedSession::Local(scratch)]
    );
}

#[test]
fn current_project_refresh_on_home_discovers_and_reloads_only_the_destination_group() {
    let mut app = Workspace::default();
    app.preferences.session_scope = SessionScope::CurrentProject;
    for path in ["/destination", "/linked", "/other"] {
        add_project(&mut app, path);
        let index = app.new_session(Scope {
            project: path.into(),
            provider: Provider::Codex,
        });
        app.sessions[index].remote_id = Some(path.into());
    }
    app.project_roots
        .insert("/linked".into(), "/destination".into());
    app.leave_conversation();
    assert_eq!(app.active_project.as_deref(), Some("/other"));
    app.home.draft.project = Some("/linked".into());
    Feed::for_screen(&app, Screen::Home, None).refresh(&mut app, false);
    let commands = app.commands();
    let mut resumed = Vec::new();
    let mut discovered = Vec::new();
    let mut worktrees = Vec::new();
    for (_, command) in commands {
        match command {
            Command::Resume(key) => resumed.push(key.scope.project),
            Command::List(scope) if scope.provider == Provider::Codex => {
                discovered.push(scope.project)
            }
            Command::Task(Task::Git { project } | Task::Discover { project, .. }) => {
                assert_ne!(project, "/other");
            }
            Command::Task(Task::Worktrees { project, .. }) => worktrees.push(project),
            _ => {}
        }
    }
    resumed.sort();
    discovered.sort();
    assert_eq!(resumed, ["/destination", "/linked"]);
    assert_eq!(discovered, resumed);
    assert_eq!(worktrees, ["/linked"]);
    assert!(app.selected.is_none());
}

fn add_project(app: &mut Workspace, path: &str) {
    app.projects.push(caelum_protocol::ProjectInfo {
        path: path.into(),
        name: path.into(),
    });
    app.services.checkouts.entry(path.into()).or_default().git =
        Some(caelum_protocol::GitRepositoryStatus {
            project_path: path.into(),
            repository_root: Some(path.into()),
            branch: Some("feature".into()),
            changes: vec![],
        });
}

fn finish_refreshes(app: &mut Workspace) -> Vec<String> {
    let mut projects = Vec::new();
    for (request, command) in app.commands() {
        let reply = match command {
            Command::Task(Task::Git { project }) => {
                projects.push(project.clone());
                TaskReply::Git(
                    app.services.checkouts[&project].git.clone().unwrap(),
                    vec![],
                )
            }
            Command::Task(Task::Discover { .. }) => TaskReply::Discovered(None),
            _ => panic!("unexpected refresh command"),
        };
        app.apply(Event::Completed(request, Ok(Reply::Task(reply))));
    }
    projects
}

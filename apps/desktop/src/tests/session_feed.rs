mod children;
mod details;
mod reorder;
mod search;

use super::*;
use caelum_core::application::SessionScope;

fn find_row_text(rt: &Runtime<Workspace>, index: usize, value: &str) -> Option<ElementInfo> {
    let row = element(rt, &format!("live-session-{index}"));
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.path.starts_with(&row.path) && e.text.as_deref() == Some(value))
}

fn row_text(rt: &Runtime<Workspace>, index: usize, value: &str) -> ElementInfo {
    find_row_text(rt, index, value).unwrap_or_else(|| panic!("missing {value} in session {index}"))
}

fn click_row(rt: &mut Runtime<Workspace>, key: &str) {
    let row = element(rt, key);
    let (x, y) = (row.rect[0] + 12.0, row.rect[1] + 10.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    advance(rt, 0.1);
}

fn assert_current_project(rt: &Runtime<Workspace>, name: &str, path: &str) {
    assert_eq!(
        element(rt, "sidebar-project-name").text.as_deref(),
        Some("All projects")
    );
    assert!(element(rt, "open-launcher").label.unwrap().ends_with(name));
    let heading = element(rt, &format!("thread-group-project-{path}"));
    let check = element(rt, "current-project-check");
    assert!(check.path.starts_with(&heading.path) && check.visible[2] > 0.);
    assert!(rt.elements().iter().any(|e| !e.exiting
        && e.key.as_deref() == Some("project-badge")
        && e.path.starts_with(&heading.path)));
}

#[test]
fn project_identity_follows_the_session_even_when_its_group_is_folded_or_searched() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    assert_current_project(&rt, "caelum", "/projects/caelum");
    let rune = "thread-group-project-/projects/rune";
    let heading = element(&rt, rune);
    let session = element(&rt, "live-session-3");
    assert!(session.rect[0] >= heading.rect[0] + 16.);
    click_row(&mut rt, "live-session-3");
    advance(&mut rt, 0.4);
    assert_current_project(&rt, "rune", "/projects/rune");
    click(&mut rt, rune);
    assert!(rt.find("live-session-3").is_none());
    assert_current_project(&rt, "rune", "/projects/rune");

    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "focus");
    assert!(rt.find(rune).is_none());
    let result = element(&rt, "live-session-3");
    assert!(rt.elements().iter().any(|e| {
        e.path.starts_with(&result.path) && e.text.as_deref() == Some("rune") && e.visible[2] > 0.
    }));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert_current_project(&rt, "rune", "/projects/rune");
    assert!(element(&rt, "live-session-3").item_selected);

    rt.update(|s, _| {
        crate::live::live_mut(s).app.toggle_pin(3);
    });
    advance(&mut rt, 0.3);
    let pinned = element(&rt, "live-session-3");
    assert!(pinned.item_selected);
    assert!(rt.elements().iter().any(|e| {
        e.path.starts_with(&pinned.path) && e.text.as_deref() == Some("rune") && e.visible[2] > 0.
    }));
}

#[test]
fn long_project_names_leave_room_for_the_sidebar_actions_at_minimum_width() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    let name = "caelum-integration-tools-for-desktop";
    rt.update(|s, _| {
        s.sidebar.set_width(200.);
        let app = &mut crate::live::live_mut(s).app;
        app.projects
            .iter_mut()
            .find(|p| p.path == "/projects/caelum")
            .unwrap()
            .name = name.into();
    });
    advance(&mut rt, 0.4);
    let bar = element(&rt, "thread-actions").rect;
    assert!(element(&rt, "refresh-sessions").opacity < 0.01);
    assert!(element(&rt, "toggle-archived").opacity < 0.01);
    rt.update(|_, tx| tx.focus("search-sessions", true));
    advance(&mut rt, 0.3);
    let mut x = bar[0];
    for key in [
        "open-launcher",
        "refresh-sessions",
        "toggle-archived",
        "search-sessions",
        "new-session",
    ] {
        let control = element(&rt, key);
        assert!(control.opacity > 0., "{key} hidden on keyboard focus");
        assert!(
            control.rect[0] >= x - 0.5 && control.visible[2] >= 23.,
            "{control:?}"
        );
        x = control.rect[0] + control.rect[2];
    }
    assert!(x <= bar[0] + bar[2] + 0.5, "{x} exceeds {bar:?}");
    let label = element(&rt, "sidebar-project-name");
    let launcher = element(&rt, "open-launcher");
    assert!(
        label.visible[2] >= 40.
            && label.rect[0] + label.rect[2] <= launcher.rect[0] + launcher.rect[2],
        "{label:?}"
    );
    assert!(launcher.label.unwrap().contains(name));
    click(&mut rt, "open-launcher");
    assert!(rt.find("project-picker").is_some());
}

#[test]
fn session_hover_swaps_the_age_for_actions_without_covering_the_title_or_pr() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    reveal(&mut rt, "live-session-1");
    rt.check_live_only(false);
    let (x, y) = rt.find("live-session-1").unwrap();
    let commits = rt.stats.commits;
    rt.pointer_move(x, y);
    advance(&mut rt, 0.1);
    assert_eq!(
        rt.stats.commits, commits,
        "entering the feed only freezes its order"
    );
    rt.pointer_move(700., 500.);
    advance(&mut rt, 0.1);
    assert_eq!(rt.stats.commits, commits, "no activity to reorder on exit");
    rt.pointer_move(x, y);
    advance(&mut rt, 0.9);
    assert!(rt.help_tooltip().unwrap().0.contains("Codex"));

    rt.update(|s, _| s.sidebar.set_width(200.));
    advance(&mut rt, 0.3);
    reveal(&mut rt, "live-session-3");
    let owner = element(&rt, "live-session-3");
    let child = |rt: &Runtime<Workspace>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.path.starts_with(&owner.path) && e.key.as_deref() == Some(key))
            .unwrap()
    };
    let age = |rt: &Runtime<Workspace>| child(rt, "session-age").opacity;
    let title = |rt: &Runtime<Workspace>| {
        rt.elements()
            .into_iter()
            .find(|e| e.path.starts_with(&owner.path) && e.text == owner.label)
            .unwrap()
            .rect
    };
    let initial = title(&rt);
    let pr = element(&rt, "session-pull-request-3").rect;
    assert!(age(&rt) > 0.99);
    assert!(element(&rt, "session-actions-3").opacity < 0.01);

    rt.pointer_move(initial[0] + 8., initial[1] + 8.);
    advance(&mut rt, 1.);
    assert_eq!(title(&rt), initial);
    assert_eq!(element(&rt, "session-pull-request-3").rect, pr);
    let actions = element(&rt, "session-actions-3");
    assert!(actions.opacity > 0.99 && age(&rt) < 0.01);
    assert!(actions.rect[1] >= initial[1] + initial[3]);
    assert!(actions.rect[0] >= pr[0] + pr[2]);
    let (hint, bounds) = rt.help_tooltip().expect("full truncated title");
    assert!(hint.starts_with(owner.label.as_deref().unwrap()));
    assert!(hint.contains("Codex") && hint.contains("fix/editor-focus"));
    assert!(bounds[0] >= initial[0] + initial[2]);

    // Keep the rightmost button reachable even after the scrollbar appears.
    let [x, y, w, h] = child(&rt, "close").rect;
    rt.pointer_move(x + w / 2., y + h / 2.);
    advance(&mut rt, 1.);
    assert_eq!(
        rt.help_tooltip().map(|(text, _)| text),
        Some("Archive session")
    );
    assert!(element(&rt, "session-actions-3").opacity > 0.99);

    click(&mut rt, "session-actions-3");
    rt.pointer_move(0., 0.);
    advance(&mut rt, 0.3);
    assert!(rt.find("session-menu").is_some());
    assert!(element(&rt, "session-actions-3").opacity > 0.99 && age(&rt) < 0.01);
    assert_eq!(crate::live::live(&rt.state).app.selected, Some(0));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, "session-actions-3").focused && age(&rt) < 0.01);
    click(&mut rt, "live-draft-0");
    advance(&mut rt, 0.3);
    assert!(age(&rt) > 0.99 && element(&rt, "session-actions-3").opacity < 0.01);
}

#[test]
fn dragging_between_the_session_and_resize_grip_scrolls_the_list() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    let [left, top, width, height] = element(&rt, "live-session-4").rect;
    let grip = element(&rt, "sidebar-grip").rect;
    let x = (left + width + grip[0]) / 2.;
    let y = top + height / 2.;
    rt.pointer_move(x, y);
    advance(&mut rt, 0.3);
    rt.pointer_down(x, y);
    rt.pointer_move(x, y + 40.);
    rt.pointer_up(x, y + 40.);
    advance(&mut rt, 0.3);
    assert!(element(&rt, "live-session-4").rect[1] < top);
    assert_eq!(element(&rt, "sidebar-grip").rect, grip);
    assert_eq!(crate::live::live(&rt.state).app.selected, Some(0));
}

#[test]
fn session_row_center_does_not_open_the_nested_pull_request_button() {
    let rt = design_runtime("session-feed", (800.0, 620.0));
    let row = element(&rt, "live-session-3");
    let (x, y) = (
        row.rect[0] + row.rect[2] / 2.0,
        row.rect[1] + row.rect[3] / 2.0,
    );
    let hit = rt
        .element_at_with(x, y, rune::Pick::new().interactive(true))
        .expect("interactive row surface");
    assert_eq!(
        hit.key(),
        Some("live-session-3"),
        "row centre landed on {hit:?}"
    );
}

#[test]
fn sidebar_pr_opens_the_review_without_selecting_its_session() {
    let mut rt = design_runtime("session-review-feedback", (800.0, 620.0));
    click(&mut rt, "live-session-1");
    assert!(rt.find("session-pull-request-1").is_none());
    let button = element(&rt, "session-pull-request-0");
    assert!(button.focusable);
    assert_eq!(
        button.label.as_deref(),
        Some("Open pull request #95: Refine session navigation")
    );
    click(&mut rt, "session-pull-request-0");
    let l = crate::live::live(&rt.state);
    assert_eq!(l.app.selected, Some(1));
    assert_eq!(l.panels.screen, crate::panels::Screen::Review);
    assert_eq!(
        l.panels.review,
        Some((
            "/projects/caelum".into(),
            "https://github.com/example/caelum/pull/95".into()
        ))
    );
    assert!(!rt.state.sidebar_visible());
    click(&mut rt, "sidebar-toggle");
    advance(&mut rt, 0.4);
    click_row(&mut rt, "live-session-0");
    assert_eq!(
        crate::live::live(&rt.state).panels.screen,
        crate::panels::Screen::Conversation
    );
    assert_eq!(crate::live::live(&rt.state).app.selected, Some(0));
}

#[test]
fn session_rows_refresh_cached_branch_labels_without_remounting_the_draft() {
    use caelum_core::application::{Command, Event, Provider, Reply, Task, TaskReply};
    use caelum_protocol::{GitRepositoryStatus, SessionDetails};

    let project = "/projects/caelum";
    let mut rt = design_runtime("session-feed", (1280.0, 1000.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        for (index, provider) in Provider::ALL.into_iter().enumerate() {
            l.app.sessions[index].scope.provider = provider;
            l.app.sessions[index].details = Some(SessionDetails {
                branch: Some("main".into()),
                branches: vec!["main".into()],
                branch_is_current: false,
                changes: None,
            });
        }
    });
    fill(&mut rt, "live-draft-0", "Keep this café draft");
    let caret = rt.state.live.as_ref().unwrap().drafts[0].focus;
    for (branch, working) in [
        (Some("feature/agent"), true),
        (Some("feature/manual"), false),
        (None, false),
    ] {
        rt.update(|s, _| {
            let l = s.live.as_mut().unwrap();
            l.app.sessions[0].conversation.set_working(working);
            assert!(l.apply_events([Event::Checkout(project.into())]));
            let request = l
                .app
                .commands()
                .into_iter()
                .find(|(_, command)| matches!(command, Command::Task(Task::Git { project: owner }) if owner == project))
                .unwrap()
                .0;
            assert!(l.apply_events([Event::Completed(
                request,
                Ok(Reply::Task(TaskReply::Git(
                    GitRepositoryStatus {
                        project_path: project.into(),
                        repository_root: Some(project.into()),
                        branch: branch.map(str::to_owned),
                        changes: vec![],
                    },
                    vec![],
                ))),
            )]));
        });
        advance(&mut rt, 0.2);
        for index in 0..2 {
            let row = element(&rt, &format!("live-session-{index}"));
            let description = row.description.unwrap();
            if let Some(branch) = branch {
                assert!(description.contains(&format!(", {branch}, ")));
                assert!(find_row_text(&rt, index, branch).is_some());
            } else {
                assert!(!description.contains("No branch") && !description.contains("main"));
                assert!(find_row_text(&rt, index, "No branch").is_none());
                assert!(row.rect[3] < 40.);
            }
        }
        let l = rt.state.live.as_ref().unwrap();
        assert_eq!(l.app.selected, Some(0));
        assert_eq!(l.drafts[0].text, "Keep this café draft");
        assert_eq!(l.drafts[0].focus, caret);
        assert!(l.drafts[0].focused);
    }
    key(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.1);
    assert_ne!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Keep this café draft"
    );
}

fn shell_event(method: &str, session: &str, id: &str) -> caelum_core::application::Event {
    caelum_core::application::Event::OpenCode(caelum_protocol::OpenCodeEvent {
        project_path: "/projects/caelum".into(),
        event_type: method.into(),
        data: serde_json::json!({
            "sessionID": session,
            "shell": {"id": id, "command": "cargo test", "time": {"started": 1}}
        }),
        id: None,
        created: None,
        location: None,
    })
}

#[test]
fn waiting_sessions_remain_visible_until_their_last_background_command_finishes() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        for (family, dark) in [
            ("caelum", false),
            ("caelum", true),
            ("vercel", false),
            ("vercel", true),
        ] {
            let mut rt = design_runtime("shells", size);
            rt.update(|s, _| {
                let l = s.live.as_mut().unwrap();
                l.app.preferences.theme = if dark { "dark" } else { "light" }.into();
                l.app.preferences.theme_family = family.into();
                l.app.sessions[1].last_activity = Some(l.feed.displayed_at());
                l.apply(shell_event(
                    "session.shell.started",
                    "ses_fixture",
                    "second",
                ));
            });
            advance(&mut rt, 0.3);
            let status = element(&rt, "session-waiting-0");
            assert_eq!(status.text.as_deref(), Some("Waiting on commands"));
            assert_eq!(
                status.label.as_deref(),
                Some("Waiting for background commands")
            );
            assert_eq!(status.role, "status");
            assert!(
                element(&rt, "live-session-0").rect[1] < element(&rt, "live-session-1").rect[1]
            );
            assert!(
                status
                    .rect
                    .iter()
                    .zip(status.visible)
                    .all(|(a, b)| (*a - b).abs() < 1.0)
            );
            assert_eq!(
                element(&rt, "toggle-background-shells").label.as_deref(),
                Some("2 background commands")
            );
            assert!(
                rt.find("session-activity").is_none(),
                "duplicate waiting row"
            );
            click(&mut rt, "toggle-background-shells");
            assert!(rt.find("session-waiting-0").is_some());

            click(&mut rt, "live-session-1");
            fill(&mut rt, "live-draft-1", "Keep this other draft");
            assert!(rt.find("session-waiting-0").is_some());
            assert!(rt.find("session-waiting-1").is_none());
            rt.update(|s, _| {
                s.live.as_mut().unwrap().apply(shell_event(
                    "session.shell.ended",
                    "ses_other",
                    "second",
                ));
            });
            advance(&mut rt, 0.2);
            assert!(rt.find("session-waiting-0").is_some());
            rt.update(|s, _| {
                s.live.as_mut().unwrap().apply(shell_event(
                    "session.shell.ended",
                    "ses_fixture",
                    "shell_fixture",
                ));
            });
            advance(&mut rt, 0.2);
            assert!(rt.find("session-waiting-0").is_some());
            rt.update(|s, _| {
                s.live.as_mut().unwrap().apply(shell_event(
                    "session.shell.ended",
                    "ses_fixture",
                    "second",
                ));
            });
            advance(&mut rt, 0.3);
            assert!(rt.find("session-waiting-0").is_none());
            assert!(
                element(&rt, "live-session-1").rect[1] < element(&rt, "live-session-0").rect[1]
            );
            let l = rt.state.live.as_ref().unwrap();
            assert!(l.app.sessions[0].shells.is_empty());
            assert_eq!(l.app.selected, Some(1));
            assert_eq!(l.drafts[1].text, "Keep this other draft");
            assert!(
                !element(&rt, "live-session-0")
                    .description
                    .unwrap()
                    .contains("Waiting for background commands")
            );
        }
    }
}

#[test]
fn background_wait_status_yields_to_foreground_work_input_and_lifecycle_changes() {
    use caelum_core::application::{Command, EntryKind, Event, Reply};

    for state in [
        "responding",
        "submitting",
        "retrying",
        "input",
        "stopping",
        "disconnected",
        "archiving",
        "deleting",
    ] {
        let mut rt = design_runtime("shells", (800.0, 620.0));
        rt.update(|s, _| {
            s.live.as_mut().unwrap().app.sessions[0]
                .conversation
                .set_working(true)
        });
        advance(&mut rt, 0.2);
        assert!(rt.find("session-waiting-0").is_some());
        rt.update(|s, _| {
            let l = s.live.as_mut().unwrap();
            let session = &mut l.app.sessions[0];
            match state {
                "responding" => {
                    let entry = session
                        .conversation
                        .entries
                        .iter_mut()
                        .rev()
                        .find(|entry| entry.kind() == EntryKind::Assistant)
                        .unwrap();
                    *entry = caelum_core::application::Entry::new(
                        entry.id.clone(),
                        EntryKind::Assistant,
                        entry.text.clone(),
                        false,
                    );
                }
                "submitting" => {
                    session.conversation.set_working(false);
                    assert!(l.app.send(0, "Start turn".into()));
                }
                "retrying" => session.conversation.set_retrying(true),
                "input" => l.app.approvals.push(caelum_protocol::ApprovalPrompt {
                    attempt: "fixture".into(),
                    repeatable: None,
                    provider: "opencode".into(),
                    project_path: session.scope.project.clone(),
                    session_id: session.remote_id.clone(),
                    request_id: "permission".into(),
                    summary: "Run checks?".into(),
                    description: "cargo test".into(),
                }),
                "stopping" => l.app.cancel(0),
                "disconnected" => session.disconnected = true,
                "archiving" => {
                    session.conversation.set_working(false);
                    l.app.archive(0, true);
                    assert!(l.app.sessions[0].archiving());
                }
                "deleting" => {
                    session.conversation.set_working(false);
                    l.app.archive(0, true);
                    let request = l
                        .app
                        .commands()
                        .into_iter()
                        .find(|(_, command)| matches!(command, Command::Archive(..)))
                        .unwrap()
                        .0;
                    l.app.apply(Event::Completed(request, Ok(Reply::Done)));
                    assert!(l.app.delete_archived_session(0));
                }
                _ => unreachable!(),
            }
        });
        advance(&mut rt, 0.3);
        assert!(rt.find("session-waiting-0").is_none(), "{state}");
    }
}

#[test]
fn feed_filters_and_scope_keep_session_identity_drafts_and_saved_preferences() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("session-feed", size);
        fill(&mut rt, "live-draft-0", "Keep café draft");
        reveal(&mut rt, "live-session-3");
        click_row(&mut rt, "live-session-3");
        assert_eq!(
            rt.state
                .live
                .as_ref()
                .unwrap()
                .app
                .active_project
                .as_deref(),
            Some("/projects/rune")
        );
        assert_eq!(
            rt.state.live.as_ref().unwrap().drafts[0].text,
            "Keep café draft"
        );
        assert!(rt.find("session-project-filter-trigger").is_none());
        assert!(rt.find("live-session-0").is_some());
        assert!(rt.find("live-session-3").is_some());
        assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(3));
        assert_eq!(
            rt.state
                .live
                .as_ref()
                .unwrap()
                .app
                .preferences
                .session_scope,
            SessionScope::AllProjects
        );
        click(&mut rt, "search-sessions");
        fill(&mut rt, "session-search", "no result");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("No matching sessions"))
        );
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        assert!(rt.find("live-session-0").is_some());
        choose_workspace_action(&mut rt, "Settings…");
        rt.update(|_, tx| tx.scroll_into_view("session-scope-current"));
        advance(&mut rt, 0.4);
        click(&mut rt, "session-scope-current");
        let snapshot = rt.state.live.as_ref().unwrap().app.snapshot();
        assert_eq!(
            snapshot.preferences.session_scope,
            SessionScope::CurrentProject
        );
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        assert!(rt.find("live-session-3").is_some());
        assert!(rt.find("live-session-0").is_none());
        assert_eq!(
            element(&rt, "sidebar-project-name").text.as_deref(),
            Some("rune")
        );
        assert!(rt.find("thread-group-project-/projects/rune").is_none());
        assert!(find_row_text(&rt, 3, "rune").is_none());
        assert!(!row_text(&rt, 3, "fix/editor-focus").text_cut);
        click(&mut rt, "search-sessions");
        fill(&mut rt, "session-search", "focus");
        assert!(!row_text(&rt, 3, "rune").text_cut);
    }
}

fn mounted_sessions(rt: &Runtime<Workspace>) -> usize {
    rt.elements()
        .iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.key.as_deref())
        .filter(|key| key.starts_with("live-session-"))
        .count()
}

#[test]
fn searching_thousands_of_sessions_keeps_a_small_window_of_results() {
    let mut rt = design_runtime("session-feed-many", (800., 620.));
    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "Historical");
    advance(&mut rt, 0.4);
    let mounted = mounted_sessions(&rt);
    assert!(
        (1..20).contains(&mounted),
        "mounted {mounted} search results"
    );
}

#[test]
fn thousands_of_sessions_mount_only_a_window_and_keyboard_reaches_later_rows() {
    let mut rt = design_runtime("session-feed-many", (800.0, 620.0));
    // Exercise several long sections, including projects entirely below the fold.
    rt.update(|s, _| {
        let app = &mut crate::live::live_mut(s).app;
        for (i, session) in app.sessions.iter_mut().skip(6).enumerate() {
            session
                .scope
                .project
                .clone_from(&app.projects[i % app.projects.len()].path);
        }
    });
    advance(&mut rt, 0.3);
    let mounted = mounted_sessions(&rt);
    let app = &rt.state.live.as_ref().unwrap().app;
    // Each project mounts one viewport plus overscan, even offscreen.
    let height = element(&rt, "sidebar-scroll").rect[3];
    let window = (height / crate::live::SESSION_ROW_HEIGHT).ceil() as usize + 2;
    assert!(
        mounted <= window * app.projects.len(),
        "mounted {mounted} session rows"
    );
    let mut order = app.session_feed(None, "", false);
    let first_project = &app.sessions[order[0]].scope.project;
    order.retain(|&i| app.sessions[i].scope.project == *first_project);
    reveal(&mut rt, &format!("live-session-{}", order[0]));
    click_row(&mut rt, &format!("live-session-{}", order[0]));
    for _ in 0..35 {
        key(&mut rt, Key::Down, Mods::default());
        advance(&mut rt, 0.05);
    }
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.selected,
        Some(order[35])
    );
    assert!(
        element(&rt, &format!("live-session-{}", order[35])).visible[3]
            > crate::live::SESSION_ROW_HEIGHT - 12.0
    );
    let group = "thread-group-project-/projects/rune";
    let heading = element(&rt, group);
    assert!(
        (heading.rect[1] - element(&rt, "sidebar-scroll").rect[1]).abs() < 1.,
        "{heading:?}"
    );
    for _ in 0..10 {
        key(&mut rt, Key::Up, Mods::default());
        advance(&mut rt, 0.05);
    }
    advance(&mut rt, 0.3);
    let selected = element(&rt, &format!("live-session-{}", order[25]));
    assert!(selected.item_selected);
    assert!(
        selected.rect[1] >= heading.rect[1] + heading.rect[3] - 1.,
        "{selected:?}"
    );
    click(&mut rt, group);
    advance(&mut rt, 0.4);
    assert_eq!(element(&rt, group).expanded, Some(false));
    assert_current_project(&rt, "rune", "/projects/rune");
    assert!(rt.find(&format!("live-session-{}", order[25])).is_none());
    eprintln!("2,006 sessions at 800×620: {mounted} mounted rows; keyboard reached row 36");
}

#[test]
fn pull_request_rows_in_overview_keep_repository_identity_and_focus() {
    let rune_url = "https://github.com/example/rune/pull/42";
    let website_url = "https://github.com/example/website/pull/42";
    let rune = crate::code_view::source_key(rune_url, "pull-request");
    let website = crate::code_view::source_key(website_url, "pull-request");
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("session-feed", size);
        fill(&mut rt, "live-draft-0", "Preserve this café draft");
        click(&mut rt, "nav-overview");
        advance(&mut rt, 0.2);
        click(&mut rt, "overview-tab-prs");
        advance(&mut rt, 0.2);
        assert!(rt.find(&rune).is_some());
        assert!(rt.find(&website).is_some());
        fill(&mut rt, "overview-search", "#42 main RUNE");
        assert!(rt.find(&rune).is_some());
        assert!(rt.find(&website).is_none());
        click(&mut rt, "overview-search-clear");
        reveal(&mut rt, &rune);
        assert!(rt.accessibility_action(&rune, rune::accesskit::Action::Focus, None));
        secondary(&mut rt, &rune);
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        assert!(
            element(&rt, &rune).focused,
            "context menu returns to the URL-owned row"
        );
        reveal(&mut rt, &website);
        click(&mut rt, &website);
        if size.0 == 1280. {
            click(&mut rt, "overview-preview-open");
        }
        assert_eq!(
            rt.state.live.as_ref().unwrap().panels.review,
            Some(("/projects/website".into(), website_url.into()))
        );
        assert_eq!(
            rt.state.live.as_ref().unwrap().drafts[0].text,
            "Preserve this café draft"
        );
    }
}

#[test]
fn overview_inline_approval_and_stop_act_without_leaving_overview() {
    let mut rt = design_runtime("session-feed", (1280.0, 900.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let scope = l.app.sessions[0].scope.clone();
        l.app.sessions[0].remote_id = Some("ses-approve".into());
        l.app.approvals.push(caelum_protocol::ApprovalPrompt {
            attempt: "fixture".into(),
            repeatable: None,
            provider: scope.provider.as_str().into(),
            project_path: scope.project,
            session_id: Some("ses-approve".into()),
            request_id: "req-1".into(),
            summary: "Run cargo test".into(),
            description: String::new(),
        });
        l.app.sessions[1].remote_id = Some("ses-work".into());
        l.app.sessions[1].conversation.set_working(true);
    });
    click(&mut rt, "nav-overview");
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.screen,
        crate::panels::Screen::Overview
    );
    assert!(rt.find("overview-approve-0").is_some());
    assert!(rt.find("overview-deny-0").is_some());
    assert!(rt.find("overview-stop-1").is_some());

    click(&mut rt, "overview-approve-0");
    click(&mut rt, "overview-stop-1");
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.screen,
        crate::panels::Screen::Overview
    );
    let commands = rt.state.live.as_mut().unwrap().app.commands();
    assert!(commands.iter().any(|(_, c)| matches!(
        c,
        caelum_core::application::Command::Approve(p, caelum_protocol::ApprovalDecision::AllowOnce)
            if p.request_id == "req-1"
    )));
    assert!(
        commands
            .iter()
            .any(|(_, c)| matches!(c, caelum_core::application::Command::Cancel(_)))
    );
}

#[test]
fn session_pinning_and_timeline_bookmark_filter_work_end_to_end() {
    let mut rt = design_runtime("session-feed", (1280.0, 900.0));
    let before = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .app
        .session_feed(None, "", false);
    let last = *before.last().unwrap();
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.toggle_pin(last);
    });
    advance(&mut rt, 0.1);
    let after = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .app
        .session_feed(None, "", false);
    assert_eq!(after[0], last);

    let target_id = {
        let l = rt.state.live.as_ref().unwrap();
        let selected = l.app.selected.unwrap();
        l.app.sessions[selected]
            .conversation
            .entries
            .iter()
            .find(|e| {
                matches!(
                    e.kind(),
                    caelum_core::application::EntryKind::Assistant
                        | caelum_core::application::EntryKind::User
                ) && caelum_core::application::presentation::entry_visible(e)
            })
            .map(|e| e.id.clone())
            .expect("fixture has a visible message entry")
    };
    let bookmark_id = target_id.clone();
    rt.update(move |s, _| {
        let l = s.live.as_mut().unwrap();
        let selected = l.app.selected.unwrap();
        l.app.toggle_bookmark(selected, bookmark_id.clone());
    });
    rt.update(|s, _| crate::commands::open_timeline(s));
    advance(&mut rt, 0.2);
    click(&mut rt, "timeline-filter-bookmarked");
    advance(&mut rt, 0.2);
    assert!(rt.find(&format!("timeline-{target_id}")).is_some());
}

#[test]
fn sidebar_cards_keep_multiline_session_titles_within_their_row() {
    let mut rt = live_runtime_size((1280.0, 900.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.sessions[0].title =
            "Review all of these thingss\n\nfind all implicit state machines in this repo".into();
    });
    advance(&mut rt, 0.2);
    let card = element(&rt, "live-session-0").rect;
    let title = rt
        .elements()
        .iter()
        .find(|e| {
            e.text.as_deref() == Some("Review all of these thingss")
                && e.rect[0] >= card[0]
                && e.rect[0] < card[0] + card[2]
        })
        .expect("missing sidebar session title")
        .rect;
    let actions = element(&rt, "session-actions-0").rect;
    assert!(
        title[1] >= card[1] && title[1] + title[3] <= card[1] + card[3],
        "sidebar title overflowed card: card={card:?} title={title:?}"
    );
    assert!(
        actions[1] + actions[3] <= card[1] + card[3] + 1.0,
        "sidebar card bottom row overflowed onto following rows: card={card:?} actions={actions:?}"
    );
}

#[test]
fn merged_worktree_pull_requests_render_only_from_the_exact_lifecycle_record() {
    let rt = design_runtime("sidebar-worktrees", (800.0, 620.0));
    let live = crate::live::live(&rt.state);
    let index = live
        .app
        .sessions
        .iter()
        .position(|session| session.scope.project == "/projects/caelum-native")
        .expect("worktree session");
    let badge = element(&rt, &format!("session-merged-{index}"));
    assert_eq!(
        badge.label.as_deref(),
        Some("Merged pull request #42"),
        "{badge:?}"
    );
    assert!(badge.visible[2] > 0.0);
}

#[test]
fn stale_discovered_pull_request_keeps_cached_lifecycle_in_the_sidebar() {
    use caelum_core::application::Review;
    use serde_json::json;

    for (state, prefix) in [("MERGED", "Merged"), ("CLOSED", "Closed")] {
        for size in [(800.0, 620.0), (1280.0, 1000.0)] {
            for dark in [false, true] {
                let app = spec();
                let mut workspace = crate::evaluation::design();
                crate::evaluation::scene(&mut workspace, "session-review-feedback");
                let mut rt = Runtime::new(workspace, app.view, size, Env::new(dark, 1.0));
                rt.poll = app.poll;
                rt.on_key = app.on_key;
                rt.set_font_families(app.families.0, app.families.1);
                advance(&mut rt, 0.4);
                let (project, url) = {
                    let l = crate::live::live(&rt.state);
                    let session = &l.app.sessions[0];
                    let pr = l.app.session_pull_request(session).unwrap();
                    (session.scope.project.clone(), pr.url.clone())
                };
                rt.update(|s, _| {
                    let l = crate::live::live_mut(s);
                    let details = serde_json::from_value(json!({
                        "number": 95,
                        "title": "Refine session navigation",
                        "url": url,
                        "isDraft": false,
                        "body": "",
                        "state": state,
                        "author": {"login": "fixture"},
                        "baseRefName": "main",
                        "headRefName": "feat/session-navigation",
                        "headRefOid": "a".repeat(40),
                        "mergeable": "MERGEABLE",
                        "mergeStateStatus": "CLEAN",
                        "additions": 1,
                        "deletions": 1,
                        "changedFiles": 1,
                        "reviewDecision": "APPROVED",
                        "statusCheckRollup": [],
                    }))
                    .unwrap();
                    let mut review = Review::default();
                    review.set_details(details);
                    l.app
                        .services
                        .reviews
                        .insert((project.clone(), url.clone()), review);
                    l.app.services.revision += 1;
                });
                advance(&mut rt, 0.25);
                let button = element(&rt, "session-pull-request-0");
                assert_eq!(
                    button.label.as_deref(),
                    Some(&format!("{prefix} pull request #95: Refine session navigation")[..]),
                    "stale discovery must not paint {state} as open ({size:?}, dark={dark})"
                );
                let number = rt
                    .elements()
                    .into_iter()
                    .find(|e| {
                        !e.exiting
                            && e.text.as_deref() == Some("#95")
                            && e.path.contains("session-pull-request-0")
                    })
                    .expect("pull request number");
                let k = crate::theme::kit(dark);
                let expected = if state == "MERGED" {
                    crate::theme::merged_pull_request(&k)
                } else {
                    k.c.danger.fg
                };
                assert_eq!(
                    number.text_color,
                    Some(expected),
                    "lifecycle ink ({state}, {size:?}, dark={dark})"
                );
                click(&mut rt, "session-pull-request-0");
                let l = crate::live::live(&rt.state);
                assert_eq!(l.panels.screen, crate::panels::Screen::Review);
                assert_eq!(l.panels.review, Some((project, url)));
            }
        }
    }
}

use super::*;
use crate::live::{live, live_mut};
mod routes;

#[test]
fn returning_to_a_project_restores_its_active_worktree_session() {
    use caelum_core::application::{
        Command, Event, Provider, Reply, Scope, SessionScope, Task, TaskReply,
    };
    for provider in Provider::ALL {
        for size in [(800.0, 620.0), (1280.0, 1000.0)] {
            let mut rt = live_runtime_size(size);
            let (mut owner, mut other_session) = (0, 0);
            rt.update(|s, _| {
                let l = s.live.as_mut().unwrap();
                for path in ["/linked", "/other"] {
                    l.app.projects.push(caelum_protocol::ProjectInfo {
                        name: path.into(),
                        path: path.into(),
                    });
                }
                l.app
                    .project_roots
                    .insert("/linked".into(), "/project".into());
                l.app.preferences.session_scope = SessionScope::CurrentProject;
                owner = l.app.new_session(Scope {
                    project: "/linked".into(),
                    provider,
                });
                l.app.sessions[owner].remote_id = Some("active-worktree".into());
                l.app.sessions[owner].conversation.set_working(true);
                other_session = l.app.new_session(Scope {
                    project: "/other".into(),
                    provider,
                });
                l.app.sessions[other_session].draft = "First other draft".into();
                let next = l.app.new_session(Scope {
                    project: "/other".into(),
                    provider,
                });
                l.app.sessions[next].draft = "Second other draft".into();
                l.app.select(owner);
                l.sync_editors();
            });
            advance(&mut rt, 0.2);
            fill(
                &mut rt,
                &format!("live-draft-{owner}"),
                "Keep this café draft",
            );
            rt.update(|s, _| s.live.as_mut().unwrap().drafts[owner].set_selection(2, 8));
            let count = rt.state.live.as_ref().unwrap().app.sessions.len();
            for _ in 0..2 {
                click(&mut rt, "nav-overview");
                click(&mut rt, "overview-tab-worktrees");
                reveal(
                    &mut rt,
                    &crate::code_view::source_key("/other", "manage-checkout"),
                );
                click(
                    &mut rt,
                    &crate::code_view::source_key("/other", "manage-checkout"),
                );
                reveal(&mut rt, &format!("live-session-{other_session}"));
                click(&mut rt, &format!("live-session-{other_session}"));

                rt.update(|s, _| {
                    let app = &mut s.live.as_mut().unwrap().app;
                    for (id, command) in app.commands() {
                        if matches!(command, Command::Task(_)) {
                            app.apply(Event::Completed(id, Ok(Reply::Task(TaskReply::Done))));
                        }
                    }
                });
                click(&mut rt, "nav-overview");
                click(&mut rt, "overview-tab-worktrees");
                reveal(
                    &mut rt,
                    &crate::code_view::source_key("/project", "manage-checkout"),
                );
                click(
                    &mut rt,
                    &crate::code_view::source_key("/project", "manage-checkout"),
                );
                let l = rt.state.live.as_mut().unwrap();
                assert_eq!(l.app.selected, Some(owner));
                assert_eq!(l.app.active_project.as_deref(), Some("/linked"));
                assert_eq!(l.app.sessions.len(), count);
                assert!(l.app.sessions[owner].working());
                assert!(!l.app.sessions[owner].stopping());
                assert_eq!(l.drafts[owner].text, "Keep this café draft");
                assert_eq!((l.drafts[owner].anchor, l.drafts[owner].focus), (2, 8));
                assert_eq!(l.drafts[other_session].text, "First other draft");
                let commands = l.app.commands();
                assert!(commands.iter().any(|(_, c)| matches!(c, Command::Task(Task::Git { project }) if project == "/linked")));
                assert!(!commands.iter().any(|(_, c)| matches!(
                    c,
                    Command::Start(..) | Command::Send(..) | Command::Cancel(_)
                )));
                for (id, command) in commands {
                    if matches!(command, Command::Task(_)) {
                        l.app
                            .apply(Event::Completed(id, Ok(Reply::Task(TaskReply::Done))));
                    }
                }
                assert!(element(&rt, &format!("live-draft-{owner}")).visible[3] > 0.0);
            }
            click(&mut rt, &format!("live-draft-{owner}"));
            key(
                &mut rt,
                Key::Command('z'),
                Mods {
                    cmd: true,
                    ..Default::default()
                },
            );
            assert!(
                rt.state.live.as_ref().unwrap().drafts[owner]
                    .text
                    .is_empty()
            );
            assert_eq!(
                rt.state.live.as_ref().unwrap().drafts[other_session].text,
                "First other draft"
            );
        }
    }
}

#[test]
fn presented_focus_tracks_pointer_tab_accessibility_and_removal() {
    let mut rt = live_runtime();
    let check = |rt: &Runtime<Workspace>| {
        let focused = rt
            .elements()
            .into_iter()
            .find(|e| e.focused && !e.exiting)
            .and_then(|e| e.key);
        assert_eq!(rt.state.live.as_ref().unwrap().focus_key, focused);
    };
    click(&mut rt, "live-draft-0");
    check(&rt);

    for _ in 0..40 {
        key(&mut rt, Key::Tab, Mods::default());
        advance(&mut rt, 0.05);
        check(&rt);
    }
    assert!(rt.accessibility_action("session-actions-1", rune::accesskit::Action::Focus, None));
    advance(&mut rt, 0.4);
    check(&rt);
    assert_eq!(
        rt.state.live.as_ref().unwrap().focus_key.as_deref(),
        Some("session-actions-1")
    );
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
    assert!(element(&rt, "session-actions-1").opacity > 0.9);
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        app.sessions[1].remote_id = Some("deleted-thread".into());
        app.apply(caelum_core::application::Event::OpenCode(
            caelum_protocol::OpenCodeEvent {
                project_path: "/project".into(),
                event_type: "session.deleted".into(),
                data: serde_json::json!({"sessionID":"deleted-thread"}),
                id: None,
                created: None,
                location: None,
            },
        ));
    });
    advance(&mut rt, 0.5);
    check(&rt);
    assert_ne!(
        rt.state.live.as_ref().unwrap().focus_key.as_deref(),
        Some("session-actions-1")
    );
}

#[test]
fn hovering_sessions_keeps_selection_and_switching_keeps_drafts() {
    let mut rt = live_runtime();
    fill(&mut rt, "live-draft-0", "First session's draft");
    click(&mut rt, "live-session-1");
    fill(&mut rt, "live-draft-1", "Second session's draft");
    click(&mut rt, "live-session-0");
    rt.state.live.as_mut().unwrap().app.commands();
    for _ in 0..3 {
        for target in ["live-session-1", "session-actions-1", "live-session-0"] {
            let (x, y) = rt.find(target).unwrap();
            rt.pointer_move(x, y);
            advance(&mut rt, 0.1);
            assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
            assert!(!crate::context::is_open(&rt.state));
        }
    }
    assert!(rt.state.live.as_mut().unwrap().app.commands().is_empty());
    for i in [1, 0, 1, 0] {
        click(&mut rt, &format!("live-session-{i}"));
        assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(i));
        assert_eq!(
            rt.state.live.as_ref().unwrap().drafts[0].text,
            "First session's draft"
        );
        assert_eq!(
            rt.state.live.as_ref().unwrap().drafts[1].text,
            "Second session's draft"
        );
    }
}

#[test]
#[ignore = "manual session hover/switch CPU profile; run alone with --nocapture"]
fn session_hover_switch_profile() {
    use std::time::Instant;

    for streaming in [false, true] {
        let app = spec();
        let mut state = crate::evaluation::workspace();
        state.live.as_mut().unwrap().evaluation = streaming;
        let mut rt = Runtime::new(state, app.view, (1280.0, 1000.0), Env::new(true, 1.0));
        rt.poll = app.poll;
        rt.on_key = app.on_key;
        advance(&mut rt, 0.6);
        for phase in ["idle", "hover", "switch"] {
            let mut frames = Vec::new();
            let mut focus = Vec::new();
            let commits = rt.stats.commits;
            for i in 0..360 {
                let start = Instant::now();
                if phase != "idle" {
                    let (x, y) = rt.find(&format!("live-session-{}", i / 6 % 6)).unwrap();
                    rt.pointer_move(x, y);
                    if phase == "switch" && i % 6 == 0 {
                        rt.pointer_down(x, y);
                        rt.pointer_up(x, y);
                    }
                }
                rt.frame(1.0 / 60.0);
                let drawn = Instant::now();
                if let Some(focused) = crate::live::presented_focus(&rt) {
                    rt.update(|s, _| crate::live::live_mut(s).focus_key = focused);
                }
                focus.push(drawn.elapsed().as_secs_f64() * 1000.0);
                frames.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            frames.sort_by(f64::total_cmp);
            focus.sort_by(f64::total_cmp);
            println!(
                "streaming={streaming} {phase}: {} nodes, {} commits; frame+focus p50={:.2} p95={:.2} max={:.2} ms; focus p50={:.2} p95={:.2} max={:.2} ms",
                rt.stats.layout_nodes,
                rt.stats.commits - commits,
                frames[180],
                frames[342],
                frames[359],
                focus[180],
                focus[342],
                focus[359]
            );
        }
    }
}

#[test]
fn palette_shows_general_instead_of_the_scratch_directory() {
    let mut rt = live_runtime();
    rt.update(|s, _| {
        let session = &mut crate::live::live_mut(s).app.sessions[1];
        session.unbound = true;
        session.scope.project = "/scratch/general-123".into();
        session.title = "Quiet question".into();
        crate::palette::open(s);
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "Chats Quiet question");
    let entry = element(&rt, "palette-item-0");
    assert_eq!(entry.label.as_deref(), Some("Quiet question"));
    assert_eq!(entry.description.as_deref(), Some("Chats · OpenCode"));
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(crate::live::live(&rt.state).app.selected, Some(1));
}

#[test]
fn palette_ranks_exact_titles_before_limiting_results_and_searches_old_branches() {
    let mut rt = design_runtime("session-feed-many", (800., 620.));
    rt.update(|s, _| {
        let oldest = live_mut(s).app.sessions.last_mut().unwrap();
        oldest.title = "Historical session".into();
        crate::palette::open(s);
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "Historical session");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("24 of 2000 results"))
    );
    assert_eq!(
        element(&rt, "palette-item-0").label.as_deref(),
        Some("Historical session")
    );
    fill(&mut rt, "palette-search", "RUNE 1998 fix/editor-focus");
    assert_eq!(
        element(&rt, "palette-item-0").label.as_deref(),
        Some("Historical session 1998")
    );
    key(&mut rt, Key::Enter, Mods::default());
    let app = &live(&rt.state).app;
    assert_eq!(app.selected, Some(app.sessions.len() - 2));
}

#[test]
fn palette_keeps_the_selected_thread_across_activity_and_does_not_open_a_replacement() {
    let mut rt = live_runtime();
    rt.update(|s, _| {
        for (i, session) in live_mut(s).app.sessions.iter_mut().take(3).enumerate() {
            session.title = format!("Nightly build {i}");
            session.last_activity = Some(3 - i as u64);
        }
        crate::palette::open(s);
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "Nightly build");
    rt.update(|s, _| live_mut(s).app.sessions[2].last_activity = Some(5));
    advance(&mut rt, 0.2);
    assert!(element(&rt, "palette-item-1").item_selected);
    rt.update(|s, _| live_mut(s).app.sessions[2].last_activity = Some(1));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Down, Mods::default());
    rt.update(|s, _| live_mut(s).app.sessions[1].last_activity = Some(10));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(live(&rt.state).app.selected, Some(1));

    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "Nightly build");
    key(&mut rt, Key::Down, Mods::default());
    rt.update(|s, _| live_mut(s).app.sessions[0].title = "Renamed".into());
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(live(&rt.state).app.selected, Some(1));
    assert!(element(&rt, "palette-search").focused);
    click(&mut rt, "palette-search-clear");
    assert_eq!(
        element(&rt, "palette-item-0").label.as_deref(),
        Some("New session")
    );
    assert!(element(&rt, "palette-search").focused);
}

#[test]
fn palette_disambiguates_ssh_hosts_and_finds_the_background_checkout_without_losing_its_draft() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-worktree"));
    advance(&mut rt, 0.2);
    let remote = live(&rt.state).app.selected.unwrap();
    rt.update(|s, _| {
        live_mut(s)
            .app
            .save_ssh_machine(None, "build-box", "ci@another-host", None)
            .unwrap();
        crate::live::select_session(s, 0);
        crate::palette::open(s);
    });
    advance(&mut rt, 0.2);
    fill(
        &mut rt,
        "palette-search",
        "dev@build-box.local /srv main desktop",
    );
    let result = element(&rt, "palette-item-0");
    assert_eq!(result.label.as_deref(), Some("Check the desktop build"));
    assert_eq!(
        result.description.as_deref(),
        Some("build-box (dev@build-box.local) · /srv/caelum · main · Codex")
    );
    key(&mut rt, Key::Enter, Mods::default());
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(remote));
    assert_eq!(
        l.drafts[remote].text,
        "Run the workspace checks on this machine."
    );
}

#[test]
fn palette_reopens_the_exact_managed_thread_with_its_draft() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-working"));
    advance(&mut rt, 0.2);
    fill(
        &mut rt,
        "remote-draft-checkout-example",
        "Keep the VM draft",
    );
    rt.update(|s, _| {
        crate::live::select_session(s, 0);
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Horizontal);
        crate::palette::open(s);
    });
    advance(&mut rt, 0.2);
    fill(
        &mut rt,
        "palette-search",
        "dev-01 health opencode feat/remote",
    );
    let result = element(&rt, "palette-item-0");
    assert_eq!(
        result.label.as_deref(),
        Some("Add a health check and show me the changes.")
    );
    assert!(
        result
            .description
            .unwrap()
            .contains("VM dev-01 · feat/remote-checkout · OpenCode")
    );
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(live(&rt.state).managed_thread());
    assert!(rt.find("split-bottom-pane").is_none());
    assert!(live(&rt.state).split.is_open());
    assert_eq!(
        element(&rt, "remote-draft-checkout-example")
            .text
            .as_deref(),
        Some("Keep the VM draft")
    );
}

#[test]
fn command_palette_centers_its_empty_state_in_the_results_area() {
    let mut rt = live_runtime();
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "no such command or session");
    let empty = element(&rt, "palette-empty");
    let scroll = element(&rt, "palette-scroll");
    let empty_center = empty.rect[1] + empty.rect[3] / 2.0;
    let scroll_center = scroll.rect[1] + scroll.rect[3] / 2.0;
    assert!(
        (empty_center - scroll_center).abs() < 8.0,
        "empty state was not centered: empty={empty:?} scroll={scroll:?}"
    );
    assert!(empty.visible[3] > 0.0);
}

#[test]
fn launcher_keeps_uniform_rows_and_shows_hints_and_empty_state() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800.0, 620.0));
    rt.update(|s, _| crate::panels::open_launcher(s));
    advance(&mut rt, 0.3);
    let project = element(
        &rt,
        &crate::code_view::source_key("/projects/caelum", "launch"),
    );
    let worktree = element(
        &rt,
        &crate::code_view::source_key("/projects/caelum-native", "launch"),
    );
    for row in [project, worktree] {
        assert!(
            (row.rect[3] - 48.0).abs() < 0.5,
            "launcher rows must share one height: {row:?}"
        );
    }
    assert!(element(&rt, "launcher-hints").visible[2] > 0.0);
    let dialog = element(&rt, "workspace-dialog").rect;
    let footer = element(&rt, "launch-open-folder").rect;
    assert!(
        footer[1] + footer[3] <= dialog[1] + dialog[3] - 12.,
        "footer {footer:?} escapes dialog {dialog:?}"
    );
    let y = element(&rt, "launch-search").rect[1];
    fill(&mut rt, "launch-search", "no such destination");
    let empty = element(&rt, "launcher-empty");
    assert!(empty.visible[3] > 0.0);
    assert!((element(&rt, "launch-open-folder").rect[1] - footer[1]).abs() < 1.);
    assert!((element(&rt, "launch-search").rect[1] - y).abs() < 1.);
    assert!(
        rt.find(&crate::code_view::source_key("/projects/caelum", "launch"))
            .is_none()
    );
    click(&mut rt, "launch-search-clear");
    assert!(element(&rt, "launch-search").focused);
    fill(&mut rt, "launch-search", "RUNE fix/ navigation");
    assert!((element(&rt, "launch-search").rect[1] - y).abs() < 1.);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.active_project.as_deref(),
        Some("/worktrees/rune/key-navigation")
    );
}

#[test]
fn project_picker_shows_project_folders_and_searches_collapsed_worktrees() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800.0, 620.0));
    click(&mut rt, "open-launcher");
    assert_eq!(
        live(&rt.state).panels.overlay(),
        Some(crate::panels::Screen::Palette)
    );
    let picker = element(&rt, "project-picker");
    assert!(
        picker.rect[2] <= 432.0 && picker.visible[2] > 0.0,
        "Projects stays anchored to the sidebar: {picker:?}"
    );
    let list = element(&rt, "launcher-projects-scroll");
    let inside = |outer: [f32; 4], inner: [f32; 4]| {
        inner[0] >= outer[0] - 1.0
            && inner[1] >= outer[1] - 1.0
            && inner[0] + inner[2] <= outer[0] + outer[2] + 1.0
            && inner[1] + inner[3] <= outer[1] + outer[3] + 1.0
    };
    assert!(
        inside(picker.rect, list.rect),
        "the scroll viewport stays inside the picker: list={list:?} picker={picker:?}"
    );
    let selected = element(&rt, &launch_key("/projects/caelum"));
    assert!((selected.rect[3] - 32.0).abs() < 0.1);
    assert!(
        inside(picker.rect, selected.rect),
        "the selected row stays inside the picker: row={selected:?} picker={picker:?}"
    );
    let check = element(&rt, "picker-selection");
    assert!(
        selected.item_selected && inside(selected.rect, check.rect),
        "the check stays with the selected project: check={check:?} project={selected:?}"
    );
    let target = launch_key("/worktrees/rune/key-navigation");
    for path in ["/projects/caelum-native", "/worktrees/rune/key-navigation"] {
        assert!(
            rt.find(&launch_key(path)).is_none(),
            "only root folders on open: {path}"
        );
    }
    assert!(rt.find(&launch_key("/projects/rune")).is_some());
    fill(&mut rt, "launch-search", "rune");
    assert!(
        rt.find(&target).is_none(),
        "a project-name search does not unfold its worktrees"
    );
    fill(&mut rt, "launch-search", "rune navigation fix/");
    assert!(
        rt.find(&target).is_some(),
        "search reaches worktrees while their project is collapsed"
    );
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.active_project.as_deref(),
        Some("/worktrees/rune/key-navigation")
    );
    assert!(live(&rt.state).panels.overlay().is_none());
}

#[test]
fn a_refresh_cannot_redirect_a_typed_destination_to_a_different_worktree() {
    for launcher in [true, false] {
        let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
        if launcher {
            show_launcher(&mut rt);
        } else {
            click(&mut rt, "open-launcher");
        }
        fill(&mut rt, "launch-search", "fix/");
        assert!(rt.find(&launch_key("/projects/caelum-providers")).is_some());
        assert!(
            rt.find(&launch_key("/worktrees/rune/key-navigation"))
                .is_some()
        );
        rt.update(|s, _| {
            let checkout = live_mut(s)
                .app
                .services
                .checkouts
                .get_mut("/projects/caelum")
                .unwrap();
            let tree = checkout
                .worktrees
                .as_mut()
                .unwrap()
                .worktrees
                .iter_mut()
                .find(|t| t.path == "/projects/caelum-providers")
                .unwrap();
            tree.available = false;
        });
        advance(&mut rt, 0.2);
        key(&mut rt, Key::Enter, Mods::default());
        assert!(element(&rt, "launch-search").focused);
        assert_eq!(live(&rt.state).app.selected, Some(0));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        assert_eq!(
            live(&rt.state).app.active_project.as_deref(),
            Some("/worktrees/rune/key-navigation")
        );
        rt.update(|s, _| crate::palette::open(s));
        advance(&mut rt, 0.2);
        fill(&mut rt, "palette-search", "worktree fix/provider-reconnect");
        assert!(rt.find("palette-item-0").is_none());
    }
}

#[test]
fn keyboard_project_disclosure_and_selection_survive_destination_changes() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    click(&mut rt, "open-launcher");
    let children = crate::code_view::source_key("/projects/caelum", "picker-children");
    key(&mut rt, Key::Right, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find(&children).is_some());
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Left, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find(&children).is_none());
    assert!(element(&rt, "launch-search").focused);
    key(&mut rt, Key::Right, Mods::default());
    key(&mut rt, Key::Down, Mods::default());
    rt.update(|s, _| {
        live_mut(s)
            .app
            .projects
            .retain(|p| p.path != "/projects/caelum-native");
    });
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Enter, Mods::default());
    assert!(
        rt.find("project-picker").is_some(),
        "a disappearing checkout must not open its neighbour"
    );
    fill(&mut rt, "launch-search", "fix/ rune key");
    click(&mut rt, "launch-search-clear");
    assert!(element(&rt, "launch-search").focused);
    assert!(rt.find(&children).is_none());
}

#[test]
fn project_picker_resumes_the_exact_worktree_or_main_checkout() {
    use caelum_core::application::{Provider, Scope};

    let mut rt = design_runtime("sidebar-worktrees-projects", (800.0, 620.0));
    let path = "/worktrees/rune/key-navigation";
    let root = "/projects/rune";
    let mut main = 0;
    let mut owner = 0;
    rt.update(|s, _| {
        let l = live_mut(s);
        let selected = l.app.selected;
        let active = l.app.active_project.clone();
        main = l.app.new_session(Scope {
            project: root.into(),
            provider: Provider::Codex,
        });
        owner = l.app.new_session(Scope {
            project: path.into(),
            provider: Provider::Codex,
        });
        l.app.sessions[owner].last_activity = Some(1);
        l.app.selected = selected;
        l.app.active_project = active;
        l.sync_editors();
    });
    let count = live(&rt.state).app.sessions.len();
    click(&mut rt, "open-launcher");
    let target = launch_key(path);
    assert!(rt.find(&target).is_none());
    let disclosure = crate::code_view::source_key("/projects/rune", "disclosure");
    click(&mut rt, &disclosure);
    let group = element(
        &rt,
        &crate::code_view::source_key("/projects/rune", "picker-children"),
    );
    assert!(element(&rt, &target).path.starts_with(&group.path));
    click(&mut rt, &target);
    let app = &live(&rt.state).app;
    assert_eq!(app.active_project.as_deref(), Some(path));
    assert_eq!(app.selected, Some(owner));
    assert_eq!(app.sessions.len(), count);
    assert_eq!(
        element(&rt, "open-launcher").label.as_deref(),
        Some("All projects, switch project, current: rune")
    );
    let heading = element(&rt, "thread-group-project-/projects/rune");
    assert!(
        element(&rt, "current-project-check")
            .path
            .starts_with(&heading.path)
    );
    click(&mut rt, "open-launcher");
    assert!(
        rt.find(&target).is_none(),
        "reopening starts from projects, even on a worktree"
    );
    assert_eq!(
        element(&rt, &disclosure).description.as_deref(),
        Some("Current worktree: key-navigation")
    );
    click(&mut rt, &launch_key(root));
    let app = &live(&rt.state).app;
    assert_eq!(app.active_project.as_deref(), Some(root));
    assert_eq!(app.selected, Some(main));
    assert_eq!(app.sessions.len(), count);
}

#[test]
fn a_crowded_project_only_reveals_usable_worktrees_on_request() {
    let root = "/projects/caelum";
    let disclosure = crate::code_view::source_key(root, "disclosure");
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("sidebar-worktrees-many", size);
        click(&mut rt, "open-launcher");
        let children = crate::code_view::source_key(root, "picker-children");
        assert!(rt.find(&children).is_none());
        for _ in 0..6 {
            if element(&rt, &disclosure).focused {
                break;
            }
            key(&mut rt, Key::Tab, Mods::default());
        }
        assert!(element(&rt, &disclosure).focused);
        key(&mut rt, Key::Text(" ".into()), Mods::default());
        advance(&mut rt, 0.2);
        assert!(rt.find(&children).is_some());
        assert!(element(&rt, "launcher-projects-scroll").scroll_axes[1]);
        for (name, status) in [
            ("caelum-native", "Merged PR #42"),
            ("caelum-providers", "Closed PR #41"),
        ] {
            let item = element(&rt, &launch_key(&format!("/projects/{name}")));
            assert!(
                item.description
                    .as_deref()
                    .is_some_and(|text| text.contains(status))
            );
        }
        let locked = launch_key("/projects/caelum-task-10");
        reveal(&mut rt, &locked);
        assert!(element(&rt, &locked).focusable);
        assert!(rt.find(&launch_key("/projects/caelum-task-11")).is_none());
    }
}

#[test]
fn project_picker_management_shares_one_highlight_and_restores_the_chooser() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800.0, 620.0));
    click(&mut rt, "open-launcher");
    click(&mut rt, "picker-manage");
    assert!(rt.find("picker-manage-menu").is_some());
    let highlighted = |rt: &Runtime<Workspace>| {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.role == "menuitem" && e.hover > 0.0)
            .filter_map(|e| e.key)
            .collect::<Vec<_>>()
    };
    assert!(highlighted(&rt).is_empty());
    key(&mut rt, Key::Down, Mods::default());
    assert_eq!(highlighted(&rt), ["launch-open-folder"]);
    let (x, y) = rt.find("launch-create-vm").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.1);
    assert_eq!(highlighted(&rt), ["launch-create-vm"]);
    key(&mut rt, Key::Down, Mods::default());
    assert_eq!(highlighted(&rt), ["launch-remote-settings"]);
    key(&mut rt, Key::Escape, Mods::default());
    assert!(
        rt.find("picker-manage-menu").is_none(),
        "Escape restores the destination chooser"
    );
    assert_eq!(
        live(&rt.state).panels.overlay(),
        Some(crate::panels::Screen::Palette)
    );
    assert!(element(&rt, "launch-search").focused);
    key(&mut rt, Key::Escape, Mods::default());
    assert!(live(&rt.state).panels.overlay().is_none());
}

#[test]
fn home_general_picker_marks_the_actual_general_destination() {
    let mut rt = design_runtime("home", (800.0, 620.0));
    rt.update(|s, _| live_mut(s).app.home.draft.project = None);
    click(&mut rt, "home-destination-trigger");
    let general = element(&rt, "launch-general");
    let check = element(&rt, "picker-selection");
    assert!(
        general.item_selected && check.path.starts_with(&general.path) && check.opacity > 0.5,
        "General shows its actual selected check: {check:?}"
    );
}

#[test]
fn project_picker_management_fits_the_compact_picker_and_keeps_tab_focus() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800.0, 620.0));
    click(&mut rt, "open-launcher");
    key(&mut rt, Key::Tab, Mods::default());
    assert!(element(&rt, "picker-manage").focused);
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    advance(&mut rt, 0.1);
    assert!(element(&rt, "launch-open-folder").focus_visible);
    let menu = element(&rt, "picker-manage-menu");
    assert!(menu.visible[3] > 0.0);
    assert!(
        menu.rect[1] + menu.rect[3] <= 620.0,
        "management stays inside the 800x620 window: {menu:?}"
    );
    for key in [
        "launch-open-folder",
        "launch-create-vm",
        "launch-remote-settings",
        "launch-worktree-settings",
    ] {
        let row = element(&rt, key);
        assert!(row.focusable, "{key} must be keyboard reachable: {row:?}");
        assert!(
            row.visible[3] >= row.rect[3] - 1.0,
            "{key} must fit or scroll into view: {row:?}"
        );
    }
    for _ in 0..8 {
        if element(&rt, "launch-worktree-settings").focused {
            break;
        }
        key(&mut rt, Key::Tab, Mods::default());
    }
    assert!(element(&rt, "launch-worktree-settings").focused);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).panels.settings_page,
        crate::settings::Page::Worktrees
    );
}

#[test]
fn home_destination_uses_the_same_picker_without_provider_chrome() {
    let mut rt = design_runtime("home", (800.0, 620.0));
    click(&mut rt, "home-destination-trigger");
    assert_eq!(
        live(&rt.state).panels.overlay(),
        Some(crate::panels::Screen::Palette)
    );
    assert!(rt.find("project-picker").is_some());
    assert!(rt.find("launch-general").is_some());
    assert!(
        rt.find("launch-provider-opencode").is_none(),
        "the project switcher is not the provider-specific launcher"
    );
    let project = launch_key("/projects/caelum");
    assert!(rt.find(&project).is_some());
}

#[test]
fn command_palette_opens_filters_executes_and_closes() {
    use crate::panels::Screen;
    let mut rt = live_runtime();
    key(
        &mut rt,
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.overlay(),
        Some(Screen::Palette)
    );
    assert!(element(&rt, "palette-search").focused);

    // Pressing Cmd+K again toggles the palette closed.
    key(
        &mut rt,
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert_eq!(rt.state.live.as_ref().unwrap().panels.overlay(), None);

    // Open again, filter for "Settings", and execute with Enter.
    key(
        &mut rt,
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    fill(&mut rt, "palette-search", "Settings");
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.overlay(),
        Some(Screen::Settings)
    );

    // Escape closes Settings; Cmd+K opens palette again and Escape closes it.
    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.live.as_ref().unwrap().panels.overlay(), None);
    key(
        &mut rt,
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.overlay(),
        Some(Screen::Palette)
    );
    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.live.as_ref().unwrap().panels.overlay(), None);
}

fn search_palette_for_model(rt: &mut Runtime<Workspace>) {
    key(
        rt,
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert!(element(rt, "palette-search").focused);
    key(rt, Key::Text("Choose model".into()), Mods::default());
}

fn choose_model_from_palette(rt: &mut Runtime<Workspace>, search: &str, model: &str) {
    search_palette_for_model(rt);
    assert_eq!(
        element(rt, "palette-item-0").label.as_deref(),
        Some("Choose model")
    );
    key(rt, Key::Enter, Mods::default());
    assert!(crate::live::live(&rt.state).panels.overlay().is_none());
    assert!(element(rt, search).focused);
    key(rt, Key::Text(model.into()), Mods::default());
    key(rt, Key::Enter, Mods::default());
    assert!(!crate::live::live(&rt.state).models.is_open());
}

#[test]
fn command_palette_chooses_model_for_home_and_the_active_conversation() {
    let mut rt = design_runtime("home", (1280., 900.));
    assert!(crate::live::live(&rt.state).app.selected.is_none());
    choose_model_from_palette(&mut rt, "model-search", "Test model");
    let app = &crate::live::live(&rt.state).app;
    assert_eq!(app.home.draft.options.model.as_deref(), Some("Test model"));
    assert!(app.sessions[1].options.model.is_none());

    click(&mut rt, "live-session-1");
    rt.update(|s, _| crate::split::open_session(s, 2, crate::split::SplitOrientation::Vertical));
    advance(&mut rt, 0.2);
    choose_model_from_palette(&mut rt, "model-search", "Test model");
    let app = &crate::live::live(&rt.state).app;
    assert_eq!(app.selected, Some(1));
    assert!(app.sessions[1].options.model.is_none());
    assert_eq!(app.sessions[2].options.model.as_deref(), Some("Test model"));
}

#[test]
fn command_palette_chooses_model_for_the_editable_vm_thread() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-model-draft"));
    advance(&mut rt, 0.2);
    choose_model_from_palette(&mut rt, "vm-model-search", "Example Fast");
    let app = &crate::live::live(&rt.state).app;
    assert!(app.selected.is_none());
    assert_eq!(
        app.remote.saved.checkouts["checkout-example"]
            .thread
            .model
            .as_deref(),
        Some("example/fast")
    );

    rt.update(|s, _| crate::remote::scene(s, "remote-working"));
    advance(&mut rt, 0.2);
    search_palette_for_model(&mut rt);
    assert!(rt.find("palette-item-0").is_none());
    key(&mut rt, Key::Enter, Mods::default());
    assert!(crate::live::live(&rt.state).panels.palette().is_some());
}

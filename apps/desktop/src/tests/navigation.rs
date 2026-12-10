use super::*;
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
            assert!(rt.state.live.as_ref().unwrap().session_menu.is_none());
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
    fill(&mut rt, "palette-search", "General Quiet question");
    let entry = element(&rt, "palette-item-0");
    assert_eq!(entry.label.as_deref(), Some("Quiet question"));
    assert_eq!(entry.description.as_deref(), Some("General · OpenCode"));
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(crate::live::live(&rt.state).app.selected, Some(1));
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

    fill(&mut rt, "launch-search", "no such destination");
    let empty = element(&rt, "launcher-empty");
    assert!(empty.visible[3] > 0.0);
    assert!(
        rt.find(&crate::code_view::source_key("/projects/caelum", "launch"))
            .is_none()
    );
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

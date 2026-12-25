use super::*;
use crate::{
    live::{live, live_mut},
    panels::Screen,
};
use caelum_core::application::{Attachment, Command, Event, Provider, Reply, SessionScope};

const DESTINATION: &str = "home-destination-trigger";

#[test]
fn local_clone_from_home_and_palette_preserves_the_draft_and_resolves_the_destination() {
    let mut rt = design_runtime("home-empty", (800., 620.));
    fill(&mut rt, "home-draft", "Keep my draft");
    click(&mut rt, "home-clone");
    fill(&mut rt, "clone-source", "git@github.com:org/repo.git");
    assert_eq!(
        element(&rt, "clone-destination").text.as_deref(),
        Some("~/Projects/repo")
    );
    click(&mut rt, "clone-cancel");
    assert_eq!(live(&rt.state).home.editor.text, "Keep my draft");
    rt.update(|s, _| {
        live_mut(s).app.preferences.projects_directory = "/my projects".into();
        crate::palette::open(s);
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "org/another");
    assert_eq!(
        element(&rt, "clone-destination").text.as_deref(),
        Some("/my projects/another")
    );
    click(&mut rt, "clone-cancel");
    click(&mut rt, DESTINATION);
    fill(&mut rt, "launch-search", "https://github.com/org/third.git");
    assert_eq!(
        element(&rt, "clone-destination").text.as_deref(),
        Some("/my projects/third")
    );
}

#[test]
fn destination_shimmers_once_on_entry_without_moving_the_picker() {
    let mut rt = design_runtime("home", (800., 620.));
    let trigger = element(&rt, DESTINATION).rect;
    let (x, y) = rt.find(DESTINATION).unwrap();
    let band = "shimmer-band";
    let ink = |rt: &Runtime<Workspace>| {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.text.as_deref() == Some("Working in"))
            .map(|e| e.rect)
            .collect::<Vec<_>>()
    };
    let base = ink(&rt)[0];
    rt.pointer_move(x, y);
    advance(&mut rt, 0.25);
    assert_eq!(ink(&rt), [base, base]);
    let start = element(&rt, band).rect[0];
    advance(&mut rt, 0.25);
    assert!(element(&rt, band).rect[0] > start);
    assert_eq!(ink(&rt), [base, base]);
    assert_eq!(element(&rt, DESTINATION).rect, trigger);
    advance(&mut rt, 0.6);
    assert!(element(&rt, band).visible[2] < 1.);
    rt.pointer_move(0., 0.);
    advance(&mut rt, 0.1);
    assert_eq!(ink(&rt), [base]);
    rt.pointer_move(x, y);
    advance(&mut rt, 0.25);
    let restart = element(&rt, band).rect[0];
    assert!((restart - start).abs() < 1., "{restart} vs {start}");
    assert_eq!(ink(&rt), [base, base]);
    rt.pointer_move(0., 0.);
    advance(&mut rt, 0.1);
    rt.set_system_reduced_motion(true);
    rt.pointer_move(x, y);
    advance(&mut rt, 0.3);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(band))
    );
}

fn assert_destination(rt: &Runtime<Workspace>, name: &str) {
    let trigger = element(rt, DESTINATION);
    assert!(trigger.focusable);
    assert!(
        rt.elements().iter().any(|e| {
            !e.exiting
                && e.path.starts_with(&trigger.path)
                && e.visible[2] > 0.0
                && e.visible[3] > 0.0
                && e.text.as_deref() == Some(name)
        }),
        "missing visible destination {name}"
    );
}

fn choose_destination(rt: &mut Runtime<Workspace>, key: &str) {
    click(rt, DESTINATION);
    if rt.find(key).is_none() {
        click(rt, "picker-manage");
    }
    click(rt, key);
}

#[test]
fn recent_project_switches_the_draft_in_place() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    click(&mut rt, "nav-home");
    fill(&mut rt, "home-draft", "Keep this draft");
    let count = live(&rt.state).app.sessions.len();
    rt.update(|s, _| {
        let session = &mut live_mut(s).app.sessions[0];
        session.scope.project = "/worktrees/rune/key-navigation".into();
        session.last_activity = Some(u64::MAX);
    });
    click(&mut rt, DESTINATION);
    let rune = launch_key("/projects/rune");
    assert!(element(&rt, &rune).rect[1] < element(&rt, &launch_key("/projects/caelum")).rect[1]);
    click(&mut rt, &rune);
    assert_destination(&rt, "rune");
    assert!(live(&rt.state).panels.overlay().is_none());
    assert_eq!(live(&rt.state).app.sessions.len(), count);
    assert_eq!(live(&rt.state).home.editor.text, "Keep this draft");
}

#[test]
fn keyboard_destination_search_targets_the_unsent_draft() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    click(&mut rt, "nav-home");
    fill(&mut rt, "home-draft", "Keep this draft");
    let count = live(&rt.state).app.sessions.len();
    click(&mut rt, DESTINATION);
    fill(&mut rt, "launch-search", "key-navigation");
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.home.draft.project.as_deref(),
        Some("/worktrees/rune/key-navigation")
    );
    assert_eq!(live(&rt.state).app.sessions.len(), count);
    assert_eq!(live(&rt.state).home.editor.text, "Keep this draft");
    assert!(live(&rt.state).panels.overlay().is_none());
}

#[test]
fn home_keeps_native_selection_undo_and_both_drafts_across_navigation() {
    let mut rt = live_runtime();
    fill(&mut rt, "live-draft-0", "Session draft");
    click(&mut rt, "nav-home");
    fill(&mut rt, "home-draft", "A café idea");
    rt.update(|s, _| live_mut(s).home.editor.set_selection(2, 7));
    let selection = (
        live(&rt.state).home.editor.anchor,
        live(&rt.state).home.editor.focus,
    );
    show_launcher(&mut rt);
    click(&mut rt, &launch_key("/project"));
    assert_eq!(live(&rt.state).panels.screen, Screen::Home);
    assert_eq!(
        live(&rt.state).app.home.draft.project.as_deref(),
        Some("/project")
    );
    assert!(element(&rt, "home-draft").focused);
    click(&mut rt, "live-session-0");
    assert_eq!(live(&rt.state).drafts[0].text, "Session draft");
    click(&mut rt, "nav-home");
    assert_eq!(live(&rt.state).home.editor.text, "A café idea");
    assert_eq!(
        (
            live(&rt.state).home.editor.anchor,
            live(&rt.state).home.editor.focus
        ),
        selection
    );
    assert!(element(&rt, "home-draft").focused);
    key(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert_eq!(live(&rt.state).home.editor.text, "");
    assert_eq!(live(&rt.state).drafts[0].text, "Session draft");
}

#[test]
fn adding_projects_from_home_keeps_the_unsent_prompt_and_attachments() {
    let mut rt = design_runtime("home-draft", (800., 620.));
    let text = live(&rt.state).home.editor.text.clone();
    click(&mut rt, "composer-add");
    click(&mut rt, "composer-add-projects");
    let l = live(&rt.state);
    let index = l.app.selected.unwrap();
    assert!(l.app.sessions[index].composer_draft());
    assert_eq!(l.drafts[index].text, text);
    assert_eq!(l.app.sessions[index].attachments.len(), 1);
    assert!(rt.find("primary-project").is_some());
    assert!(rt.find("draft-project-/projects/caelum").is_none());
    assert!(l.home.editor.text.is_empty());
}

#[test]
fn home_send_moves_context_into_a_fresh_session_and_focuses_its_editor() {
    let mut rt = design_runtime("home", (1280.0, 1000.0));
    let previous = live(&rt.state).drafts[0].text.clone();
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.home_set_provider(Provider::OpenCode);
        l.app.home.draft.options.model = Some("home-model".into());
        l.app.home.draft.attachments.push(Attachment::new(
            "context.rs".into(),
            "Captured file".into(),
            None,
            false,
        ));
    });
    fill(&mut rt, "home-draft", "Start a fresh task");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    let index = l.app.selected.unwrap();
    assert_eq!(index, 3);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.sessions[index].scope.provider, Provider::OpenCode);
    assert_eq!(
        l.app.sessions[index].options.model.as_deref(),
        Some("home-model")
    );
    assert!(l.app.sessions[index].working());
    assert_eq!(l.drafts[0].text, previous);
    assert!(l.home.editor.text.is_empty());
    assert!(l.app.home.draft.attachments.is_empty());
    assert!(element(&rt, &format!("live-draft-{index}")).focused);
    click(&mut rt, "nav-home");
    assert!(live(&rt.state).home.editor.text.is_empty());
}

#[test]
fn the_first_folder_can_be_chosen_directly_or_cancelled_back_to_the_draft() {
    let mut rt = design_runtime("home-empty", (800., 620.));
    let sessions = live(&rt.state).app.sessions.len();
    fill(&mut rt, "home-draft", "Keep my draft");
    click(&mut rt, "home-open-folder");
    rt.resolve_file_dialog(None).unwrap();
    advance(&mut rt, 0.2);
    assert!(element(&rt, "home-draft").focused);
    assert!(live(&rt.state).app.home.draft.project.is_none());
    rt.paste(" here");
    click(&mut rt, "home-open-folder");
    rt.resolve_file_dialog(Some("/first".into())).unwrap();
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.home.editor.text, "Keep my draft here");
    assert_eq!(l.app.sessions.len(), sessions);
    assert!(l.app.home.opening());
    assert!(rt.find("home-open-folder").is_none());
}

#[test]
fn choosing_a_folder_from_home_preserves_input_and_creates_no_session() {
    let mut rt = design_runtime("home-empty", (800.0, 620.0));
    let count = live(&rt.state).app.sessions.len();
    fill(&mut rt, "home-draft", "An idea before choosing a project");
    assert_destination(&rt, "No project");
    click(&mut rt, DESTINATION);
    assert!(rt.find("launch-general").is_some());
    assert!(rt.find("home-open-folder").is_none());
    click(&mut rt, "launch-open-folder");
    assert!(rt.file_dialog().is_some());
    rt.resolve_file_dialog(None).unwrap();
    advance(&mut rt, 0.2);
    assert_eq!(
        live(&rt.state).home.editor.text,
        "An idea before choosing a project"
    );
    assert_eq!(live(&rt.state).app.sessions.len(), count);
    assert_eq!(live(&rt.state).panels.screen, Screen::Home);
    assert!(crate::palette::destinations::picker_shown(live(&rt.state)));
    click(&mut rt, "picker-manage");
    click(&mut rt, "launch-open-folder");
    rt.resolve_file_dialog(Some("/chosen".into())).unwrap();
    advance(&mut rt, 0.2);
    let opening = |e: &ElementInfo| {
        !e.exiting && e.role == "status" && e.label.as_deref() == Some("Opening project…")
    };
    assert!(rt.elements().iter().any(opening));
    rt.update(|s, _| {
        let l = live_mut(s);
        let id = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Open(_)))
            .unwrap()
            .0;
        l.apply(Event::Completed(
            id,
            Ok(Reply::Project(caelum_protocol::ProjectInfo {
                name: "Chosen".into(),
                path: "/chosen".into(),
            })),
        ));
    });
    advance(&mut rt, 0.2);
    assert!(!rt.elements().iter().any(opening));
    assert_eq!(
        live(&rt.state).app.home.draft.project.as_deref(),
        Some("/chosen")
    );
    assert_eq!(live(&rt.state).app.sessions.len(), count);
    assert_destination(&rt, "Chosen");
    assert_eq!(
        live(&rt.state).home.editor.text,
        "An idea before choosing a project"
    );
}

#[test]
fn empty_home_picker_supports_the_folder_shortcut_arrows_and_projectless_chat() {
    let mut rt = design_runtime("home-empty", (800., 620.));
    fill(&mut rt, "home-draft", "Draft for a chat");
    click(&mut rt, DESTINATION);
    key(
        &mut rt,
        Key::Command('o'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    rt.resolve_file_dialog(None).unwrap();
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    rt.resolve_file_dialog(None).unwrap();
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Up, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert!(l.panels.overlay().is_none());
    assert!(l.app.home.draft.project.is_none());
    assert_eq!(l.home.editor.text, "Draft for a chat");
    assert!(element(&rt, "home-draft").focused);
}

#[test]
fn late_folder_results_cannot_replace_the_chosen_destination() {
    let mut rt = design_runtime("home", (800.0, 620.0));
    fill(&mut rt, "home-draft", "Keep this draft");
    choose_destination(&mut rt, "launch-open-folder");
    click(
        &mut rt,
        &crate::code_view::source_key("/projects/caelum", "launch"),
    );
    rt.resolve_file_dialog(Some("/late-dialog".into())).unwrap();
    advance(&mut rt, 0.2);
    assert_destination(&rt, "caelum");
    assert!(!live(&rt.state).app.home.opening());

    choose_destination(&mut rt, "launch-open-folder");
    rt.resolve_file_dialog(Some("/late-open".into())).unwrap();
    advance(&mut rt, 0.2);
    assert!(live(&rt.state).app.home.opening());
    choose_destination(&mut rt, "launch-general");
    rt.update(|s, _| {
        let l = live_mut(s);
        let id = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, c)| {
                matches!(c, Command::Open(ref path) if path == "/late-open").then_some(id)
            })
            .unwrap();
        l.apply(Event::Completed(
            id,
            Ok(Reply::Project(caelum_protocol::ProjectInfo {
                name: "Late".into(),
                path: "/late-open".into(),
            })),
        ));
    });
    advance(&mut rt, 0.2);
    assert_destination(&rt, "No project");
    assert_eq!(live(&rt.state).home.editor.text, "Keep this draft");
    assert!(element(&rt, "home-draft").focused);
}

#[test]
fn sending_to_a_missing_home_checkout_reopens_the_draft_destination_picker() {
    let mut rt = design_runtime("home-draft", (800., 620.));
    rt.update(|s, _| live_mut(s).app.home.draft.project = Some("/missing".into()));
    fill(&mut rt, "home-draft", "Keep this idea");
    click(&mut rt, "home-send");
    assert!(rt.find("project-picker").is_some());
    click(&mut rt, "launch-general");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Home);
    assert_eq!(l.home.editor.text, "Keep this idea");
    assert_eq!(l.app.home.draft.attachments.len(), 1);
}

#[test]
fn home_error_notice_prioritizes_draft_then_persistence_then_workspace_errors() {
    let mut rt = design_runtime("home-empty", (800.0, 620.0));
    let assert_notice = |rt: &mut Runtime<Workspace>, expected: &str| {
        advance(rt, 0.2);
        let elements = rt.elements();
        let alerts: Vec<_> = elements
            .iter()
            .filter(|e| e.path.contains("home-content") && e.role == "alert")
            .collect();
        assert_eq!(alerts.len(), 1);
        assert!(elements.iter().any(|e| {
            e.path.starts_with(&alerts[0].path) && e.text.as_deref() == Some(expected)
        }));
    };
    rt.update(|s, _| live_mut(s).app.error = Some("Workspace unavailable".into()));
    assert_notice(&mut rt, "Workspace unavailable");
    rt.update(|s, _| {
        live_mut(s)
            .app
            .store_unavailable("Store unavailable".into())
    });
    assert_notice(&mut rt, "Store unavailable");
    rt.update(|s, _| live_mut(s).app.home_attach_file("notes.txt".into()));
    assert_notice(&mut rt, "Choose a project before attaching files");
}

#[test]
fn home_background_uses_the_selected_theme_base_in_both_modes() {
    let mut rt = design_runtime("home", (800.0, 620.0));
    for mode in ["light", "dark"] {
        rt.update(|s, _| {
            let p = &mut live_mut(s).app.preferences;
            p.theme = mode.into();
            p.theme_family = "nord".into();
        });
        advance(&mut rt, 0.8);
        let kit = crate::theme::appearance(mode == "dark", "nord", "theme");
        assert_eq!(element(&rt, "home-background").fill, kit.c.bg_base);
    }
}

#[test]
fn general_chat_starts_from_home_and_attaches_to_a_project_from_heading() {
    let mut rt = design_runtime("home", (1280.0, 900.0));
    fill(&mut rt, "home-draft", "Quick general question");
    assert_destination(&rt, "caelum");
    choose_destination(&mut rt, "launch-general");
    assert_destination(&rt, "No project");
    assert_eq!(
        element(&rt, "sidebar-project-name").text.as_deref(),
        Some("caelum")
    );
    click(&mut rt, "home-send");
    advance(&mut rt, 0.2);

    let index = live(&rt.state).app.selected.unwrap();
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    assert!(live(&rt.state).app.sessions[index].unbound);
    assert_eq!(
        element(&rt, "new-session").label.as_deref(),
        Some("New chat")
    );
    assert!(rt.find("open-launcher").is_none());
    assert!(rt.find("attach-project").is_some());

    // Complete the initial Start command so the session is idle and can be attached to an open project.
    let target = live(&rt.state).app.projects[0].path.clone();
    rt.update(|s, _| {
        let l = live_mut(s);
        let start_id = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Start(_, _)))
            .expect("expected Start command")
            .0;
        let scope = l.app.sessions[index].scope.clone();
        l.apply(Event::Completed(
            start_id,
            Ok(Reply::Session(caelum_core::application::Summary {
                key: caelum_core::application::SessionKey {
                    scope,
                    id: "general-1".into(),
                },
                title: "Quick general question".into(),
                updated_at: None,
                working: false,
                parent_id: None,
                options: Default::default(),
            })),
        ));
        if let Some((send_id, _)) = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Send(..)))
        {
            l.apply(Event::Completed(send_id, Ok(Reply::Done)));
        }
        l.app.sessions[index].conversation.set_working(false);
    });
    advance(&mut rt, 0.2);

    click(&mut rt, "attach-project");
    assert!(rt.find("attach-project-menu").is_some());
    click(&mut rt, &format!("attach-project-{target}"));
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    assert!(!l.app.sessions[index].unbound);
    assert_eq!(l.app.sessions[index].scope.project, target);
    assert_eq!(
        element(&rt, "sidebar-project-name").text.as_deref(),
        Some("caelum")
    );
    assert!(rt.find("attach-project").is_none());

    click(&mut rt, "nav-home");
    assert_destination(&rt, "No project");
    assert!(rt.find(&format!("live-session-{index}")).is_some());

    rt.update(|s, _| live_mut(s).app.preferences.session_scope = SessionScope::CurrentProject);
    advance(&mut rt, 0.2);
    assert!(rt.find(&format!("live-session-{index}")).is_some());

    choose_destination(&mut rt, &crate::code_view::source_key(&target, "launch"));
    assert_destination(&rt, "caelum");
    assert!(rt.find(&format!("live-session-{index}")).is_some());
    click(&mut rt, &format!("live-session-{index}"));
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    assert_eq!(live(&rt.state).app.selected, Some(index));
}

#[test]
fn the_launcher_can_target_a_home_draft_to_an_exact_worktree() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (1280., 1000.));
    click(&mut rt, "nav-home");
    fill(&mut rt, "home-draft", "A draft for the worktree");
    let count = live(&rt.state).app.sessions.len();
    for (path, name) in [
        ("/projects/caelum-native", "caelum / caelum-native"),
        ("/worktrees/rune/key-navigation", "rune / key-navigation"),
    ] {
        click(&mut rt, DESTINATION);
        fill(&mut rt, "launch-search", path.rsplit('/').next().unwrap());
        let key = launch_key(path);
        reveal(&mut rt, &key);
        click(&mut rt, &key);
        assert_destination(&rt, name);
        let l = live(&rt.state);
        assert_eq!(l.app.home.draft.project.as_deref(), Some(path));
        assert_eq!(l.panels.screen, Screen::Home);
        assert!(
            l.panels.overlay().is_none() && l.app.selected.is_none(),
            "overlay {:?} selected {:?}",
            l.panels.overlay(),
            l.app.selected
        );
        assert_eq!(l.app.sessions.len(), count);
        assert_eq!(l.home.editor.text, "A draft for the worktree");
        assert!(element(&rt, "home-draft").focused);
    }
}

#[test]
fn an_open_worktree_without_a_managed_marker_remains_a_destination_after_discovery() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    click(&mut rt, "nav-home");
    let path = "/scratch/external-review";
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.projects.push(caelum_protocol::ProjectInfo {
            path: path.into(),
            name: "external-review".into(),
        });
        app.project_roots
            .insert(path.into(), "/projects/caelum".into());
    });
    click(&mut rt, DESTINATION);
    fill(&mut rt, "launch-search", "external-review");
    click(&mut rt, &crate::code_view::source_key(path, "launch"));
    assert_destination(&rt, "caelum / external-review");
    assert_eq!(
        live(&rt.state).app.home.draft.project.as_deref(),
        Some(path)
    );
}

#[test]
fn a_saved_worktree_can_be_selected_before_discovery_and_replaced_after_closing_it() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    click(&mut rt, "nav-home");
    let path = "/worktrees/rune/key-navigation";
    rt.update(|s, _| {
        live_mut(s)
            .app
            .services
            .checkouts
            .get_mut("/projects/rune")
            .unwrap()
            .worktrees = None;
    });
    click(&mut rt, DESTINATION);
    fill(&mut rt, "launch-search", "key-navigation");
    let target = launch_key(path);
    assert!(
        element(&rt, &target)
            .description
            .unwrap()
            .contains("Saved checkout")
    );
    click(&mut rt, &target);
    fill(&mut rt, "home-draft", "Save my work");
    assert_destination(&rt, "rune / key-navigation");
    click(&mut rt, DESTINATION);
    let close = launch_key("/projects/rune");
    reveal(&mut rt, &close);
    secondary(&mut rt, &close);
    choose_context(&mut rt, "Close project");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert_destination(&rt, "Unavailable: rune / key-navigation");
    choose_destination(&mut rt, "launch-general");
    assert_destination(&rt, "No project");
    assert_eq!(live(&rt.state).home.editor.text, "Save my work");
    assert!(element(&rt, "home-draft").focused);
}

#[test]
fn home_model_picker_writes_home_options_without_changing_an_existing_session() {
    let mut rt = design_runtime("home", (1280.0, 1000.0));
    let options = live(&rt.state).app.sessions[0].options.clone();
    click(&mut rt, "home-model-trigger");
    fill(&mut rt, "model-search", "Test model");
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.home.draft.options.model.as_deref(),
        Some("Test model")
    );
    assert_eq!(live(&rt.state).app.sessions[0].options, options);
    assert!(element(&rt, "home-draft").focused);
}

#[test]
fn fresh_launch_restores_home_without_background_results_stealing_navigation() {
    let saved = crate::evaluation::design()
        .live
        .as_ref()
        .unwrap()
        .app
        .snapshot();
    let mut s = crate::home::workspace(None);
    let l = live_mut(&mut s);
    l.app.enable_store("/unused-home-test".into());
    let id = l.app.commands()[0].0;
    let mut saved = saved;
    saved.home.text = "Saved home draft".into();
    l.apply(Event::Completed(
        id,
        Ok(Reply::Snapshot(Some(Box::new(saved)))),
    ));
    assert_eq!(l.panels.screen, Screen::Home);
    assert_eq!(l.home.editor.text, "Saved home draft");
    assert_eq!(s.title(), "Home");
    assert_eq!(
        crate::home::workspace(Some("/explicit".into()))
            .live
            .unwrap()
            .panels
            .screen,
        Screen::Conversation
    );
}

fn artwork(s: &Workspace) -> std::cell::Ref<'_, crate::home::Background> {
    std::cell::Ref::map(live(s).home.background.borrow(), |bg| bg.as_ref().unwrap())
}

#[test]
fn home_layout_fits_compact_and_large_windows_and_settles_when_idle() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        for scene in ["home", "home-empty", "home-draft"] {
            let app = spec();
            let mut state = crate::evaluation::design();
            assert!(crate::home::scene(&mut state, scene));
            let (send, receive) = std::sync::mpsc::channel();
            live_mut(&mut state).media = crate::media::State::new(std::sync::Arc::new(move || {
                let _ = send.send(());
            }));
            let mut rt = Runtime::new(state, app.view, size, Env::new(true, 1.0));
            rt.poll = app.poll;
            advance(&mut rt, 0.4);

            receive
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("Home artwork must notify completion");
            advance(&mut rt, 1.0);
            for key in [
                DESTINATION,
                "home-composer",
                "home-editor",
                "home-send",
                "home-model-trigger",
                "composer-target",
            ] {
                let e = element(&rt, key);
                assert!(
                    e.rect
                        .iter()
                        .zip(e.visible)
                        .all(|(a, b)| (*a - b).abs() < 1.0),
                    "{scene} {size:?} {key}: {e:?}"
                );
            }
            assert!(element(&rt, "home-composer").rect[2] <= 640.1);
            assert!(rt.find("agent-trigger").is_none());
            assert!(rt.find("message-composer").is_none());
            let commits = rt.stats.commits;
            let image = artwork(&rt.state).image.id();
            advance(&mut rt, 1.0);
            assert_eq!(rt.stats.commits, commits, "{scene} {size:?}");
            assert_eq!(artwork(&rt.state).image.id(), image);
            assert!(
                receive.try_recv().is_err(),
                "only decode the active artwork"
            );
        }
    }
}

#[test]
fn background_streaming_on_home_updates_sessions_without_rebuilding_or_taking_focus() {
    let mut rt = design_runtime("home", (1280.0, 1000.0));
    fill(&mut rt, "home-draft", "Keep writing here");
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[0].remote_id = Some("background".into());
        l.app.sessions[0].conversation.set_working(true);
        l.app.sessions[0].last_activity = Some(1);
    });
    advance(&mut rt, 0.3);
    let l = live_mut(&mut rt.state);
    let delta = || {
        Event::Codex(caelum_protocol::CodexEvent {
            project_path: "/projects/caelum".into(),
            method: "item/agentMessage/delta".into(),
            params: serde_json::json!({"threadId":"background","itemId":"background-answer","delta":"More output","_created":1}),
            request_id: None,
        })
    };
    l.apply_events([delta()]);
    assert!(!l.apply_events([delta(), delta()]));
    assert_eq!(l.panels.screen, Screen::Home);
    assert_eq!(l.home.editor.text, "Keep writing here");
    assert!(l.home.editor.focused);
    assert!(
        l.app.sessions[0]
            .conversation
            .entries
            .iter()
            .any(|e| e.text.contains("More outputMore outputMore output"))
    );
}

#[test]
fn home_editor_restores_long_draft_scroll_after_navigation() {
    let mut rt = design_runtime("home", (1280.0, 1000.0));
    fill(
        &mut rt,
        "home-draft",
        &"An independent café draft\n".repeat(80),
    );
    rt.update(|_, tx| tx.scroll_to_y("home-editor", 240.0));
    advance(&mut rt, 0.3);
    let offset = element(&rt, "home-editor").rect[1] - element(&rt, "home-draft").rect[1];
    assert!(offset > 200.0);
    let project = live(&rt.state).app.sessions[0].scope.project.clone();
    choose_destination(&mut rt, &crate::code_view::source_key(&project, "launch"));
    click(&mut rt, "live-session-0");
    click(&mut rt, "nav-home");
    advance(&mut rt, 0.3);
    let restored = element(&rt, "home-editor").rect[1] - element(&rt, "home-draft").rect[1];
    assert!((offset - restored).abs() < 1.0, "{offset} -> {restored}");
}

#[test]
fn home_background_presets_decode_swap_and_persist() {
    let mut rt = design_runtime("home", (1280.0, 1000.0));
    assert_eq!(artwork(&rt.state).id, crate::home::backgrounds::DEFAULT);
    assert!(rt.find("home-ascii").is_some());

    for preset in crate::home::backgrounds::PRESETS {
        rt.update(|s, _| {
            live_mut(s).app.preferences.home_background = preset.id.into();
        });
        advance(&mut rt, 0.2);
        let bg = artwork(&rt.state);
        assert_eq!(bg.id, preset.id);
        bg.image
            .wait()
            .unwrap_or_else(|e| panic!("{}: {e}", preset.id));
        assert_eq!(
            rt.find("home-ascii").is_some(),
            preset.id == crate::home::backgrounds::DEFAULT
        );
    }

    rt.update(|s, _| {
        live_mut(s).app.preferences.home_background = "unknown-preset".into();
    });
    advance(&mut rt, 0.2);
    assert_eq!(artwork(&rt.state).id, crate::home::backgrounds::DEFAULT);

    rt.update(|s, _| {
        live_mut(s).app.preferences.home_background = "starry-columns".into();
    });
    let snapshot: caelum_core::application::Snapshot =
        serde_json::from_slice(&serde_json::to_vec(&live(&rt.state).app.snapshot()).unwrap())
            .unwrap();
    assert_eq!(snapshot.preferences.home_background, "starry-columns");
}

#[test]
fn home_canvas_is_inset_and_rounded_against_shell_chrome() {
    let mut rt = design_runtime("home", (1280.0, 900.0));
    let sidebar = element(&rt, "sidebar-pane").rect[2];
    for left in [sidebar, 8.] {
        let frame = element(&rt, "workspace-canvas");
        let home = element(&rt, "home-canvas");
        let [x, y, w, h] = frame.rect;
        assert_eq!(x, left);
        assert_eq!(x + w, 1280. - 8.);
        assert_eq!(y + h, 900. - 8.);
        assert_eq!(frame.radius, 10.);
        assert_eq!(home.rect, [x + 1., y + 1., w - 2., h - 2.]);
        assert_eq!(home.border_color, None);
        assert_eq!(home.radius, 0.);
        assert!(rt.find("sidebar-divider").is_none());
        click(&mut rt, "sidebar-toggle");
        advance(&mut rt, 0.8);
    }
}

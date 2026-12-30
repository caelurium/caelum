use super::*;

fn workspace_dir() -> tempfile::TempDir {
    // A real load initializes SQLite metadata before waking the UI. Keep
    // unrelated disk flushes on shared Linux builders out of that deadline.
    #[cfg(target_os = "linux")]
    if let Ok(dir) = tempfile::tempdir_in("/dev/shm") {
        return dir;
    }
    tempfile::tempdir().unwrap()
}

#[test]
fn projects_folder_dialog_uses_the_project_default_instead_of_the_launcher_choice() {
    use crate::live::{live, live_mut};
    use caelum_core::application::{Command, Event, Provider, Reply};

    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app
            .set_installed_providers(vec![Provider::Codex, Provider::OpenCode]);
        l.app.preferences.default_provider = Provider::OpenCode;
        l.panels.launch_provider = Provider::Codex;
    });
    click(&mut rt, "open-launcher");
    click(&mut rt, "picker-manage");
    click(&mut rt, "launch-open-folder");
    rt.resolve_file_dialog(Some("/chosen".into())).unwrap();
    advance(&mut rt, 0.2);
    rt.update(|s, _| {
        let l = live_mut(s);
        assert!(l.panels.palette().is_none());
        let (id, _) = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Open(path) if path == "/chosen"))
            .unwrap();
        l.apply(Event::Completed(
            id,
            Ok(Reply::Project(caelum_protocol::ProjectInfo {
                name: "Chosen".into(),
                path: "/chosen".into(),
            })),
        ));
    });
    let app = &live(&rt.state).app;
    let scope = &app.sessions[app.selected.unwrap()].scope;
    assert_eq!(scope.project, "/chosen");
    assert_eq!(scope.provider, Provider::OpenCode);
}

#[test]
fn an_export_dialog_cannot_write_a_later_workspace_preview() {
    let mut rt = design_runtime("about", (800., 620.));
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("export.json");
    reveal(&mut rt, "workspace-recovery");
    click(&mut rt, "workspace-recovery");
    reveal(&mut rt, "recovery-export");
    click(&mut rt, "recovery-export");
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app.sessions[0].draft = "Later preview".into();
        crate::live::recovery::open(l);
    });
    rt.resolve_file_dialog(Some(path.clone())).unwrap();
    advance(&mut rt, 0.1);
    assert!(!path.exists());
    reveal(&mut rt, "recovery-export");
    click(&mut rt, "recovery-export");
    rt.resolve_file_dialog(Some(path.clone())).unwrap();
    advance(&mut rt, 0.1);
    let preview = caelum_core::application::RecoveryPreview::read(&path).unwrap();
    assert_eq!(preview.snapshot().sessions[0].draft, "Later preview");
}

#[test]
fn failed_startup_previews_and_recovers_under_one_lock_without_starting_automations() {
    use caelum_core::application::{Provider, Scope, Store, Workspace as Application};
    use std::{
        fs,
        sync::{Arc, mpsc},
        time::Duration,
    };

    let temp = workspace_dir();
    let store = Store(temp.path().join("isolated.json"));
    let mut original = Application::default();
    let i = original.new_session(Scope {
        provider: Provider::OpenCode,
        project: "/missing-volume/checkout".into(),
    });
    original.sessions[i].draft = "unsent after crash".into();
    original.home.draft.text = "home after crash".into();
    store.save(&original.snapshot()).unwrap();
    fs::write(&store.0, b"{").unwrap();
    let (send, wakes) = mpsc::channel();
    let mut state = Workspace::live(None);
    state.live.as_mut().unwrap().start(
        store.clone(),
        Arc::new(move || {
            let _ = send.send(());
        }),
    );
    let app = spec();
    let mut rt = Runtime::new(state, app.view, (800., 620.), Env::new(true, 1.0));
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    advance(&mut rt, 0.1);
    while rt.find("recovery-restore").is_none() {
        wakes
            .recv_timeout(Duration::from_secs(10))
            .expect("preview wake");
        advance(&mut rt, 0.1);
    }
    assert!(rt.find("recovery-import").is_some());
    assert!(rt.find("recovery-export").is_some());
    assert!(rt.find("recovery-locate-0").is_some());
    assert!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .automations
            .service()
            .is_none()
    );
    assert_eq!(fs::read(&store.0).unwrap(), b"{");
    assert!(store.lock().is_err());
    reveal(&mut rt, "recovery-restore");
    click(&mut rt, "recovery-restore");
    while !rt.state.live.as_ref().unwrap().app.restored() {
        wakes
            .recv_timeout(Duration::from_secs(10))
            .expect("reload wake");
        advance(&mut rt, 0.1);
    }
    let l = rt.state.live.as_ref().unwrap();
    assert!(l.automations.service().is_none());
    assert!(store.lock().is_err());
    assert_eq!(l.drafts[i].text, "unsent after crash");
    assert_eq!(l.home.editor.text, "home after crash");
    drop(rt);
    assert!(store.lock().is_ok());
    let saved = store.load().unwrap().unwrap();
    assert_eq!(saved.sessions[i].draft, "unsent after crash");
    assert!(!saved.recovered);
}

#[test]
fn closing_projects_preserves_drafts_and_keeps_navigation_usable() {
    use caelum_core::application::{Command, Event, Reply};
    let mut rt = design_runtime("sidebar-projects", (800.0, 620.0));
    fill(&mut rt, "live-draft-0", "Retain this project draft café");
    for path in ["/projects/rune", "/projects/caelum"] {
        show_launcher(&mut rt);
        click(&mut rt, &launch_key(path));
    }
    let close = |rt: &mut Runtime<Workspace>, path: &str| {
        show_launcher(rt);
        let project = launch_key(path);
        reveal(rt, &project);
        secondary(rt, &project);
        choose_context(rt, "Close project");
        key(rt, Key::Escape, Mods::default());
        advance(rt, 0.4);
    };
    let selected = rt.state.live.as_ref().unwrap().app.selected;
    close(&mut rt, "/projects/rune");
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, selected);
    close(&mut rt, "/projects/caelum");
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.open_project("/projects/caelum".into());
        let open = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Open(_)))
            .unwrap()
            .0;
        l.apply(Event::Completed(
            open,
            Ok(Reply::Project(caelum_protocol::ProjectInfo {
                path: "/projects/caelum".into(),
                name: "caelum".into(),
            })),
        ));
    });
    advance(&mut rt, 0.4);
    assert!(rt.state.live.as_ref().unwrap().app.selected.is_some());
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Retain this project draft café"
    );
    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "no-such-session-xyz");
    assert!(rt.find("live-session-0").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    for path in ["/projects/website", "/projects/tools", "/projects/caelum"] {
        close(&mut rt, path);
    }
    assert!(rt.state.live.as_ref().unwrap().app.selected.is_none());
    assert!(rt.find("welcome-open").is_some());
    assert!(rt.find("message-composer").is_none());
}

#[test]
fn desktop_shutdown_saves_the_latest_editor_and_releases_the_workspace_lock() {
    use caelum_core::application::{Provider, Scope, Store, Workspace as Application};
    use std::{
        sync::{Arc, mpsc},
        time::Duration,
    };
    let temp = workspace_dir();
    let directory = temp.path().join("shutdown");
    let store = Store(directory.join("workspace.json"));
    let mut app = Application::default();
    app.new_session(Scope {
        project: "/project".into(),
        provider: Provider::Codex,
    });
    let mut saved = app.snapshot();
    saved.selected = None;
    saved.sessions[0].draft = "saved draft".into();
    store.save(&saved).unwrap();
    let (send, receive) = mpsc::channel();
    let mut live = crate::live::Live::new(None);
    live.start(
        store.clone(),
        Arc::new(move || {
            let _ = send.send(());
        }),
    );
    assert!(store.lock().is_err());
    live.poll(&mut rune::Tx::default());
    while !live.app.restored() {
        if let Some(error) = live.app.persistence_error() {
            panic!("workspace load failed: {error}");
        }
        receive
            .recv_timeout(Duration::from_secs(5))
            .expect("workspace load wakes the UI");
        live.poll(&mut rune::Tx::default());
    }
    assert_eq!(live.drafts[0].text, "saved draft");
    live.drafts[0].text = "older in-flight save".into();
    live.poll(&mut rune::Tx::default());
    live.drafts[0].text = "latest edit before quit".into();
    live.home.editor.text = "Latest Home draft before quit".into();
    drop(live);
    let restored = store.load().unwrap().unwrap();
    assert_eq!(restored.home.text, "Latest Home draft before quit");
    assert_eq!(restored.sessions[0].draft, "latest edit before quit");
    assert!(store.lock().is_ok());
    temp.close().unwrap();
}

#[test]
fn project_links_wait_for_restore_and_keep_drafts_when_the_app_is_running() {
    use caelum_core::application::{
        Command, Event, Provider, Reply, Scope, Workspace as Application,
    };
    let mut original = Application::default();
    original.projects.push(caelum_protocol::ProjectInfo {
        name: "Original".into(),
        path: "/original".into(),
    });
    original.new_session(Scope {
        project: "/original".into(),
        provider: Provider::Codex,
    });
    original.sessions[0].draft = "restored draft".into();
    let mut state = Workspace::live(None);
    state
        .live
        .as_mut()
        .unwrap()
        .app
        .enable_store("/unused-link-test/workspace.json".into());
    let url = caelum_core::desktop::project_url(std::path::Path::new("/next café")).unwrap();
    crate::lifecycle::open_url(&mut state, &url, &mut rune::Tx::default());
    let live = state.live.as_mut().unwrap();
    let commands = live.app.commands();
    assert_eq!(commands.len(), 1);
    assert!(matches!(commands[0].1, Command::Load(_)));
    live.app.apply(Event::Completed(
        commands[0].0,
        Ok(Reply::Snapshot(Some(Box::new(original.snapshot())))),
    ));
    live.poll(&mut rune::Tx::default());
    let mut commands = live.app.commands();
    if let Some((save, _)) = commands
        .iter()
        .find(|(_, c)| matches!(c, Command::Save(..)))
    {
        live.app.apply(Event::Completed(*save, Ok(Reply::Done)));
        commands = live.app.commands();
    }
    let open = commands
        .iter()
        .find(|(_, c)| matches!(c, Command::Open(path) if path == "/next café"))
        .unwrap()
        .0;
    live.app.apply(Event::Completed(
        open,
        Ok(Reply::Project(caelum_protocol::ProjectInfo {
            name: "Next".into(),
            path: "/next café".into(),
        })),
    ));
    live.poll(&mut rune::Tx::default());
    assert_eq!(live.drafts[0].text, "restored draft");
    assert_eq!(live.app.active_project.as_deref(), Some("/next café"));
    live.drafts[1].text = "draft in the running app".into();
    let original_url =
        caelum_core::desktop::project_url(std::path::Path::new("/original")).unwrap();
    crate::lifecycle::open_url(&mut state, &original_url, &mut rune::Tx::default());
    let live = state.live.as_mut().unwrap();
    live.poll(&mut rune::Tx::default());
    assert_eq!(live.drafts[1].text, "draft in the running app");
    crate::lifecycle::open_url(
        &mut state,
        "caelum://open?path=relative",
        &mut rune::Tx::default(),
    );
    assert!(state.live.as_ref().unwrap().app.error.is_some());

    let live = state.live.as_mut().unwrap();
    live.app = Application::default();
    live.drafts.clear();
}

#[test]
fn project_url_wakes_an_idle_app_to_process_the_open_request() {
    use caelum_core::application::Store;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let temp = workspace_dir();
    let directory = temp.path().join("project-url");
    let wake_count = Arc::new(AtomicUsize::new(0));
    let mut state = Workspace::live(None);
    state
        .live
        .as_mut()
        .unwrap()
        .start(Store(directory.join("workspace.json")), {
            let wake_count = Arc::clone(&wake_count);
            Arc::new(move || {
                wake_count.fetch_add(1, Ordering::SeqCst);
            })
        });
    let before = wake_count.load(Ordering::SeqCst);
    let url = caelum_core::desktop::project_url(std::path::Path::new("/next-project")).unwrap();

    crate::lifecycle::open_url(&mut state, &url, &mut rune::Tx::default());

    assert!(wake_count.load(Ordering::SeqCst) > before);
    drop(state);
    temp.close().unwrap();
}

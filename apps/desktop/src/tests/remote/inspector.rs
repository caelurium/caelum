use super::*;
use crate::live::live_mut;
use caelum_core::application::Task;

fn listing(entries: &[(&str, &str)]) -> caelum_protocol::ProjectDirectoryListing {
    serde_json::from_value(serde_json::json!({
        "path":"",
        "entries":entries
            .iter()
            .map(|(name, path)| serde_json::json!({
                "name":name,
                "path":path,
                "kind":"file",
                "sizeBytes":12
            }))
            .collect::<Vec<_>>(),
        "total":entries.len(),
        "nextOffset":null
    }))
    .unwrap()
}

#[test]
fn attaching_on_home_uses_the_ssh_provider_checkout_and_drops_late_reads() {
    let mut rt = design_runtime("files-tree", (800., 620.));
    let project = {
        let l = live_mut(&mut rt.state);
        let host = l
            .app
            .save_ssh_machine(None, "Dev", "dev@host", None)
            .unwrap();
        let id = l
            .app
            .register_ssh_checkout(&host, "/srv/app", Provider::OpenCode)
            .unwrap();
        let lane = format!("{id}/opencode");
        let target = l.app.remote.saved.checkouts[&id].native_target().unwrap();
        l.native.fixture(&lane, target, false);
        caelum_core::remote::native::project_key(&lane)
    };
    rt.update(|s, _| {
        crate::home::open(s);
        let l = live_mut(s);
        l.app.home_select_project(project.clone());
        l.app.commands();
    });
    advance(&mut rt, 0.3);
    click(&mut rt, "composer-add");
    click(&mut rt, "composer-attach-file");
    let (request, _) = live_mut(&mut rt.state).app.commands().into_iter().find(|(_, cmd)| {
        matches!(cmd, Command::Task(Task::Directory { project: p, .. }) if p == &project)
    }).expect("read the SSH directory");
    rt.update(|s, _| {
        live_mut(s).app.apply(Event::Completed(
            request,
            Ok(Reply::Task(caelum_core::application::TaskReply::Directory(
                listing(&[("remote.rs", "remote.rs")]),
            ))),
        ));
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("file-tree-src/main.rs").is_none());
    secondary(&mut rt, "file-tree-remote.rs");
    choose_context(&mut rt, "Add to prompt");
    let app = &mut live_mut(&mut rt.state).app;
    assert_eq!(app.home.attaching, 1);
    let (request, _) = app.commands().into_iter().find(|(_, cmd)| {
        matches!(cmd, Command::Task(Task::File { project: p, path }) if p == &project && path == "remote.rs")
    }).expect("read the file from the same SSH checkout");
    app.home_select_general();
    app.apply(Event::Completed(request, Err("late read".into())));
    assert_eq!(app.home.attaching, 0);
    assert!(app.home.error.is_none());
    assert!(app.home.draft.attachments.is_empty());
}

fn boat_runtime(size: (f32, f32), dark: bool) -> Runtime<Workspace> {
    let app = spec();
    let mut state = crate::evaluation::design();
    crate::remote::scene(&mut state, "remote-changes");
    {
        let l = live_mut(&mut state);
        l.app.active_project = Some("/projects/caelum".into());
        l.app
            .services
            .checkouts
            .entry("/projects/caelum".into())
            .or_default()
            .directories
            .insert("".into(), listing(&[("local-only.rs", "local-only.rs")]));
    }
    let mut rt = Runtime::new(state, app.view, size, Env::new(!dark, 1.0));
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    advance(&mut rt, 0.4);
    rt
}

fn has_text(rt: &Runtime<Workspace>, text: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref() == Some(text) && e.visible[3] > 0.0)
}

#[test]
fn boat_inspector_tabs_keep_remote_controls_and_block_local_fallbacks() {
    for size in [(1280.0, 1000.0), (800.0, 620.0)] {
        for dark in [false, true] {
            let mut rt = boat_runtime(size, dark);
            rt.update(|s, _| {
                live_mut(s).app.commands();
            });
            for tab in ["nav-files", "nav-changes"] {
                let tab = element(&rt, tab);
                assert!(
                    tab.visible[2] >= tab.rect[2] - 1.0,
                    "{size:?} dark={dark} {tab:?}"
                );
            }
            assert_eq!(
                rt.elements()
                    .iter()
                    .filter(|e| !e.exiting && e.key.as_deref() == Some("inspector-panel"))
                    .count(),
                1
            );
            assert_eq!(
                rt.elements()
                    .iter()
                    .filter(|e| !e.exiting && e.key.as_deref() == Some("close-inspector"))
                    .count(),
                1,
                "remote tabs must not duplicate the close control"
            );

            click(&mut rt, "nav-files");
            assert!(rt.find("file-tree-local-only.rs").is_none());
            assert!(has_text(&rt, "Files unavailable"), "{size:?} dark={dark}");

            assert!(
                rt.find("terminal-pane").is_none(),
                "a closed terminal pane leaves the remote inspector untouched"
            );

            for _ in 0..2 {
                click(&mut rt, "nav-changes");
                for key in [
                    "remote-commit-message-checkout-example",
                    "remote-commit",
                    "remote-push",
                ] {
                    let control = element(&rt, key);
                    assert!(
                        control.visible[3] >= control.rect[3] - 1.0,
                        "{size:?} dark={dark} {key}: {control:?}"
                    );
                }
                click(&mut rt, "nav-files");
            }

            click(&mut rt, "nav-changes");
            advance(&mut rt, 0.3);
            let refresh = element(&rt, "refresh-remote-changes");
            assert!(
                refresh.visible[2] >= refresh.rect[2] - 1.0,
                "{size:?} dark={dark} refresh clipped: {refresh:?}"
            );
            click(&mut rt, "refresh-remote-changes");
            let live = live_mut(&mut rt.state);
            let commands = live.app.commands();
            assert!(
                commands.iter().any(|(_, command)| matches!(
                    command,
                    Command::Remote(caelum_core::remote::Operation::Git(
                        target,
                        caelum_core::remote::GitAction::Read
                    )) if target.machine.id == "vm-example"
                )),
                "{size:?} dark={dark}"
            );
        }
    }
}

#[test]
fn boat_files_use_the_selected_vm_tree_when_the_vm_supports_browsing() {
    let mut rt = boat_runtime((800.0, 620.0), true);
    let project = caelum_core::remote::native::project_key("checkout-example");
    rt.update(|s, _| {
        live_mut(s)
            .app
            .services
            .checkouts
            .entry(project.clone())
            .or_default()
            .directories
            .insert("".into(), listing(&[("vm-only.rs", "vm-only.rs")]));
    });
    click(&mut rt, "nav-files");
    assert!(rt.find("file-tree-vm-only.rs").is_some());
    assert!(rt.find("file-tree-local-only.rs").is_none());
    click(&mut rt, "file-tree-vm-only.rs");
    let (request, _) = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| matches!(
            command,
            Command::Task(Task::File { project: p, path }) if p == &project && path == "vm-only.rs"
        ))
        .expect("read from the selected VM");
    rt.update(|s, _| {
        let file = caelum_protocol::ProjectFileContent {
            path: "vm-only.rs".into(),
            content: "fn vm_only() {}".into(),
            size_bytes: 15,
            truncated: false,
        };
        live_mut(s).app.apply(Event::Completed(
            request,
            Ok(Reply::Task(caelum_core::application::TaskReply::File(file))),
        ));
    });
    advance(&mut rt, 0.25);
    assert!(element(&rt, "file-tree-vm-only.rs").item_selected);
    let source = crate::code_view::source_key(&project, "vm-only.rs");
    assert!(rt.elements().iter().any(|e| {
        e.path.contains(&source)
            && e.text.as_deref().is_some_and(|t| t.contains("vm_only"))
            && e.visible[3] > 0.
    }));
}

#[test]
fn vm_image_tabs_never_show_a_local_image_with_the_same_path() {
    let mut rt = boat_runtime((800., 620.), true);
    let project = caelum_core::remote::native::project_key("checkout-example");
    let path = "preview.PNG";
    rt.update(|s, _| {
        let services = &mut live_mut(s).app.services;
        services
            .checkouts
            .entry(project.clone())
            .or_default()
            .directories
            .insert("".into(), listing(&[(path, path)]));
        services.images.insert(
            ("/projects/caelum".into(), path.into()),
            "data:image/png;base64,AQ==".into(),
        );
    });
    click(&mut rt, "nav-files");
    click(&mut rt, "file-tree-preview.PNG");
    assert!(has_text(&rt, "Loading image…"));
    let tab = format!("file-tab-{}", crate::code_view::source_key(&project, path));
    assert!(rt.find(&format!("close-{tab}")).is_some());
    let (request, _) = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| {
            matches!(
                command,
                Command::Task(Task::Image { project: p, source }) if p == &project && source == path
            )
        })
        .expect("read from the VM even when a local preview is cached");
    rt.update(|s, _| {
        let data = caelum_core::application::Attachment::image(
            path.into(),
            include_bytes!("../../../assets/icon.png"),
        )
        .unwrap()
        .content;
        live_mut(s).app.apply(Event::Completed(
            request,
            Ok(Reply::Task(caelum_core::application::TaskReply::Image(
                data,
            ))),
        ));
    });
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, "media-image").label.as_deref(), Some(path));
    assert!(!element(&rt, "attach-preview").focusable);
}

#[test]
fn boat_commit_control_targets_the_selected_remote_checkout() {
    let mut rt = boat_runtime((800.0, 620.0), false);
    click(&mut rt, "nav-changes");
    advance(&mut rt, 0.3);
    fill(
        &mut rt,
        "remote-commit-message-checkout-example",
        "Ship health check",
    );
    click(&mut rt, "remote-commit");
    let live = live_mut(&mut rt.state);
    assert!(live.app.commands().iter().any(|(_, command)| matches!(
        command,
        Command::Remote(caelum_core::remote::Operation::Git(
            target,
            caelum_core::remote::GitAction::Commit(_, message)
        )) if target.machine.id == "vm-example" && message == "Ship health check"
    )));
}

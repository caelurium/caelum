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
            for tab in ["nav-files", "nav-changes", "nav-terminal"] {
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

            click(&mut rt, "nav-terminal");
            assert!(rt.find("nav-terminal").is_some());
            assert!(
                rt.find("terminal-new").is_none(),
                "additional-instance + only appears beside a live shell tab"
            );
            assert!(
                has_text(&rt, "Connecting to the VM…")
                    || has_text(&rt, "Reconnect to the VM before opening a terminal."),
                "an unavailable Boat terminal explains itself"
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
    let live = live_mut(&mut rt.state);
    assert!(live.app.commands().iter().any(|(_, command)| matches!(
        command,
        Command::Task(Task::File { project: p, path }) if p == &project && path == "vm-only.rs"
    )));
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

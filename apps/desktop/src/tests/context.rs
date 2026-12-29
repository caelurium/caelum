use super::*;

#[test]
fn moving_a_background_project_keeps_focus_on_its_row_and_preserves_the_active_draft() {
    let mut rt = design_runtime("sidebar-projects", (1280.0, 1000.0));
    let root = launch_key("/projects/caelum");
    let other = launch_key("/projects/rune");
    let selected = rt.state.live.as_ref().unwrap().app.selected.unwrap();
    fill(
        &mut rt,
        &format!("live-draft-{selected}"),
        "Keep this draft",
    );
    show_launcher(&mut rt);
    reveal(&mut rt, &other);
    secondary(&mut rt, &other);
    choose_context(&mut rt, "Move project up");
    assert!(element(&rt, &other).rect[1] < element(&rt, &root).rect[1]);
    assert!(element(&rt, &other).focused);
    key(
        &mut rt,
        Key::Function(10),
        Mods {
            shift: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.2);
    assert!(!context_item(&rt, "Move project up").focusable);
    choose_context(&mut rt, "Move project down");
    assert!(element(&rt, &root).rect[1] < element(&rt, &other).rect[1]);
    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.app.selected, Some(selected));
    assert_eq!(l.drafts[selected].text, "Keep this draft");
}

#[test]
fn context_menus_keep_background_session_ownership_and_keyboard_focus() {
    let mut rt = live_runtime_size((800.0, 620.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.sessions[0].conversation.set_working(true);
        l.app.sessions[1].remote_id = Some("background".into());
        l.app.sessions[1].title = "Background session".into();
    });
    secondary(&mut rt, "live-session-1");
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
    choose_context(&mut rt, "Copy session title");
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("Background session")
    );
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
    assert!(element(&rt, "session-actions-1").focused);
    key(
        &mut rt,
        Key::Function(10),
        Mods {
            shift: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.2);
    assert!(crate::context::is_open(&rt.state));
    key(&mut rt, Key::End, Mods::default());
    assert!(context_item(&rt, "Archive session").focused);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, "session-actions-1").focused);
    assert!(!rt.state.live.as_ref().unwrap().app.sessions[0].stopping());
    secondary(&mut rt, "live-session-0");
    assert!(!context_item(&rt, "Archive session").focusable);
    let archive = context_item(&rt, "Archive session").key.unwrap();
    click(&mut rt, &archive);
    assert!(crate::context::is_open(&rt.state));
    assert!(!rt.state.live.as_ref().unwrap().app.sessions[0].archived());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    secondary(&mut rt, "live-session-1");
    choose_context(&mut rt, "Refresh session");
    let l = rt.state.live.as_mut().unwrap();
    let commands = l.app.commands();
    assert!(commands.iter().any(|(_, c)| matches!(c, caelum_core::application::Command::Resume(key) if key.id == "background")));
    assert!(
        !commands
            .iter()
            .any(|(_, c)| matches!(c, caelum_core::application::Command::RegenerateTitle(_)))
    );
    assert_eq!(l.app.selected, Some(0));
}

#[test]
fn context_editor_preserves_unicode_selection_undo_and_paste_ownership() {
    let mut rt = live_runtime();
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    fill(&mut rt, "live-draft-0", "Keep café ☁️ safe");
    rt.update(|s, _| s.live.as_mut().unwrap().drafts[0].set_selection(5, "Keep café ☁️".len()));
    secondary(&mut rt, "live-draft-0");
    choose_context(&mut rt, "Cut");
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("café ☁️")
    );
    assert_eq!(rt.state.live.as_ref().unwrap().drafts[0].text, "Keep  safe");
    assert!(element(&rt, "live-draft-0").focused);
    secondary(&mut rt, "live-draft-0");
    choose_context(&mut rt, "Undo");
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Keep café ☁️ safe"
    );
    secondary(&mut rt, "live-draft-0");
    choose_context(&mut rt, "Redo");
    secondary(&mut rt, "live-draft-0");
    choose_context(&mut rt, "Paste");
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Keep café ☁️ safe"
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0].draft,
        "Keep café ☁️ safe"
    );
    secondary(&mut rt, "live-draft-0");
    choose_context(&mut rt, "Select all");
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].selected(),
        "Keep café ☁️ safe"
    );
    secondary(&mut rt, "live-draft-0");
    rt.update(|s, _| s.live.as_mut().unwrap().app.select(1));
    advance(&mut rt, 0.3);
    assert!(!crate::context::is_open(&rt.state));
    assert!(rt.find("context-menu").is_none());
    assert!(rt.state.live.as_ref().unwrap().drafts[1].text.is_empty());
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Keep café ☁️ safe"
    );
}

#[test]
fn context_menus_stay_in_bounds_and_dismiss_before_parent_overlays() {
    let mut rt = design_runtime("models", (800.0, 620.0));
    fill(&mut rt, "model-search", "model");
    secondary(&mut rt, "model-search");
    let menu = element(&rt, "context-menu");
    assert!(
        menu.rect
            .iter()
            .zip(menu.visible)
            .all(|(a, b)| (*a - b).abs() < 1.0),
        "{menu:?}"
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(rt.state.live.as_ref().unwrap().models.is_open());
    assert!(element(&rt, "model-search").focused);
    secondary(&mut rt, "model-search");
    key(&mut rt, Key::Tab, Mods::default());
    advance(&mut rt, 0.3);
    assert!(rt.state.live.as_ref().unwrap().models.is_open());
    assert!(element(&rt, "model-search").focused);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    rt.secondary_down(795.0, 615.0);
    rt.secondary_up(795.0, 615.0);
    advance(&mut rt, 0.3);
    let menu = element(&rt, "context-menu");
    assert!(menu.rect[0] >= 0.0 && menu.rect[1] >= 0.0);
    assert!(menu.rect[0] + menu.rect[2] <= 800.0 && menu.rect[1] + menu.rect[3] <= 620.0);
    click(&mut rt, "workspace-trigger");
    assert!(!crate::context::is_open(&rt.state));
    assert!(
        rt.state.live.as_ref().unwrap().panels.overlay().is_none(),
        "outside click only dismisses the menu"
    );
}

#[test]
fn context_message_and_file_actions_capture_the_clicked_content() {
    let mut rt = design_runtime("messages", (1280.0, 1000.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    secondary(&mut rt, "user-bubble-0-opencode-formatted");
    choose_context(&mut rt, "Copy message");
    assert!(clipboard.text().unwrap().contains("**session owner**"));
    let original = rt.state.live.as_ref().unwrap().drafts[0].text.clone();
    secondary(&mut rt, "user-bubble-0-opencode-formatted");
    choose_context(&mut rt, "Use in prompt");
    assert!(
        rt.state.live.as_ref().unwrap().drafts[0]
            .text
            .starts_with(&original)
    );
    assert!(
        rt.state.live.as_ref().unwrap().drafts[0]
            .text
            .contains("**session owner**")
    );
    assert!(element(&rt, "live-draft-0").focused);

    let mut rt = design_runtime("files", (1280.0, 1000.0));
    rt.use_clipboard(&clipboard);
    let project = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .app
        .active_project
        .clone()
        .unwrap();
    let source = crate::code_view::source_key(&project, "Cargo.toml");
    secondary(&mut rt, &source);
    choose_context(&mut rt, "Copy full path");
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some(format!("{project}/Cargo.toml").as_str())
    );
    secondary(&mut rt, &source);
    choose_context(&mut rt, "Add to prompt");
    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.app.sessions[0].attachments[0].path, "Cargo.toml");
    assert!(
        l.app.sessions[0].attachments[0]
            .content
            .contains("[package]")
    );
    assert!(l.app.sessions[1].attachments.is_empty());
}

#[test]
fn context_paths_preserve_the_open_file_and_project_until_chosen() {
    let mut rt = design_runtime("files-tabs", (1280.0, 1000.0));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let project = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .app
        .active_project
        .clone()
        .unwrap();
    let tab = format!(
        "file-tab-{}",
        crate::code_view::source_key(&project, "README.md")
    );
    secondary(&mut rt, &tab);
    choose_context(&mut rt, "Copy relative path");
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("README.md")
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts[&project]
            .selected_file
            .as_deref(),
        Some("Cargo.toml")
    );
    secondary(&mut rt, &tab);
    choose_context(&mut rt, "Close file");
    let checkout = &rt.state.live.as_ref().unwrap().app.services.checkouts[&project];
    assert!(!checkout.tabs.iter().any(|p| p == "README.md"));
    assert_eq!(checkout.selected_file.as_deref(), Some("Cargo.toml"));
    secondary(&mut rt, "file-tree-Cargo.toml");
    choose_context(&mut rt, "Copy full path");
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some(format!("{project}/Cargo.toml").as_str())
    );

    let mut rt = live_runtime();
    rt.use_clipboard(&clipboard);
    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .app
            .projects
            .push(caelum_protocol::ProjectInfo {
                name: "Other project".into(),
                path: "/other".into(),
            })
    });
    fill(&mut rt, "live-draft-0", "Keep my project draft");
    show_launcher(&mut rt);
    let other = launch_key("/other");
    reveal(&mut rt, &other);
    secondary(&mut rt, &other);
    choose_context(&mut rt, "Copy project path");
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some("/other")
    );
    assert_eq!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .app
            .active_project
            .as_deref(),
        Some("/project")
    );
    secondary(&mut rt, &other);
    choose_context(&mut rt, "New session");
    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(
        l.app.sessions[l.app.selected.unwrap()].scope.project,
        "/other"
    );
    assert_eq!(l.drafts[0].text, "Keep my project draft");
}

#[test]
fn context_worktrees_delete_the_clicked_checkout_and_surface_failures() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    let parent = "/projects/rune";
    let path = "/worktrees/rune/key-navigation";
    let directory = format!("{path}/app");
    for surface in ["manage-checkout", "launch"] {
        let mut rt = design_runtime("sidebar-worktrees-projects", (800.0, 620.0));
        fill(&mut rt, "live-draft-0", "Keep the other project's draft");
        rt.update(|s, _| {
            let app = &mut s.live.as_mut().unwrap().app;

            app.projects
                .iter_mut()
                .find(|p| p.path == path)
                .unwrap()
                .path = directory.clone();
            app.project_roots.insert(directory.clone(), parent.into());
            app.services
                .checkouts
                .get_mut(parent)
                .unwrap()
                .worktrees
                .as_mut()
                .unwrap()
                .worktrees
                .iter_mut()
                .find(|tree| tree.path == path)
                .unwrap()
                .project
                .path = directory.clone();
            app.commands();
        });
        match surface {
            "manage-checkout" => rt.update(|s, _| crate::checkouts::manage(s, parent.into())),
            _ => {
                show_launcher(&mut rt);
                fill(&mut rt, "launch-search", "key-navigation");
            }
        }
        rt.update(|s, _| {
            let app = &mut s.live.as_mut().unwrap().app;
            for (request, command) in app.commands() {
                if let Command::Task(Task::Worktrees { project, .. }) = command {
                    let listing = app.services.worktrees(&project).cloned();
                    app.apply(Event::Completed(
                        request,
                        Ok(Reply::Task(TaskReply::Worktrees(listing))),
                    ));
                }
            }
        });
        advance(&mut rt, 0.3);
        let row = crate::code_view::source_key(&directory, surface);
        secondary(&mut rt, &row);
        let menu = element(&rt, "context-menu");
        assert!(
            menu.rect
                .iter()
                .zip(menu.visible)
                .all(|(a, b)| (*a - b).abs() < 1.0)
        );
        assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.3);
        assert!(element(&rt, &row).focused);
        key(
            &mut rt,
            Key::Function(10),
            Mods {
                shift: true,
                ..Default::default()
            },
        );
        advance(&mut rt, 0.2);
        key(&mut rt, Key::End, Mods::default());
        assert!(context_item(&rt, "Delete worktree").focused);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        assert!(!crate::context::is_open(&rt.state));
        let remove = |rt: &mut Runtime<Workspace>| {
            let commands = rt.state.live.as_mut().unwrap().app.commands();
            let removals: Vec<_> = commands
                .into_iter()
                .filter(|(_, c)| matches!(c, Command::Task(Task::RemoveWorktree { .. })))
                .collect();
            assert_eq!(removals.len(), 1);
            assert!(
                matches!(&removals[0].1, Command::Task(Task::RemoveWorktree { project, path: target, discard: None })
                if project == parent && target == path)
            );
            removals[0].0
        };
        let request = remove(&mut rt);
        let failure = "Worktree contains modified or untracked files";
        rt.update(|s, _| {
            s.live
                .as_mut()
                .unwrap()
                .app
                .apply(Event::Completed(request, Err(failure.into())))
        });
        advance(&mut rt, 0.3);
        assert!(rt.find(&row).is_some());
        assert!(rt.elements().iter().any(|e| !e.exiting
            && e.text.as_deref()
                == Some(if surface == "manage-checkout" {
                    "Couldn't update worktrees"
                } else {
                    failure
                })));
        secondary(&mut rt, &row);
        choose_context(&mut rt, "Delete worktree");
        let request = remove(&mut rt);
        rt.update(|s, _| {
            let app = &mut s.live.as_mut().unwrap().app;
            let tree = app
                .managed_worktrees(parent)
                .find(|tree| tree.path == path)
                .unwrap()
                .clone();
            app.apply(Event::Completed(
                request,
                Ok(Reply::Task(TaskReply::Worktree(tree))),
            ));
        });
        advance(&mut rt, 0.3);
        assert!(rt.find(&row).is_none());
        let l = rt.state.live.as_mut().unwrap();
        assert_eq!(l.app.active_project.as_deref(), Some("/projects/caelum"));
        assert_eq!(l.app.selected, Some(0));
        assert_eq!(l.drafts[0].text, "Keep the other project's draft");
        assert_eq!(l.app.managed_worktrees("/projects/caelum").count(), 2);
        assert!(l.app.commands().iter().any(|(_, c)| matches!(c,
            Command::Task(Task::Worktrees { project, .. }) if project == parent)));
    }
}

#[test]
fn context_menu_can_rename_the_clicked_worktree() {
    use caelum_core::application::{Command, Task};
    let parent = "/projects/rune";
    let path = "/worktrees/rune/key-navigation";
    let row = launch_key(path);
    let mut rt = design_runtime("sidebar-worktrees-projects", (800.0, 620.0));
    show_launcher(&mut rt);
    fill(&mut rt, "launch-search", "key-navigation");
    reveal(&mut rt, &row);
    secondary(&mut rt, &row);
    choose_context(&mut rt, "Rename worktree");
    advance(&mut rt, 0.2);

    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.overlay(),
        Some(crate::panels::Screen::Worktrees)
    );
    assert!(crate::worktree::is_renaming(&rt.state, path));
    let name_key = crate::code_view::source_key(path, "rename-worktree-name");
    let save_key = crate::code_view::source_key(path, "save-worktree-name");
    fill(&mut rt, &name_key, "Key navigation fix");
    click(&mut rt, &save_key);
    advance(&mut rt, 0.3);
    let focused = rt
        .elements()
        .into_iter()
        .find(|element| element.focused)
        .expect("focus stays in the worktree manager after rename");
    assert_eq!(
        focused.key.as_deref(),
        Some("manager-new-worktree"),
        "{focused:?}"
    );
    let commands = rt.state.live.as_mut().unwrap().app.commands();
    assert!(commands.iter().any(|(_, command)| matches!(
        command,
        Command::Task(Task::RenameWorktree { project, path: target, name, .. })
            if project == parent && target == path && name == "Key navigation fix"
    )));
}

fn session_menu_entries(rt: &Runtime<Workspace>, menu: &str) -> Vec<(String, bool)> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "menuitem" && e.path.contains(menu))
        .filter_map(|e| e.label.map(|label| (label, e.focusable)))
        .collect()
}

#[test]
fn session_read_actions_keep_the_current_conversation_open() {
    let mut rt = live_runtime_size((800., 620.));
    secondary(&mut rt, "live-session-1");
    choose_context(&mut rt, "Mark as unread");
    let app = &rt.state.live.as_ref().unwrap().app;
    assert_eq!(app.selected, Some(0));
    assert!(app.sessions[1].unread);
    assert!(
        element(&rt, "live-session-1")
            .description
            .unwrap()
            .contains("Unread")
    );
    click(&mut rt, "session-actions-1");
    click(&mut rt, "session-read-state");
    let app = &rt.state.live.as_ref().unwrap().app;
    assert_eq!(app.selected, Some(0));
    assert!(!app.sessions[1].unread);
    secondary(&mut rt, "live-session-0");
    choose_context(&mut rt, "Mark as unread");
    advance(&mut rt, 1.);
    assert!(rt.state.live.as_ref().unwrap().app.sessions[0].unread);
    secondary(&mut rt, "live-session-0");
    choose_context(&mut rt, "Mark as read");
    assert!(!rt.state.live.as_ref().unwrap().app.sessions[0].unread);
}

#[test]
fn session_actions_share_one_compact_menu_from_the_button_and_secondary_press() {
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.sessions[1].remote_id = Some("background".into());
        l.app.sessions[1].title = "Background session".into();
    });
    secondary(&mut rt, "live-session-1");
    let context = session_menu_entries(&rt, "context-menu");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    click(&mut rt, "session-actions-1");
    let button = session_menu_entries(&rt, "session-menu");
    assert_eq!(context, button);
    let labels: Vec<_> = button.iter().map(|(label, _)| label.as_str()).collect();
    for label in [
        "Pin session",
        "Mark as unread",
        "Rename session…",
        "Refresh session",
        "Open in split below",
        "Copy session title",
        "Copy session ID",
        "Export Markdown…",
        "Export JSON…",
        "Archive session",
    ] {
        assert!(labels.contains(&label), "missing {label}: {labels:?}");
    }
    assert!(!labels.contains(&"Delete session permanently"));
    assert!(!labels.contains(&"Open in split right"));
    click(&mut rt, "split-session-horizontal");
    advance(&mut rt, 0.2);
    assert!(element(&rt, "live-draft-1").focused);
    assert!(rt.find("split-bottom-pane").is_some());
    assert!(rt.find("split-toggle-orientation").is_none());
}

#[test]
fn session_menu_escape_returns_focus_and_switching_closes_it() {
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.sessions[1].remote_id = Some("background".into());
    });
    secondary(&mut rt, "live-session-1");
    assert!(crate::context::is_open(&rt.state));
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert!(!crate::context::is_open(&rt.state));
    assert!(element(&rt, "session-actions-1").focused);
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));

    click(&mut rt, "session-actions-0");
    assert!(crate::context::is_open(&rt.state));
    rt.update(|s, _| s.live.as_mut().unwrap().app.select(1));
    advance(&mut rt, 0.3);
    assert!(!crate::context::is_open(&rt.state));
    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.app.selected, Some(1));
    assert!(!l.app.sessions[0].pinned);
    assert!(!l.app.sessions[0].archived());
}

#[test]
fn preview_session_scene_opens_the_shared_row_menu() {
    let rt = design_runtime("session", (1280.0, 1000.0));
    assert!(rt.find("session-menu").is_some());
    let labels = session_menu_entries(&rt, "session-menu");
    assert!(
        labels.iter().any(|(label, _)| label == "Archive session"),
        "{labels:?}"
    );
    assert!(rt.find("archive-session").is_some());
}

#[test]
fn general_session_actions_offer_attach_from_both_entry_points() {
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| crate::live::new_general_session(s));
    advance(&mut rt, 0.2);
    let index = rt.state.live.as_ref().unwrap().app.selected.unwrap();
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.sessions[index].remote_id = Some("general-chat".into());
    });
    advance(&mut rt, 0.2);
    secondary(&mut rt, &format!("live-session-{index}"));
    let context = session_menu_entries(&rt, "context-menu");
    assert!(
        context
            .iter()
            .any(|(label, enabled)| label == "Attach to project…" && *enabled),
        "{context:?}"
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    click(&mut rt, &format!("session-actions-{index}"));
    let button = session_menu_entries(&rt, "session-menu");
    assert_eq!(context, button);
}

#[test]
fn context_worktree_deletion_rechecks_locks_mutations_and_catalog_changes() {
    use caelum_core::application::{Command, Task};
    let parent = "/projects/rune";
    let path = "/worktrees/rune/key-navigation";
    let row = launch_key(path);
    for changed in ["locked", "busy", "removed"] {
        let mut rt = design_runtime("sidebar-worktrees-projects", (1280.0, 1000.0));
        show_launcher(&mut rt);
        fill(&mut rt, "launch-search", "key-navigation");
        reveal(&mut rt, &row);
        secondary(&mut rt, &row);
        assert!(context_item(&rt, "Delete worktree").focusable);
        rt.update(|s, _| {
            let app = &mut s.live.as_mut().unwrap().app;
            if changed == "busy" {
                app.task(Task::RemoveWorktree {
                    project: parent.into(),
                    path: path.into(),
                    discard: None,
                });
            } else {
                let trees = &mut app
                    .services
                    .checkouts
                    .get_mut(parent)
                    .unwrap()
                    .worktrees
                    .as_mut()
                    .unwrap()
                    .worktrees;
                if changed == "locked" {
                    trees.iter_mut().find(|t| t.path == path).unwrap().locked =
                        Some("Keep this worktree".into());
                } else {
                    trees.retain(|t| t.path != path);
                }
            }
            app.commands();
        });
        choose_context(&mut rt, "Delete worktree");
        assert!(
            !rt.state
                .live
                .as_mut()
                .unwrap()
                .app
                .commands()
                .iter()
                .any(|(_, c)| matches!(c, Command::Task(Task::RemoveWorktree { .. })))
        );
        if changed != "removed" {
            secondary(&mut rt, &row);
            assert!(!context_item(&rt, "Delete worktree").focusable);
        }
    }
    let mut rt = design_runtime("sidebar-worktrees", (800.0, 620.0));
    show_launcher(&mut rt);
    fill(&mut rt, "launch-search", "caelum-native");
    let row = launch_key("/projects/caelum-native");
    reveal(&mut rt, &row);
    secondary(&mut rt, &row);
    choose_context(&mut rt, "Delete worktree");
    assert!(
        !rt.state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Task(Task::RemoveWorktree { .. })))
    );
    assert!(rt.state.live.as_ref().unwrap().app.sessions.iter().any(
        |session| session.scope.project == "/projects/caelum-native"
            && session.working()
            && !session.draft.is_empty()
    ));
}

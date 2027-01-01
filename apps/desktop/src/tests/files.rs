use super::*;

mod general;
mod images;
mod markdown;
mod tree;

#[test]
fn file_tree_uses_the_inspector_height_without_pinching_the_source_view() {
    let tall = design_runtime("files-tree", (1280.0, 1000.0));
    let short = design_runtime("files-tree", (800.0, 620.0));
    let tall_tree = element(&tall, "file-list");
    let short_tree = element(&short, "file-list");
    assert!(
        tall_tree.rect[3] > 150.0,
        "a tall inspector should browse more than the old 140pt strip: {tall_tree:?}"
    );
    assert!(
        tall_tree.rect[3] > short_tree.rect[3] + 32.0,
        "the tree should follow the available height: {:?} vs {:?}",
        tall_tree.rect,
        short_tree.rect
    );
    for (name, rt) in [("tall", &tall), ("short", &short)] {
        let tree = element(rt, "file-list");
        assert!(
            tree.visible[3] >= tree.rect[3] - 1.0,
            "{name} tree is clipped: {tree:?}"
        );
        let viewer = crate::code_view::source_key("/projects/caelum", "src/main.rs");
        let source = rt
            .elements()
            .into_iter()
            .find(|e| e.path.contains(&viewer) && e.path.ends_with("/scroll") && !e.exiting)
            .unwrap_or_else(|| panic!("{name} source viewport missing"));
        assert!(
            source.visible[3] >= 180.0,
            "{name} source should stay usable below the tree: {source:?}"
        );
    }
}

#[test]
fn changes_status_badges_are_semantic_and_long_paths_truncate() {
    let rt = design_runtime("changes-statuses", (800.0, 620.0));
    let k = crate::theme::kit(true);
    for (path, badge, ink) in [
        (
            "crates/caelum-core/src/application/presentation/a_deeply_nested_module_that_needs_truncation.rs",
            "A",
            k.c.success.fg,
        ),
        ("apps/desktop/src/panels/changes.rs", "M", k.c.warning.fg),
        (
            "apps/desktop/src/panels/legacy_changes_surface.rs",
            "D",
            k.c.danger.fg,
        ),
        (
            "docs/design/notes/fresh-untracked-review-notes-with-a-long-name.md",
            "??",
            k.c.text_muted,
        ),
    ] {
        let status = element(&rt, &format!("change-status-{path}"));
        assert_eq!(status.text.as_deref(), Some(badge), "{path}");
        assert_eq!(status.text_color, Some(ink), "{path} colour");
        assert!(
            status.visible[2] >= status.rect[2] - 1.0,
            "{path} badge is clipped: {status:?}"
        );
        let label = element(&rt, &format!("change-path-{path}"));
        let text = rt
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.path.starts_with(&label.path)
                    && e.text.as_deref() == path.rsplit('/').next()
            })
            .expect("filename leads the row");
        assert!(text.truncate, "{path} should truncate");
        assert!((label.rect[0] - text.rect[0]).abs() < 1.0);
        assert!(
            text.visible[2] >= 1.0 && text.rect[0] + text.rect[2] <= 800.0,
            "{path} escape the inspector: {text:?}"
        );
    }
}

#[test]
fn narrow_file_switcher_distinguishes_same_named_files_and_returns_focus() {
    let mut rt = design_runtime("files-tabs", (800.0, 620.0));
    let project = "/projects/caelum";
    rt.update(|s, _| {
        let c = s
            .live
            .as_mut()
            .unwrap()
            .app
            .services
            .checkouts
            .get_mut(project)
            .unwrap();
        c.tabs
            .extend(["client/main.rs".to_owned(), "server/main.rs".to_owned()]);
    });
    advance(&mut rt, 0.3);
    click(&mut rt, "file-switcher-trigger");
    let entry = element(&rt, "file-switcher-4");
    assert_eq!(entry.label.as_deref(), Some("main.rs"));
    assert_eq!(entry.description.as_deref(), Some("server"));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "file-switcher-trigger").focused);
    click(&mut rt, "file-switcher-trigger");
    click(&mut rt, "file-switcher-4");
    advance(&mut rt, 0.3);
    let c = &rt.state.live.as_ref().unwrap().app.services.checkouts[project];
    assert_eq!(c.selected_file.as_deref(), Some("server/main.rs"));
    let tab = element(
        &rt,
        &format!(
            "file-tab-{}",
            crate::code_view::source_key(project, "server/main.rs")
        ),
    );
    assert!(tab.visible[2] >= tab.rect[2] - 1.0);
    click(&mut rt, "file-tree-Cargo.toml");
    advance(&mut rt, 0.3);
    let first = element(
        &rt,
        &format!(
            "file-tab-{}",
            crate::code_view::source_key(project, "Cargo.toml")
        ),
    );
    assert!(first.item_selected && first.visible[2] >= first.rect[2] - 1.0);
}

#[test]
fn file_tabs_reveal_keyboard_selection_and_restore_focus_after_closing() {
    let mut rt = design_runtime("files-tabs", (800.0, 620.0));
    let project = "/projects/caelum";
    let paths = [
        "Cargo.toml",
        "src/application/independent_session_workspace.rs",
        "README.md",
    ];
    let tabs =
        paths.map(|path| format!("file-tab-{}", crate::code_view::source_key(project, path)));
    for tab in &tabs {
        let e = element(&rt, tab);
        assert!(
            (e.visible[2] - e.rect[2]).abs() < 1.0,
            "{tab} clipped: {e:?}"
        );
    }
    rt.update(|s, _| s.inspector.set_width(s.inspector.min_width()));
    advance(&mut rt, 0.4);
    click(&mut rt, &tabs[0]);
    for i in [1, 2] {
        key(&mut rt, Key::Right, Mods::default());
        advance(&mut rt, 0.4);
        assert!(element(&rt, &tabs[i]).focused);
        assert_eq!(
            rt.state.live.as_ref().unwrap().app.services.checkouts[project]
                .selected_file
                .as_deref(),
            Some(paths[i])
        );
        let e = element(&rt, &tabs[i]);
        assert!(
            (e.visible[2] - e.rect[2]).abs() < 1.0,
            "selected tab clipped: {e:?}"
        );
    }
    key(&mut rt, Key::Tab, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, &format!("close-{}", tabs[2])).focused);
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    advance(&mut rt, 0.4);
    assert!(element(&rt, &tabs[1]).focused);
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts[project]
            .tabs
            .len(),
        2
    );
    click(&mut rt, "attach-preview");
    rt.update(|s, _| s.live.as_mut().unwrap().app.select(1));
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions[0].attachments[0].path,
        paths[1]
    );
    assert!(
        rt.state.live.as_ref().unwrap().app.sessions[1]
            .attachments
            .is_empty()
    );
    for i in [1, 0] {
        let close = format!("close-{}", tabs[i]);
        let (x, y) = rt.find(&close).unwrap();
        rt.pointer_move(x, y);
        advance(&mut rt, 0.2);
        click(&mut rt, &close);
        advance(&mut rt, 0.3);
    }
    assert!(element(&rt, "file-search").focused);
    assert!(
        rt.state.live.as_ref().unwrap().app.services.checkouts[project]
            .selected_file
            .is_none()
    );
}

#[test]
fn source_search_navigation_and_refresh_preserve_the_reading_position() {
    let mut rt = live_runtime();
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let c = l
            .app
            .services
            .checkouts
            .entry("/project".into())
            .or_default();
        for path in ["a.rs", "b.rs"] {
            c.tabs.push(path.into());
            c.files.insert(
                path.into(),
                caelum_protocol::ProjectFileContent {
                    path: path.into(),
                    content: (1..1000)
                        .map(|n| format!("let café_{n} = {n};\n"))
                        .collect(),
                    size_bytes: 20000,
                    truncated: false,
                },
            );
        }
        c.selected_file = Some("a.rs".into());
        l.app.services.revision += 1;
        crate::panels::show(s, crate::panels::Screen::Files);
    });
    advance(&mut rt, 0.3);
    click(&mut rt, "find-in-file");
    fill(&mut rt, "local-file-search", "café_500");
    advance(&mut rt, 0.5);
    assert!(
        rt.elements().iter().any(
            |e| e.text.as_deref().is_some_and(|t| t.contains("café_500")) && e.visible[3] > 0.0
        )
    );
    let saved = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .app
        .snapshot()
        .preferences
        .files["/project"]
        .scroll["a.rs"];
    assert!(
        saved[1] > 1000.0,
        "actual code scrolling is persisted: {saved:?}"
    );
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.open_file("/project".into(), "b.rs".into());
    });
    advance(&mut rt, 0.2);
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.open_file("/project".into(), "a.rs".into());
    });
    advance(&mut rt, 0.3);
    let restored = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .app
        .snapshot()
        .preferences
        .files["/project"]
        .scroll["a.rs"];
    assert!(
        (saved[1] - restored[1]).abs() < 1.0,
        "file switching must preserve its pixel offset: {saved:?}, {restored:?}"
    );
    rt.update(|s, _| {
        crate::panels::open_detail(crate::live::live_mut(s), crate::panels::Screen::Worktrees);
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("find-in-file").is_none());
    click(&mut rt, "workspace-back");
    advance(&mut rt, 0.3);
    assert!(rt.find("find-in-file").is_some());
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.services.revision += 1;
    });
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .app
            .snapshot()
            .preferences
            .files["/project"]
            .scroll["a.rs"],
        restored
    );
}

#[test]
fn native_file_preview_attaches_an_immutable_snapshot_to_the_originating_draft() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    let mut rt = live_runtime();
    choose_workspace_action(&mut rt, "Find a file…");
    advance(&mut rt, 0.5);
    let (directory, command) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .pop()
        .unwrap();
    assert!(
        matches!(command, Command::Task(Task::Directory { ref project, .. }) if project == "/project")
    );
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.apply(Event::Completed(
            directory,
            Ok(Reply::Task(TaskReply::Directory(
                caelum_protocol::ProjectDirectoryListing {
                    path: "".into(),
                    entries: vec![caelum_protocol::ProjectFileEntry {
                        name: "main.rs".into(),
                        path: "main.rs".into(),
                        kind: caelum_protocol::ProjectEntryKind::File,
                        size_bytes: Some(12),
                    }],
                    total: 1,
                    next_offset: None,
                },
            ))),
        ))
    });
    advance(&mut rt, 0.3);
    let file_row = element(&rt, "file-tree-main.rs");
    assert!(
        file_row.visible[2] > 100.0 && file_row.visible[3] >= 28.0,
        "file row: {file_row:?}"
    );
    click(&mut rt, "file-tree-main.rs");
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some("main.rs")
    );
    let (file, _) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .pop()
        .unwrap();
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.apply(Event::Completed(
            file,
            Ok(Reply::Task(TaskReply::File(
                caelum_protocol::ProjectFileContent {
                    path: "main.rs".into(),
                    content: "fn main() {}".into(),
                    size_bytes: 12,
                    truncated: false,
                },
            ))),
        ))
    });
    advance(&mut rt, 0.3);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let gutter = rt
        .elements()
        .into_iter()
        .find(|e| e.path.contains("source-") && e.path.ends_with("/df0.c1/new/n"))
        .unwrap();
    let [x, y, w, h] = gutter.rect;
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    advance(&mut rt, 0.2);
    key(
        &mut rt,
        Key::Command('c'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert!(clipboard.text().unwrap().contains("fn main() {}"));
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.sessions[0]
            .conversation
            .set_working(true)
    });
    key(&mut rt, Key::Escape, Mods::default());
    assert!(
        !rt.state.live.as_ref().unwrap().app.sessions[0].stopping(),
        "Escape clears the file selection before cancelling work"
    );
    assert_eq!(
        element(&rt, "attach-preview").label.as_deref(),
        Some("Add to prompt")
    );
    click(&mut rt, "attach-preview");
    click(&mut rt, "close-inspector");
    click(&mut rt, "live-session-1");
    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(live.app.sessions[0].attachments[0].content, "fn main() {}");
    assert!(live.app.sessions[1].attachments.is_empty());
}

#[test]
fn open_link_opens_external_file_urls_in_files_inspector() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    let mut rt = live_runtime();
    let external =
        std::env::temp_dir().join(format!("caelum external plan {}.md", std::process::id()));
    let expected = external.to_string_lossy().into_owned();
    let encoded = expected.replace(' ', "%20");
    rt.update(|s, tx| {
        crate::panels::open_link(s, 0, &format!("file://{encoded}#L12-L20"), tx);
    });
    advance(&mut rt, 0.2);
    assert!(rt.state.inspector.is_open());
    let live = rt.state.live.as_mut().unwrap();
    assert_eq!(live.panels.inspector, crate::panels::Screen::Files);
    assert_eq!(
        live.panels.pending_line,
        Some(("/project".into(), expected.clone(), 12))
    );
    assert_eq!(
        live.app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some(expected.as_str())
    );
    let (file_req, _) = live
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| {
            matches!(command, Command::Task(Task::File { path, .. }) if path == &expected)
        })
        .expect("dispatches Task::File for external file URL");
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.apply(Event::Completed(
            file_req,
            Ok(Reply::Task(TaskReply::File(
                caelum_protocol::ProjectFileContent {
                    path: expected.clone(),
                    content: "# Implementation Plan\n\nDetails\n".into(),
                    size_bytes: 31,
                    truncated: false,
                },
            ))),
        ))
    });
    advance(&mut rt, 0.2);
    assert!(
        rt.elements().iter().any(|element| !element.exiting
            && element.text.as_deref() == Some(external.file_name().unwrap().to_str().unwrap())),
        "external file tab should show its filename"
    );

    rt.update(|s, tx| {
        crate::panels::open_link(s, 0, &format!("file://localhost{encoded}#L12"), tx);
    });
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some(expected.as_str())
    );

    rt.update(|s, tx| {
        crate::panels::open_link(s, 0, "file:///project/src/main.rs#L5", tx);
    });
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some("src/main.rs")
    );

    let traversal = format!("file://{}/../secret.md", std::env::temp_dir().display());
    rt.update(|s, tx| {
        crate::panels::open_link(s, 0, &traversal, tx);
    });
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.services.checkouts["/project"]
            .selected_file
            .as_deref(),
        Some("src/main.rs"),
        "parent-dir traversal must be ignored"
    );
}

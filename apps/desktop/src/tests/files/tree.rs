use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
use caelum_protocol::{ProjectEntryKind, ProjectFileEntry, ProjectSearchMode as Mode};

const PROJECT: &str = "/projects/caelum";

#[test]
fn file_links_and_attachments_follow_the_focused_split_without_replacing_a_pane() {
    use crate::split::{self, ActivePane, SplitOrientation};

    let mut rt = design_runtime("files-tree", (1440., 950.));
    rt.update(|s, _| split::open_session(s, 1, SplitOrientation::Vertical));
    advance(&mut rt, 0.3);
    click(&mut rt, "attach-preview");
    let l = live(&rt.state);
    assert!(l.app.sessions[0].attachments.is_empty());
    assert_eq!(l.app.sessions[1].attachments[0].path, "src/main.rs");

    secondary(&mut rt, "file-tree-src/theme.rs");
    choose_context(&mut rt, "Add to prompt");
    let app = &live(&rt.state).app;
    assert!(app.attachment_reads(0).is_empty());
    assert_eq!(app.attachment_reads(1)[0].1, "src/theme.rs");

    rt.update(|s, tx| {
        split::focus_pane(s, ActivePane::Primary);
        crate::panels::open_link(s, 1, "tests/restore.rs#L8", tx);
    });
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.secondary_session(), Some(1));
    assert_eq!(split::composer_target(l), Some(1));
    assert!(element(&rt, "file-tree-tests/restore.rs").item_selected);
}

#[test]
fn parking_a_split_shows_the_visible_checkout_and_restores_the_other_when_widened() {
    let mut rt = design_runtime("files-tree", (1440., 950.));
    rt.update(|s, _| {
        live_mut(s).app.projects.push(caelum_protocol::ProjectInfo {
            name: "other".into(),
            path: "/other".into(),
        });
        crate::split::open_checkout(s, "/other", crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("file-tree-src/main.rs").is_none());
    assert!(live_mut(&mut rt.state).app.commands().iter().any(|(_, cmd)| matches!(
        cmd, Command::Task(Task::Directory { project, path, .. }) if project == "/other" && path.is_empty()
    )));
    rt.set_viewport((800., 620.), 1.);
    advance(&mut rt, 0.3);
    assert!(element(&rt, "file-tree-src/main.rs").item_selected);
    click(&mut rt, "attach-preview");
    assert_eq!(
        live(&rt.state).app.sessions[0].attachments[0].path,
        "src/main.rs"
    );
    rt.set_viewport((1440., 950.), 1.);
    advance(&mut rt, 0.3);
    assert!(rt.find("file-tree-src/main.rs").is_none());
    assert_eq!(
        crate::panels::inspector_project(live(&rt.state)).as_deref(),
        Some("/other")
    );
}

#[test]
fn home_browses_and_attaches_from_its_destination_instead_of_the_last_session() {
    let mut rt = design_runtime("files-tree", (1280., 900.));
    rt.update(|s, _| {
        crate::home::open(s);
        let l = live_mut(s);
        l.app.active_project = Some("/previous".into());
        l.app.home_select_project(PROJECT.into());
        l.app.commands();
        crate::panels::show(s, crate::panels::Screen::Files);
    });
    advance(&mut rt, 0.3);
    let commands = live_mut(&mut rt.state).app.commands();
    assert!(commands.iter().any(|(_, cmd)| matches!(
        cmd, Command::Task(Task::Directory { project, path, .. }) if project == PROJECT && path.is_empty()
    )));
    assert!(element(&rt, "file-tree-src/main.rs").item_selected);
    click(&mut rt, "attach-preview");
    let app = &live(&rt.state).app;
    assert_eq!(app.home.draft.attachments[0].path, "src/main.rs");
    assert!(
        app.home.draft.attachments[0]
            .content
            .contains("Workspace::restore")
    );
    assert!(app.sessions[0].attachments.is_empty());
    assert_eq!(app.active_project.as_deref(), Some("/previous"));
    rt.update(|s, _| live_mut(s).app.home_select_general());
    advance(&mut rt, 0.3);
    assert!(rt.find("file-tree-src/main.rs").is_none());
    assert!(rt.find("attach-preview").is_none());
}

#[test]
fn folder_navigation_keeps_the_open_file_until_activation() {
    let mut rt = design_runtime("files-tree", (800., 620.));
    let main = "file-tree-src/main.rs";
    let src = "file-tree-src";
    let app = "file-tree-src/application";
    assert!(element(&rt, main).item_selected);
    assert_eq!(element(&rt, app).expanded, Some(true));
    assert_eq!(
        element(&rt, "file-tree-src/application/workspace.rs")
            .description
            .as_deref(),
        Some("M")
    );
    click(&mut rt, app);
    assert_eq!(element(&rt, app).expanded, Some(false));
    assert!(element(&rt, "file-list").focused);
    assert!(element(&rt, main).item_selected);
    key(&mut rt, Key::Left, Mods::default());
    key(&mut rt, Key::Left, Mods::default());
    assert_eq!(element(&rt, src).expanded, Some(false));
    assert_eq!(
        element(&rt, src).description.as_deref(),
        Some("Contains changes")
    );
    assert!(rt.find(main).is_none());
    for _ in 0..4 {
        key(&mut rt, Key::Right, Mods::default());
    }
    assert_eq!(element(&rt, app).expanded, Some(true));
    assert!(element(&rt, main).item_selected);
    assert_eq!(
        live(&rt.state).app.services.checkouts[PROJECT].tabs,
        ["src/main.rs"]
    );
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.25);
    assert!(element(&rt, "file-tree-src/application/session.rs").item_selected);
    assert!(!element(&rt, main).item_selected);
    click(&mut rt, "file-tree-collapse");
    assert!(
        live(&rt.state).app.preferences.files[PROJECT]
            .expanded
            .is_empty()
    );
    assert!(rt.find(main).is_none());
    assert_eq!(
        live(&rt.state).app.services.checkouts[PROJECT]
            .selected_file
            .as_deref(),
        Some("src/application/session.rs")
    );
    let tab = crate::code_view::source_key(PROJECT, "src/application/session.rs");
    click(&mut rt, &format!("file-tab-{tab}"));
    assert!(element(&rt, "file-tree-src/application/session.rs").item_selected);
}

#[test]
fn a_deep_file_stays_visible_as_the_narrow_tree_makes_room_for_its_preview() {
    let mut rt = design_runtime("files-browse", (800., 620.));
    let path = "apps/desktop/src/panels/inspector_view.rs";
    let key = format!("file-tree-{path}");
    let entry = element(&rt, &key);
    assert_eq!(entry.level, Some(5));
    assert_eq!(entry.help.as_deref(), Some(path));
    let child = |text: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.path.starts_with(&entry.path) && e.text.as_deref() == Some(text))
            .unwrap()
    };
    let name = child("inspector_view.rs");
    let status = child("A");
    assert!(!name.text_cut && name.visible[2] > 70.);
    assert!(name.rect[0] + name.rect[2] <= status.rect[0]);
    assert!(status.visible[2] >= status.rect[2] - 1.);
    let full = element(&rt, "file-list").rect[3];
    click(&mut rt, &key);
    advance(&mut rt, 0.3);
    let tab = format!("file-tab-{}", crate::code_view::source_key(PROJECT, path));
    let close = format!("close-{tab}");
    assert!(element(&rt, &close).visible[2] >= 20.);
    assert!(element(&rt, "file-list").rect[3] < full);
    assert!(element(&rt, &key).visible[3] >= 27.);
    rt.update(|s, _| {
        let services = &mut live_mut(s).app.services;
        let content = "fn view() {}\n".repeat(100);
        let file = caelum_protocol::ProjectFileContent {
            path: path.into(),
            size_bytes: content.len() as u64,
            content,
            truncated: false,
        };
        services
            .checkouts
            .get_mut(PROJECT)
            .unwrap()
            .files
            .insert(path.into(), file);
        services.revision += 1;
    });
    advance(&mut rt, 0.3);
    for width in [280., 400.] {
        rt.update(|s, _| s.inspector.set_width(width));
        advance(&mut rt, 0.3);
        let [x, y, w, h] = element(&rt, &tab).rect;
        let mut right = x + w;
        for action in ["attach-preview", "refresh-file-preview", "find-in-file"] {
            let control = element(&rt, action);
            let [ax, ay, aw, ah] = control.rect;
            assert!(
                ax >= right && (ay + ah / 2. - y - h / 2.).abs() < 1.,
                "{action}"
            );
            assert!(control.visible[2] >= aw - 1. && aw >= 24., "{action}");
            right = ax + aw;
        }
        assert!(element(&rt, &close).visible[2] >= 20.);
    }
    // The only file's close button must stay put even partway through the
    // first row, as well as when the top lines have left the virtual list.
    let top = element(&rt, &close).rect[1];
    let viewer = crate::code_view::source_key(PROJECT, path);
    for offset in [23., 55., 900.] {
        rt.update(|_, tx| tx.scroll_to_instant(format!("{viewer}/scroll"), 0., offset));
        advance(&mut rt, 0.2);
        let button = element(&rt, &close);
        assert!(
            (button.rect[1] - top).abs() < 1. && button.visible[3] >= 23.,
            "at {offset}: {button:?}"
        );
    }
    click(&mut rt, "attach-preview");
    assert_eq!(live(&rt.state).app.sessions[0].attachments[0].path, path);
    click(&mut rt, &close);
    advance(&mut rt, 0.3);
    assert!(rt.find("file-tabs").is_none());
    assert!((element(&rt, "file-list").rect[3] - full).abs() < 1.);
}

#[test]
fn opening_a_link_follows_the_checkout_through_missing_directory_pages() {
    let mut rt = design_runtime("files-tree", (800., 620.));
    click(&mut rt, "file-tree-collapse");
    rt.update(|s, tx| {
        let app = &mut live_mut(s).app;
        let checkout = app.services.checkouts.get_mut(PROJECT).unwrap();
        let root = checkout.directories.get_mut("").unwrap();
        root.entries.truncate(1);
        root.next_offset = Some(1);
        checkout.directories.remove("src");
        checkout.directory_revision += 1;
        crate::panels::open_link(s, 0, "src/main.rs#L7", tx);
    });
    advance(&mut rt, 0.25);
    assert!(rt.find("file-more-").is_some());
    for (path, offset, entry) in [
        (
            "",
            1,
            serde_json::json!({"name":"src","path":"src","kind":"directory"}),
        ),
        (
            "src",
            0,
            serde_json::json!({"name":"main.rs","path":"src/main.rs","kind":"file"}),
        ),
    ] {
        let requests: Vec<_> = live_mut(&mut rt.state)
            .app
            .commands()
            .into_iter()
            .filter_map(|(id, command)| {
                if let Command::Task(Task::Directory {
                    project,
                    path,
                    offset,
                }) = command
                {
                    assert_eq!(project, PROJECT);
                    Some((id, path, offset))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(requests.len(), 1, "{requests:?}");
        let (id, dir, from) = &requests[0];
        assert_eq!((dir.as_str(), *from), (path, offset));
        let page = serde_json::from_value(serde_json::json!({
            "path":path, "entries":[entry], "total":offset+1, "nextOffset":null
        }))
        .unwrap();
        rt.update(|s, _| {
            live_mut(s).app.apply(Event::Completed(
                *id,
                Ok(Reply::Task(TaskReply::Directory(page))),
            ))
        });
        advance(&mut rt, 0.25);
    }
    assert!(rt.find("file-tree-assets").is_some());
    assert!(element(&rt, "file-tree-src/main.rs").item_selected);
    assert_eq!(
        live(&rt.state).app.services.checkouts[PROJECT].tabs,
        ["src/main.rs"]
    );
    click(&mut rt, "file-tree-collapse");
    click(&mut rt, "refresh-files");
    assert_eq!(element(&rt, "file-tree-src").expanded, Some(false));
}

#[test]
fn a_large_listing_reveals_the_keyboard_cursor_and_ignores_removed_targets() {
    let mut rt = design_runtime("files-tree", (800., 620.));
    rt.update(|s, _| {
        let services = &mut live_mut(s).app.services;
        let checkout = services.checkouts.get_mut(PROJECT).unwrap();
        let root = checkout.directories.get_mut("").unwrap();
        for i in 0..2_000 {
            let name = format!("module-{i}.rs");
            root.entries.push(ProjectFileEntry {
                name: name.clone(),
                path: name,
                kind: ProjectEntryKind::File,
                size_bytes: Some(42),
            });
        }
        root.total = root.entries.len();
        checkout.directory_revision += 1;
    });
    advance(&mut rt, 0.3);
    click(&mut rt, "file-tree-src/main.rs");
    key(&mut rt, Key::End, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, "file-tree-module-1999.rs").visible[3] >= 27.);
    let mounted = rt
        .elements()
        .iter()
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("file-tree-module-"))
        })
        .count();
    assert!(mounted < 50, "{mounted} rows mounted");
    rt.update(|s, _| {
        let services = &mut live_mut(s).app.services;
        let checkout = services.checkouts.get_mut(PROJECT).unwrap();
        let root = checkout.directories.get_mut("").unwrap();
        root.entries.pop();
        root.total -= 1;
        checkout.directory_revision += 1;
    });
    advance(&mut rt, 0.25);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.services.checkouts[PROJECT].tabs,
        ["src/main.rs"]
    );
    key(&mut rt, Key::End, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.services.checkouts[PROJECT]
            .selected_file
            .as_deref(),
        Some("module-1998.rs")
    );
}

#[test]
fn dragging_the_divider_reserves_room_for_both_views_and_double_click_resets() {
    let mut rt = design_runtime("files-tree", (800., 620.));
    let original = element(&rt, "file-list").rect[3];
    let drag = |rt: &mut Runtime<Workspace>, dy| {
        let (x, y) = rt.find("file-tree-divider").unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_move(x, y + dy);
        rt.pointer_up(x, y + dy);
        advance(rt, 0.3);
    };
    drag(&mut rt, 500.);
    let tree = element(&rt, "file-list");
    assert!(tree.rect[3] > original + 15., "{tree:?}");
    let viewer = crate::code_view::source_key(PROJECT, "src/main.rs");
    let source = rt
        .elements()
        .into_iter()
        .find(|e| e.path.contains(&viewer) && e.path.ends_with("/scroll") && !e.exiting)
        .unwrap();
    assert!(source.visible[3] >= 180., "{source:?}");
    drag(&mut rt, -500.);
    let short = element(&rt, "file-list").rect[3];
    assert!(short >= 55. && short < original - 40.);
    click(&mut rt, "file-tree-divider");
    click(&mut rt, "file-tree-divider");
    advance(&mut rt, 0.3);
    assert!((element(&rt, "file-list").rect[3] - original).abs() <= 1.);
}

fn searches(rt: &mut Runtime<Workspace>) -> Vec<(u64, String, Mode)> {
    live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .filter_map(|(id, command)| {
            if let Command::Task(Task::Search {
                project,
                query,
                mode,
            }) = command
            {
                assert_eq!(project, PROJECT);
                Some((id, query, mode))
            } else {
                None
            }
        })
        .collect()
}

fn reply(rt: &mut Runtime<Workspace>, id: u64, matches: serde_json::Value) {
    let results = serde_json::from_value(serde_json::json!({
        "matches": matches, "truncated": false, "skipped": 0
    }))
    .unwrap();
    rt.update(|s, _| {
        live_mut(s).app.apply(Event::Completed(
            id,
            Ok(Reply::Task(TaskReply::Search(results))),
        ))
    });
    advance(rt, 0.2);
}

#[test]
fn opening_a_search_match_from_its_menu_keeps_the_chosen_line() {
    let mut rt = design_runtime("files-search", (800., 620.));
    let hit = "file-result-src/application/workspace.rs-28";
    secondary(&mut rt, hit);
    choose_context(&mut rt, "Open file");
    assert!(element(&rt, hit).item_selected);
    assert_eq!(
        live(&rt.state).panels.pending_line,
        Some((PROJECT.into(), "src/application/workspace.rs".into(), 28))
    );
    secondary(&mut rt, hit);
    choose_context(&mut rt, "Close file");
    assert!(live(&rt.state).panels.pending_line.is_none());
    assert!(rt.find("attach-preview").is_some());
}

#[test]
fn a_late_or_replaced_search_result_cannot_open_the_wrong_file() {
    let mut rt = design_runtime("files-tree", (800., 620.));
    fill(&mut rt, "file-search", "main");
    advance(&mut rt, 0.25);
    let first = searches(&mut rt)[0].0;
    fill(&mut rt, "file-search", "session");
    advance(&mut rt, 0.25);
    let second = searches(&mut rt)[0].0;
    reply(
        &mut rt,
        second,
        serde_json::json!([{"path":"src/application/session.rs"}]),
    );
    reply(&mut rt, first, serde_json::json!([{"path":"src/main.rs"}]));
    assert!(element(&rt, "file-result-src/application/session.rs-0").item_selected);
    assert!(rt.find("file-result-src/main.rs-0").is_none());
    click(&mut rt, "refresh-files");
    let refresh = searches(&mut rt)[0].0;
    reply(
        &mut rt,
        refresh,
        serde_json::json!([{"path":"tests/session.rs"}]),
    );
    click(&mut rt, "file-search");
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.services.checkouts[PROJECT].tabs,
        ["src/main.rs"]
    );
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.services.checkouts[PROJECT]
            .selected_file
            .as_deref(),
        Some("tests/session.rs")
    );
    click(&mut rt, "file-search-clear");
    assert!(element(&rt, "file-search").focused);
    assert!(rt.find("file-results").is_none());
}

#[test]
fn search_debounces_and_only_opens_a_result_from_the_current_mode_and_checkout() {
    let mut rt = design_runtime("files-tree", (800., 620.));
    rt.update(|s, _| s.inspector.set_width(s.inspector.min_width()));
    advance(&mut rt, 0.3);
    fill(&mut rt, "file-search", "work");
    assert!(searches(&mut rt).is_empty());
    rt.paste("space");
    advance(&mut rt, 0.3);
    let tasks = searches(&mut rt);
    assert_eq!(tasks.len(), 1);
    let (first, query, mode) = &tasks[0];
    assert_eq!((query.as_str(), *mode), ("workspace", Mode::Files));
    reply(
        &mut rt,
        *first,
        serde_json::json!([{"path":"src/application/workspace.rs"}]),
    );
    let row = "file-result-src/application/workspace.rs-0";
    assert!(element(&rt, row).item_selected);
    let search = element(&rt, "file-search");
    let mode = element(&rt, "file-mode-text");
    assert!(search.visible[2] > 72. && mode.visible[2] >= mode.rect[2] - 1.);
    assert!((search.rect[1] - mode.rect[1]).abs() < 6.);
    click(&mut rt, "file-mode-text");
    assert!(rt.find(row).is_none());
    let tasks = searches(&mut rt);
    assert_eq!(tasks.len(), 1);
    let (second, query, mode) = &tasks[0];
    assert_eq!((query.as_str(), *mode), ("workspace", Mode::Content));
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).app.services.checkouts[PROJECT].tabs,
        ["src/main.rs"]
    );
    reply(
        &mut rt,
        *second,
        serde_json::json!([
            {"path":"src/main.rs","line":7,"preview":"let app = Workspace::restore();"},
            {"path":"tests/restore.rs","line":18,"preview":"let app = Workspace::open(checkout);"}
        ]),
    );
    assert!(element(&rt, "file-search").focused);
    key(&mut rt, Key::Down, Mods::default());
    assert!(element(&rt, "file-result-tests/restore.rs-18").item_selected);
    assert_eq!(
        live(&rt.state).app.services.checkouts[PROJECT].tabs,
        ["src/main.rs"]
    );
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        live(&rt.state).panels.pending_line,
        Some((PROJECT.into(), "tests/restore.rs".into(), 18))
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(element(&rt, "file-search").text.as_deref(), Some(""));
    let selected = element(&rt, "file-tree-tests/restore.rs");
    assert!(
        selected.item_selected && selected.visible[3] >= 27.,
        "row: {:?} clipped to {:?}, in {:?}",
        selected.rect,
        selected.visible,
        element(&rt, "file-list").rect
    );
    assert_eq!(
        element(&rt, "file-tree-src/application").expanded,
        Some(true)
    );

    fill(&mut rt, "file-search", "private");
    rt.update(|s, _| {
        live_mut(s).app.projects.push(caelum_protocol::ProjectInfo {
            name: "another".into(),
            path: "/another".into(),
        });
        crate::checkouts::select(s, "/another");
    });
    advance(&mut rt, 0.4);
    assert_eq!(element(&rt, "file-search").text.as_deref(), Some(""));
    assert!(searches(&mut rt).is_empty());
}

use super::*;

#[test]
fn project_rail_switches_projects_and_reorders_tabs_within_active_project() {
    use caelum_core::application::FeedSession::Local;
    let mut rt = design_runtime("thread-groups", (1280., 900.));
    click(&mut rt, "t-project-/projects/caelum");
    advance(&mut rt, 0.4);
    let (x, y) = rt.find("t-local-0").unwrap();
    let [left, _, width, _] = tab(&rt, 2).unwrap().rect;
    let end = left + width - 8.;
    rt.pointer_down(x, y);
    for at in [x + 20., end] {
        rt.pointer_move(at, y);
        advance(&mut rt, 0.2);
    }
    rt.pointer_up(end, y);
    advance(&mut rt, 0.5);
    let app = &live(&rt.state).app;
    assert_eq!(app.selected, Some(0));
    assert_eq!(app.open_tabs, [1, 2, 0, 6, 3].map(Local));
}

#[test]
fn crowded_group_keeps_the_selected_session_name_readable() {
    let mut rt = design_runtime("thread-groups", (1100., 800.));
    rt.update(|s, _| {
        live_mut(s).app.sessions[1].title = "Rounded project tabs and session names".into();
        crate::live::select_session(s, 1);
    });
    advance(&mut rt, 0.5);
    let active = tab(&rt, 1).unwrap();
    assert!(active.rect[2] >= 220., "{active:?}");
    assert!(active.visible[2] >= active.rect[2] - 1.);
    assert!(tab(&rt, 2).unwrap().rect[2] >= 120.);
}

#[test]
fn pinned_projects_survive_closing_the_last_tab_and_restore_in_order() {
    let mut rt = design_runtime("thread-groups", (1280., 900.));
    let rune = "t-project-/projects/rune";
    let caelum = "t-project-/projects/caelum";
    secondary(&mut rt, "t-local-3");
    choose_context(&mut rt, "Pin project");
    secondary(&mut rt, caelum);
    choose_context(&mut rt, "Pin project");
    assert!(element(&rt, rune).rect[0] < element(&rt, caelum).rect[0]);
    close_tab(&mut rt, 3);
    assert!(tab(&rt, 3).is_none());
    assert!(rt.find(rune).is_some());
    let snapshot = live(&rt.state).app.snapshot();
    restore_tabs(&mut rt, &snapshot);
    assert!(element(&rt, rune).rect[0] < element(&rt, caelum).rect[0]);
    assert!(tab(&rt, 3).is_none());
    click(&mut rt, rune);
    advance(&mut rt, 0.4);
    let app = &live(&rt.state).app;
    assert_eq!(
        app.sessions[app.selected.unwrap()].scope.project,
        "/projects/rune"
    );
    let open = app.open_tabs.clone();
    secondary(&mut rt, rune);
    choose_context(&mut rt, "Unpin project");
    assert!(
        !live(&rt.state)
            .app
            .preferences
            .pinned_projects
            .iter()
            .any(|p| p == "/projects/rune")
    );
    assert_eq!(live(&rt.state).app.open_tabs.len(), open.len());
    assert!(
        open.iter()
            .all(|id| live(&rt.state).app.open_tabs.contains(id))
    );
    // Closing the unpinned project's only tab removes it from the project rail.
    let selected = live(&rt.state).app.selected.unwrap();
    close_tab(&mut rt, selected);
    assert!(rt.find(rune).is_none());
}

#[test]
fn pinned_ssh_group_reopens_an_existing_checkout_after_its_last_tab_closes() {
    let mut rt = design_runtime("empty", (800., 620.));
    rt.update(|s, _| {
        crate::remote::scene(s, "ssh-sidebar");
        let l = live_mut(s);
        l.app.sessions[4].last_activity = Some(l.feed.displayed_at());
        crate::live::select_session(s, 4);
    });
    advance(&mut rt, 0.3);
    secondary(&mut rt, "t-local-4");
    choose_context(&mut rt, "Pin project");
    let app = &live(&rt.state).app;
    let pin = format!("t-project-{}", app.preferences.pinned_projects[0]);
    let scope = app.sessions[4].scope.clone();
    let count = app.sessions.len();
    assert_eq!(
        element(&rt, &pin).help.as_deref(),
        Some("build-box\nSSH · dev@build-box.local")
    );
    close_tab(&mut rt, 4);
    assert!(tab(&rt, 4).is_none());
    click(&mut rt, &pin);
    let app = &live(&rt.state).app;
    assert_eq!(app.sessions.len(), count);
    assert_eq!(app.sessions[app.selected.unwrap()].scope, scope);
}

#[test]
fn closing_the_only_conversation_keeps_the_pin_available_on_project_home() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| live_mut(s).app.home_select_project("/project".into()));
    fill(&mut rt, "live-draft-0", "Retain this draft");
    secondary(&mut rt, "t-local-0");
    choose_context(&mut rt, "Pin project");
    close_tab(&mut rt, 0);
    assert!(live(&rt.state).app.open_tabs.is_empty());
    assert_eq!(live(&rt.state).panels.screen, crate::panels::Screen::Home);
    click(&mut rt, "t-project-/project");
    advance(&mut rt, 0.4);
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert_eq!(live(&rt.state).drafts[0].text, "Retain this draft");
}

#[test]
fn empty_pins_scroll_separately_and_create_only_one_project_draft() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        for n in 0..12 {
            let path = format!("/empty-{n}");
            l.app.projects.push(caelum_protocol::ProjectInfo {
                name: format!("Empty {n}"),
                path: path.clone(),
            });
            l.app.preferences.pinned_projects.push(path);
        }
        l.sync_tabs();
    });
    advance(&mut rt, 0.4);
    let before = live(&rt.state).app.sessions.len();
    let last = "t-project-/empty-11";
    rt.update(|_, tx| tx.scroll_into_view(last));
    advance(&mut rt, 0.4);
    let pin = element(&rt, last);
    assert!(pin.visible[2] >= pin.rect[2] - 1.);
    assert!(element(&rt, "thread-tabs-new").visible[2] >= 20.);
    click(&mut rt, last);
    advance(&mut rt, 0.4);
    let app = &live(&rt.state).app;
    assert_eq!(app.sessions.len(), before + 1);
    assert_eq!(app.selected, Some(before));
    assert_eq!(app.sessions[before].scope.project, "/empty-11");
    close_tab(&mut rt, before);
    click(&mut rt, last);
    advance(&mut rt, 0.4);
    assert_eq!(live(&rt.state).app.sessions.len(), before + 1);
}

#[test]
fn pinning_a_worktree_anchors_one_root_and_keeps_shortcuts_on_conversations() {
    let mut rt = design_runtime("thread-groups", (800., 700.));
    let pin = "t-project-/projects/caelum";
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app
            .project_roots
            .insert("/linked".into(), "/projects/caelum".into());
        l.app.sessions[1].scope.project = "/linked".into();
        crate::live::select_session(s, 1);
    });
    advance(&mut rt, 0.4);
    secondary(&mut rt, "t-local-1");
    choose_context(&mut rt, "Pin project");
    assert_eq!(
        live(&rt.state).app.preferences.pinned_projects,
        ["/projects/caelum"]
    );
    let left = element(&rt, pin).rect[0];
    let cmd = Mods {
        cmd: true,
        ..Default::default()
    };
    key(&mut rt, Key::Command('5'), cmd);
    advance(&mut rt, 0.4);
    assert_eq!(live(&rt.state).app.selected, Some(3));
    assert_eq!(element(&rt, pin).expanded, Some(false));
    click(&mut rt, pin);
    advance(&mut rt, 0.4);
    assert_eq!(live(&rt.state).app.selected, Some(1));
    assert_eq!(element(&rt, pin).rect[0], left);
    assert_eq!(element(&rt, pin).expanded, Some(true));
    for e in [tab(&rt, 1).unwrap(), element(&rt, "thread-tabs-new")] {
        assert!(e.visible[2] >= e.rect[2] - 1., "{e:?}");
    }
    // Clicking the active project on the rail keeps its tabs open.
    click(&mut rt, pin);
    advance(&mut rt, 0.4);
    assert!(tab(&rt, 1).is_some());
    key(&mut rt, Key::Command('1'), cmd);
    assert_eq!(live(&rt.state).app.selected, Some(0));
}

#[test]
fn project_header_returns_to_recent_thread_and_folds_when_leaving() {
    let mut rt = design_runtime("thread-groups", (1280., 900.));
    let caelum = "t-project-/projects/caelum";
    let rune = "t-project-/projects/rune";
    let open = live(&rt.state).app.open_tabs.clone();
    assert_eq!(element(&rt, caelum).expanded, Some(false));
    assert!(tab(&rt, 0).is_none());
    click(&mut rt, caelum);
    advance(&mut rt, 0.4);
    assert_eq!(live(&rt.state).app.selected, Some(6));
    assert_eq!(element(&rt, caelum).expanded, Some(true));
    assert!(element(&rt, caelum).rect[2] < 40.);
    let width = tab(&rt, 0).unwrap().rect[2];
    for index in [0, 1, 2, 6] {
        let member = tab(&rt, index).unwrap();
        if index != 6 {
            assert!((member.rect[2] - width).abs() <= 1.);
        }
        let path = member.path;
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.path.starts_with(&path) && e.key.as_deref() == Some("group-title"))
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.path.starts_with(&path) && e.key.as_deref() == Some("project-badge"))
        );
    }
    click(&mut rt, "t-local-0");
    advance(&mut rt, 0.4);
    assert!(tab(&rt, 0).unwrap().rect[2] >= width);
    click(&mut rt, "t-local-1");
    click(&mut rt, rune);
    advance(&mut rt, 0.4);
    assert_eq!(element(&rt, caelum).expanded, Some(false));
    assert!(tab(&rt, 1).is_none());
    click(&mut rt, caelum);
    advance(&mut rt, 0.4);
    assert_eq!(live(&rt.state).app.selected, Some(1));
    assert!(tab(&rt, 1).is_some());
    assert_eq!(live(&rt.state).app.open_tabs, open);
    key(
        &mut rt,
        Key::Command('3'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.4);
    assert_eq!(live(&rt.state).app.selected, Some(2));
    assert!(tab(&rt, 2).is_some());
    close_tab(&mut rt, 1);
    close_tab(&mut rt, 0);
    assert_eq!(element(&rt, caelum).expanded, Some(true));
    assert!(tab(&rt, 2).is_some() && tab(&rt, 6).is_some());
    close_tab(&mut rt, 6);
    assert!(rt.find(caelum).is_none());
}

fn label(rt: &Runtime<Workspace>, index: usize) -> ElementInfo {
    let tab = tab(rt, index).unwrap();
    let mut label = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.path.starts_with(&tab.path) && e.key.as_deref() == Some("label"))
        .unwrap();
    // Rune isolates tab titles so mixed-direction names cannot reorder adjacent UI.
    if let Some(text) = &mut label.text {
        *text = text
            .trim_start_matches('\u{2068}')
            .trim_end_matches('\u{2069}')
            .to_owned();
    }
    label
}

#[test]
fn project_tabs_fit_beside_the_sidebar_with_chats_hidden() {
    let mut rt = design_runtime("thread-tabs", (1512., 950.));
    assert_eq!(element(&rt, "sidebar-pane").rect[2], 312.);
    let row = element(&rt, "live-session-0");
    let title = "Application-wide design improvements";
    assert!(rt.elements().iter().any(|e| {
        e.path.starts_with(&row.path) && e.text.as_deref() == Some(title) && !e.text_cut
    }));
    assert!(tab(&rt, 8).is_none() && tab(&rt, 9).is_none());
    for (i, expected) in [
        (0, title),
        (4, "website"),
        (3, "rune"),
        (7, "singularity"),
        (6, "glance"),
    ] {
        let slot = tab(&rt, i).unwrap();
        assert!(slot.visible[2] >= slot.rect[2] - 1., "{slot:?}");
        let text = label(&rt, i);
        assert_eq!(text.text.as_deref(), Some(expected));
        assert!(!text.text_cut, "{expected}");
    }
    let website = tab(&rt, 4).unwrap();
    assert!(website.rect[2] < tab(&rt, 0).unwrap().rect[2]);
    assert!(
        website
            .label
            .unwrap()
            .contains("Ship the refreshed landing page")
    );
    let before = tab(&rt, 3).unwrap().rect;
    rt.update(|s, _| {
        let sessions = &mut live_mut(s).app.sessions;
        sessions[4].conversation.set_working(false);
        sessions[7].unread = true;
    });
    advance(&mut rt, 0.4);
    assert_eq!(tab(&rt, 3).unwrap().rect, before);
    assert!(!label(&rt, 7).text_cut);
    assert!(rt.find("thread-switcher-trigger").is_none());
    rt.set_viewport((1000., 800.), 1.);
    advance(&mut rt, 0.4);
    click(&mut rt, "thread-switcher-trigger");
    assert_eq!(
        element(&rt, "thread-switcher-1").label.as_deref(),
        Some("Ship the refreshed landing page")
    );
    assert!(rt.find("thread-switcher-5").is_none());
    for i in 0..5 {
        let row = element(&rt, &format!("thread-switcher-{i}"));
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.path.starts_with(&row.path) && e.text == row.label && !e.text_cut),
            "{row:?}"
        );
    }
}

#[test]
fn activity_cannot_move_the_tabs_at_the_switcher_threshold() {
    let mut rt = design_runtime("session-feed-colours", (800., 620.));
    for index in [7, 0] {
        rt.update(|s, _| crate::live::select_session(s, index));
        advance(&mut rt, 1.);
    }
    let before = tab(&rt, 7).unwrap().rect;
    let plus = element(&rt, "thread-tabs-new").rect;
    rt.update(|s, _| live_mut(s).app.sessions[7].conversation.set_working(true));
    advance(&mut rt, 0.5);
    assert_eq!(tab(&rt, 7).unwrap().rect, before);
    assert_eq!(element(&rt, "thread-tabs-new").rect, plus);
    assert!(rt.find("thread-switcher-trigger").is_some());
}

#[test]
fn dragging_a_short_project_tab_tracks_the_pointer_to_the_last_slot() {
    let mut rt = design_runtime("thread-tabs", (1512., 950.));
    let (x, y) = rt.find("t-local-4").unwrap();
    let (end, _) = rt.find("t-local-6").unwrap();
    rt.pointer_down(x, y);
    for at in [x + 20., end] {
        rt.pointer_move(at, y);
        advance(&mut rt, 0.2);
        let [left, _, width, _] = tab(&rt, 4).unwrap().rect;
        assert!((left..=left + width).contains(&at));
    }
    rt.pointer_up(end, y);
    advance(&mut rt, 0.5);
    assert_eq!(live(&rt.state).app.selected, Some(4));
    let last = tab(&rt, 4).unwrap().rect;
    let prev = tab(&rt, 6).unwrap().rect;
    assert!(prev[0] + prev[2] <= last[0]);
}

#[test]
fn dropping_between_frames_uses_the_final_pointer_position() {
    let mut rt = design_runtime("thread-tabs", (1512., 950.));
    let (x, y) = rt.find("t-local-4").unwrap();
    let (end, _) = rt.find("t-local-6").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + 20., y);
    advance(&mut rt, 0.1);
    // The next frame receives both the move to the last tab and the drop.
    rt.pointer_move(end, y);
    rt.pointer_up(end, y);
    advance(&mut rt, 0.5);
    assert!(tab(&rt, 4).unwrap().rect[0] > tab(&rt, 6).unwrap().rect[0]);
    assert_eq!(live(&rt.state).app.selected, Some(4));
}

#[test]
fn project_labels_follow_selection_and_count_only_open_siblings() {
    let mut rt = design_runtime("thread-tabs", (1512., 950.));
    let (x, y) = rt.find("t-local-4").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.8);
    let preview = preview_text(&rt);
    assert!(preview.starts_with("Ship the refreshed landing page\nwebsite"));
    assert!(preview.contains("Thinking…"));
    click(&mut rt, "t-local-4");
    advance(&mut rt, 0.4);
    assert!(rt.find("thread-preview").is_none());
    // The selected state changes immediately. The title takes its full
    // width once it can no longer move a close button under the pointer.
    assert!(tab(&rt, 4).unwrap().item_selected);
    assert_eq!(label(&rt, 4).text.as_deref(), Some("website"));
    rt.pointer_move(600., 200.);
    advance(&mut rt, 0.4);
    assert_eq!(label(&rt, 0).text.as_deref(), Some("caelum"));
    let active = label(&rt, 4);
    assert_eq!(
        active.text.as_deref(),
        Some("Ship the refreshed landing page")
    );
    assert!(!active.text_cut);
    rt.update(|s, _| crate::live::select_session(s, 1));
    advance(&mut rt, 0.4);
    let first = "Application-wide design improvements";
    assert_eq!(tab(&rt, 0).unwrap().label.as_deref(), Some(first));
    assert!(rt.find("t-project-/projects/website").is_some());
    assert_eq!(
        tab(&rt, 1).unwrap().label.as_deref(),
        Some("Restore the worktree sidebar")
    );
    click(&mut rt, "t-project-/projects/website");
    advance(&mut rt, 0.4);
    assert!(tab(&rt, 0).is_none());
    click(&mut rt, "t-project-/projects/caelum");
    advance(&mut rt, 0.4);
    close_tab(&mut rt, 1);
    assert_eq!(label(&rt, 0).text.as_deref(), Some("caelum"));
    assert_eq!(live(&rt.state).app.sessions[0].title, first);
}

#[test]
fn selecting_a_project_twice_cannot_move_close_under_the_pointer() {
    for size in [(1512., 950.), (800., 620.)] {
        let mut rt = design_runtime("thread-tabs", size);
        let before = tab(&rt, 4).unwrap().rect;
        let [left, top, width, height] = before;
        let (x, y) = (left + width * 0.66, top + height / 2.);
        rt.pointer_move(x, y);
        for delay in [0.2, 0.55, 0.4] {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            advance(&mut rt, delay);
            assert_eq!(live(&rt.state).app.open_tabs.len(), 7);
            assert_eq!(live(&rt.state).app.selected, Some(4));
            assert_eq!(tab(&rt, 4).unwrap().rect, before);
        }
        close_tab(&mut rt, 4);
        assert!(tab(&rt, 4).is_none());
    }
}

#[test]
fn a_partly_visible_tab_reveals_after_the_pointer_leaves() {
    for home in [false, true] {
        let mut rt = design_runtime("thread-tabs", (800., 620.));
        if home {
            rt.update(|s, _| {
                live_mut(s)
                    .app
                    .home_select_project("/projects/caelum".into())
            });
            click(&mut rt, "nav-home");
            rt.settle_all();
            rt.frame(1.0 / 60.0);
        }
        let before = tab(&rt, 3).unwrap().rect;
        let plus = element(&rt, "thread-tabs-new").rect;
        let (x, y) = (before[0] + 32., before[1] + before[3] / 2.);
        rt.pointer_move(x, y);
        for _ in 0..2 {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            advance(&mut rt, 0.55);
            assert_eq!(live(&rt.state).app.selected, Some(3));
            assert_eq!(live(&rt.state).app.open_tabs.len(), 7);
            assert_eq!(tab(&rt, 3).unwrap().rect, before);
            assert_eq!(element(&rt, "thread-tabs-new").rect, plus);
        }
        rt.pointer_move(540., 200.);
        advance(&mut rt, 0.5);
        let active = tab(&rt, 3).unwrap();
        assert!(active.visible[2] >= active.rect[2] - 1.);
    }
}

#[test]
fn shortcuts_resume_the_selected_editor_or_keyboard_navigation_in_the_strip() {
    let ctrl = Mods {
        ctrl: true,
        ..Default::default()
    };
    let cmd = Mods {
        cmd: true,
        ..Default::default()
    };
    for size in [(1512., 950.), (800., 620.)] {
        let mut rt = design_runtime("thread-tabs", size);
        fill(&mut rt, "live-draft-0", "One draft");
        rt.update(|s, _| live_mut(s).drafts[0].set_selection(0, 3));
        click(&mut rt, "t-local-4");
        key(&mut rt, Key::Tab, ctrl);
        advance(&mut rt, 0.1);
        assert!(element(&rt, "live-draft-0").focused);
        rt.paste("First");
        advance(&mut rt, 0.1);
        assert_eq!(live(&rt.state).drafts[0].text, "First draft");
        key(&mut rt, Key::Command('2'), cmd);
        advance(&mut rt, 0.1);
        rt.paste("Website");
        advance(&mut rt, 0.1);
        key(&mut rt, Key::Tab, ctrl);
        advance(&mut rt, 0.1);
        key(&mut rt, Key::Command('z'), cmd);
        assert_eq!(live(&rt.state).drafts[0].text, "One draft");
        assert_eq!(live(&rt.state).drafts[4].text, "Website");

        advance(&mut rt, 0.4);
        click(&mut rt, "t-local-4");
        key(&mut rt, Key::Left, Mods::default());
        advance(&mut rt, 0.4);
        assert!(tab(&rt, 0).unwrap().focus_visible);
        key(&mut rt, Key::Tab, ctrl);
        advance(&mut rt, 0.4);
        let active = tab(&rt, 4).unwrap();
        assert!(active.focused && active.focus_visible && active.item_selected);
        key(&mut rt, Key::Left, Mods::default());
        assert_eq!(live(&rt.state).app.selected, Some(0));
    }
}

#[test]
fn switching_to_a_question_does_not_leave_the_previous_sidebar_row_focused() {
    let mut rt = design_runtime("questions", (800., 620.));
    click(&mut rt, "live-session-1");
    key(
        &mut rt,
        Key::Tab,
        Mods {
            ctrl: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.3);
    assert!(element(&rt, "question-fixture-target-0").focused);
    key(&mut rt, Key::Down, Mods::default());
    assert!(element(&rt, "question-fixture-target-1").focused);
}

#[test]
fn tab_preview_shows_the_saved_outcome_and_next_step_without_opening_the_thread() {
    use caelum_core::application::{Command, Event, Provider, Reply};
    use serde_json::json;
    let mut rt = design_runtime("thread-tabs", (800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let scope = app.sessions[4].scope.clone();
        app.set_focus_model(&scope, Some("local/mini".into()));
        let answer = json!({
            "assistantMessageID": "answer",
            "text": "Updated the hero. The mobile layout still needs a review."
        });
        app.sessions[4]
            .conversation
            .apply(Provider::OpenCode, "session.text.ended", &answer);
        app.apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
            project_path: scope.project,
            event_type: "session.execution.succeeded".into(),
            id: None,
            created: None,
            location: None,
            data: json!({"sessionID": "fixture-4"}),
        }));
        let request = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::SessionFocus(..)))
            .unwrap()
            .0;
        let label = json!({"progress":"Hero updated","next":"Review mobile layout"});
        app.apply(Event::Completed(
            request,
            Ok(Reply::Generated(label.to_string())),
        ));
    });
    let (x, y) = rt.find("t-local-4").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.6);
    let text = preview_text(&rt);
    assert!(
        text.contains("Hero updated") && text.contains("Next: Review mobile layout"),
        "{text}"
    );
    assert_eq!(live(&rt.state).app.selected, Some(0));
}

#[test]
fn keyboard_input_dismisses_the_preview_until_the_pointer_moves_to_another_tab() {
    let mut rt = design_runtime("thread-tabs", (1512., 950.));
    let (x, y) = rt.find("t-local-4").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.6);
    assert!(rt.find("thread-preview").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.8);
    assert!(rt.find("thread-preview").is_none());
    rt.update(|s, _| crate::live::select_session(s, 9));
    advance(&mut rt, 0.4);
    let (x, y) = rt.find("t-local-8").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.6);
    assert!(preview_text(&rt).starts_with("Workshop notes for the next release\nChats"));
    key(&mut rt, Key::Text("u".into()), Mods::default());
    advance(&mut rt, 0.6);
    assert!(rt.find("thread-preview").is_none());
    assert_eq!(live(&rt.state).app.selected, Some(9));
}

#[test]
fn keyboard_switcher_restores_focus_and_exposes_grouped_titles() {
    for dark in [false, true] {
        for width in [800., 1280.] {
            let app = spec();
            let mut state = crate::evaluation::design();
            crate::evaluation::scene(&mut state, "thread-groups");
            // Keep the overflow switcher present even in the wide layout.
            for i in 0..8 {
                let l = live_mut(&mut state);
                let index = l.app.new_session(caelum_core::application::Scope {
                    provider: l.app.sessions[0].scope.provider,
                    project: format!("/projects/extra-{i}"),
                });
                l.app.sessions[index].title = format!("Background session {i}");
                l.sync_tabs();
            }
            let mut rt = Runtime::new(state, app.view, (width, 800.), Env::new(dark, 1.));
            rt.poll = app.poll;
            rt.on_key = app.on_key;
            rt.set_system_reduced_motion(true);
            advance(&mut rt, 0.4);
            let trigger = "thread-switcher-trigger";
            let selected = live(&rt.state).app.selected;
            rt.update(|_, tx| tx.focus(trigger, true));
            advance(&mut rt, 0.2);
            let button = element(&rt, trigger);
            assert_eq!(button.label.as_deref(), Some("Open threads"));
            assert!(button.focused);
            key(&mut rt, Key::Enter, Mods::default());
            advance(&mut rt, 0.2);
            assert_eq!(element(&rt, trigger).expanded, Some(true));
            key(&mut rt, Key::End, Mods::default());
            key(&mut rt, Key::Escape, Mods::default());
            advance(&mut rt, 0.3);
            assert!(element(&rt, trigger).focused);
            assert_eq!(element(&rt, trigger).expanded, Some(false));
            assert_eq!(live(&rt.state).app.selected, selected);

            key(&mut rt, Key::Text(" ".into()), Mods::default());
            advance(&mut rt, 0.2);
            key(&mut rt, Key::Home, Mods::default());
            key(&mut rt, Key::Enter, Mods::default());
            advance(&mut rt, 0.3);
            assert_eq!(live(&rt.state).app.selected, Some(0));
            let header = element(&rt, "t-project-/projects/caelum");
            assert_eq!(header.expanded, Some(true));
            let active = tab(&rt, 0).unwrap();
            assert_eq!(active.role, "tab");
            assert!(active.item_selected);
            assert_eq!(
                active.label.as_deref(),
                Some("Refine the session workspace")
            );
            assert!(active.visible[2] >= active.rect[2] - 1.);
        }
    }
}

#[test]
fn numbered_shortcuts_and_previous_thread_follow_the_visible_tab_order() {
    let mut rt = design_runtime("thread-tabs", (1000., 800.));
    let cmd = Mods {
        cmd: true,
        ..Default::default()
    };
    let ctrl = Mods {
        ctrl: true,
        ..Default::default()
    };
    click(&mut rt, "live-draft-0");
    key(&mut rt, Key::Command('3'), cmd);
    assert_eq!(live(&rt.state).app.selected, Some(3));
    key(&mut rt, Key::Command('1'), cmd);
    advance(&mut rt, 0.3);
    click(&mut rt, "thread-switcher-trigger");
    let website = element(&rt, "thread-switcher-1");
    for key in ["project-badge", "thread-working"] {
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.path.starts_with(&website.path) && e.key.as_deref() == Some(key))
        );
    }
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.path.starts_with(&website.path)
                && e.text.as_deref() == Some(crate::ui::shortcut("⌘2").as_ref()))
    );
    key(&mut rt, Key::Command('2'), cmd);
    assert_eq!(live(&rt.state).app.selected, Some(4));
    for expected in [0, 4] {
        key(&mut rt, Key::Tab, ctrl);
        assert_eq!(live(&rt.state).app.selected, Some(expected));
    }
    key(&mut rt, Key::Tab, ctrl);
    assert_eq!(live(&rt.state).app.selected, Some(0));
    key(&mut rt, Key::Command('3'), cmd);
    assert_eq!(live(&rt.state).app.selected, Some(3));
}

#[test]
fn next_request_opens_questions_and_approvals_across_projects_and_wraps() {
    let mut rt = design_runtime("conversation-overview", (1280., 850.));
    let cmd_shift = Mods {
        cmd: true,
        shift: true,
        ..Default::default()
    };
    for expected in [1, 4, 1] {
        key(&mut rt, Key::Command('j'), cmd_shift);
        advance(&mut rt, 0.3);
        assert_eq!(live(&rt.state).app.selected, Some(expected));
        let request = if expected == 1 {
            "question-submit-retry-choice"
        } else {
            "allow-once-preview-site"
        };
        assert!(rt.find(request).is_some());
    }
}

fn restore_tabs(rt: &mut Runtime<Workspace>, snapshot: &caelum_core::application::Snapshot) {
    use caelum_core::application::{Command, Event, Reply};
    let saved = serde_json::to_vec(snapshot).unwrap();
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app = Default::default();
        l.tabs = Default::default();
        l.app.enable_store("/unused-in-test".into());
        let load = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Load(_)))
            .unwrap()
            .0;
        l.apply(Event::Completed(
            load,
            Ok(Reply::Snapshot(Some(
                serde_json::from_slice(&saved).unwrap(),
            ))),
        ));
    });
    advance(rt, 0.4);
}

#[test]
fn inspecting_a_worker_keeps_seven_tabs_and_restores_the_parent_from_legacy_tabs() {
    use caelum_core::application::FeedSession::Local;
    let mut rt = design_runtime("thread-tabs", (1512., 982.));
    rt.update(|s, _| crate::subagents::scene(s, "completed"));
    advance(&mut rt, 0.3);
    let tabs = live(&rt.state).app.open_tabs.clone();
    assert_eq!(tabs.len(), 7);
    click(&mut rt, "subagent-open-0-opencode-tool-explore");
    let app = &live(&rt.state).app;
    let child = app.selected.unwrap();
    assert_ne!(child, 0);
    assert_eq!(app.selected_tab(), Some(Local(0)));
    assert_eq!(app.open_tabs, tabs);
    assert!(tab(&rt, child).is_none());
    let mut saved = app.snapshot();
    assert_eq!(saved.open_tabs, tabs);
    assert_eq!(saved.selected, Some(0));
    saved.selected = Some(child);
    saved.open_tabs.insert(1, Local(child));
    key(
        &mut rt,
        Key::Tab,
        Mods {
            ctrl: true,
            ..Default::default()
        },
    );
    assert_eq!(live(&rt.state).app.selected, Some(6));
    click(&mut rt, "rail-back");
    assert_eq!(live(&rt.state).app.selected, Some(child));
    close_tab(&mut rt, 0);
    assert_eq!(live(&rt.state).app.selected, Some(4));
    assert_eq!(live(&rt.state).app.open_tabs, &tabs[1..]);
    restore_tabs(&mut rt, &saved);
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert_eq!(live(&rt.state).app.open_tabs, tabs);
    assert!(tab(&rt, child).is_none());
}

#[test]
fn saved_working_set_restores_the_dragged_order_without_reopening_closed_tabs() {
    use caelum_core::application::FeedSession::Local;
    let mut rt = design_runtime("thread-tabs", (1512., 950.));
    close_tab(&mut rt, 7);
    let (x, y) = rt.find("t-local-4").unwrap();
    let (end, _) = rt.find("t-local-6").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + 20., y);
    rt.pointer_move(end, y);
    rt.pointer_up(end, y);
    advance(&mut rt, 0.4);
    let saved = live(&rt.state).app.snapshot();
    restore_tabs(&mut rt, &saved);
    assert_eq!(live(&rt.state).app.selected, Some(4));
    assert_eq!(live(&rt.state).app.open_tabs, [0, 8, 3, 9, 6, 4].map(Local));
    assert!(tab(&rt, 7).is_none());
    assert!(tab(&rt, 6).unwrap().rect[0] < tab(&rt, 4).unwrap().rect[0]);
}

#[test]
fn project_rail_adds_the_switcher_only_below_the_exact_fit() {
    use caelum_core::application::{Provider, Scope};

    for dark in [false, true] {
        let mut state = Workspace::live(None);
        let l = live_mut(&mut state);
        l.panels.screen = crate::panels::Screen::Conversation;
        l.app.preferences.pinned_projects = vec!["/project".into()];
        for title in ["One", "Two"] {
            let index = l.app.new_session(Scope {
                project: "/project".into(),
                provider: Provider::Codex,
            });
            l.app.sessions[index].title = title.into();
            l.app.sessions[index].remote_id = Some(title.into());
            l.sync_tabs();
        }
        let mut rt = Runtime::new(
            state,
            |s, cx| {
                let width = cx.layout_size("strip").map(|size| size[0]);
                let k = rune_kit::Kit::neutral(cx.system_dark());
                crate::ui::tabs::strip(s, &k, width).key("strip")
            },
            (325., 40.),
            Env::new(dark, 1.),
        );
        // One badge with divider and gaps (35), two tabs (140 + 124),
        // two gaps (6) and the new-thread button (20).
        advance(&mut rt, 0.4);
        assert!(rt.find("t-project-/project").is_some());
        assert!(tab(&rt, 0).is_some() && tab(&rt, 1).is_some());
        assert!(rt.find("thread-switcher-trigger").is_none());
        rt.set_viewport((324., 40.), 1.);
        advance(&mut rt, 0.4);
        assert!(rt.find("thread-switcher-trigger").is_some());
    }
}

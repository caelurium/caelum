use super::*;

#[test]
fn fork_slash_command_uses_the_chosen_turn_and_preserves_the_parent_editor() {
    use caelum_core::application::{Command, Event, ForkBoundary, Reply, Summary};
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| s.live.as_mut().unwrap().app.sessions[0].remote_id = Some("parent".into()));
    fill(&mut rt, "live-draft-0", "Unsent café draft");
    fill(&mut rt, "live-draft-0", "/fork");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.overlay(),
        Some(crate::panels::Screen::Timeline)
    );
    rt.update(|s,_| {
        let live=s.live.as_mut().unwrap();
        assert_eq!(live.drafts[0].text,"Unsent café draft");
        let request=live.app.commands().into_iter().find(|(_,c)| matches!(c,Command::History(key,None) if key.id=="parent")).unwrap().0;
        let turns=["older","newer"].map(|id| serde_json::json!({"id":id,"status":"completed","items":[{"type":"userMessage","content":[{"type":"text","text":id}]}]}));
        live.apply(Event::Completed(request,Ok(Reply::History(caelum_protocol::SessionHistoryPage {data:turns.into(),next_cursor:None,is_working:Some(false),model:None,effort:None,agent:None}))));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("fork-turn-older").is_some());
    // The first Down picks the first row; the older turn is the second row.
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    rt.update(|s, _| {
        let live = s.live.as_mut().unwrap();
        let (id, source) = live
            .app
            .commands()
            .into_iter()
            .find_map(|(id, c)| match c {
                Command::Fork(key, ForkBoundary::CodexTurn(turn)) if turn == "older" => {
                    Some((id, key))
                }
                _ => None,
            })
            .expect("fork the older turn with the keyboard");
        let mut key = source.clone();
        key.id = "child".into();
        live.apply(Event::Completed(
            id,
            Ok(Reply::Forked {
                source,
                child: Summary {
                    key,
                    title: "Fork".into(),
                    options: Default::default(),
                    updated_at: None,
                    working: false,
                    parent_id: None,
                },
            }),
        ));
    });
    advance(&mut rt, 0.2);
    let l = rt.state.live.as_ref().unwrap();
    let child_index = caelum_core::application::Provider::ALL.len();
    assert_eq!(l.panels.overlay(), None);
    assert_eq!(l.app.selected, Some(child_index));
    assert_eq!(l.drafts[0].text, "Unsent café draft");
    assert!(l.drafts[child_index].text.is_empty());
}

#[test]
fn session_popover_roves_without_selecting_its_background_owner() {
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.sessions[1].remote_id = Some("background".into());
        l.app.sessions[0].conversation.set_working(true);
    });
    let (x, y) = rt.find("session-actions-1").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    click(&mut rt, "session-actions-1");
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
    let popup = element(&rt, "session-menu");
    assert!(
        popup
            .rect
            .iter()
            .zip(popup.visible)
            .all(|(a, b)| (*a - b).abs() < 1.0)
    );
    key(&mut rt, Key::Down, Mods::default());
    advance(&mut rt, 0.1);
    assert!(
        element(&rt, "pin-session").focused
            || element(&rt, "archive-session").focused
            || element(&rt, "refresh-history").focused
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "session-actions-1").focused);
    assert!(!rt.state.live.as_ref().unwrap().app.sessions[0].stopping());
    click(&mut rt, "session-actions-1");
    click(&mut rt, "refresh-history");
    assert_background_refresh(&mut rt);
}

#[test]
fn archive_toast_pauses_for_presented_keyboard_focus_then_expires() {
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| s.live.as_mut().unwrap().archive(1, true));
    advance(&mut rt, 0.3);
    let toast = element(&rt, "archive-toast").rect;
    let undo = element(&rt, "undo-archive").rect;
    let dismiss = element(&rt, "dismiss-archive").rect;
    let toast_mid = toast[1] + toast[3] * 0.5;
    let undo_mid = undo[1] + undo[3] * 0.5;
    let dismiss_mid = dismiss[1] + dismiss[3] * 0.5;
    assert!(
        (undo_mid - toast_mid).abs() <= 1.0 && (undo_mid - dismiss_mid).abs() <= 1.0,
        "undo button should be vertically centered in archive toast: toast={toast:?} undo={undo:?} dismiss={dismiss:?}"
    );
    for _ in 0..40 {
        key(&mut rt, Key::Tab, Mods::default());
        advance(&mut rt, 0.05);
        if element(&rt, "undo-archive").focused {
            break;
        }
    }
    assert!(element(&rt, "undo-archive").focused);
    let now = caelum_core::application::presentation::now();
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        assert_eq!(l.focus_key.as_deref(), Some("undo-archive"));
        assert!(!l.tick_archive(now + 30_000));
    });
    click(&mut rt, "live-draft-0");
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        assert!(l.tick_archive(now + 39_000));
        assert!(l.app.sessions[1].archived());
    });
    advance(&mut rt, 0.2);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("archive-toast"))
    );
}

#[test]
fn refresh_sessions_button_refreshes_every_open_session() {
    use caelum_core::application::{Command, Provider, Scope};
    let mut rt = live_runtime_size((800.0, 620.0));
    let mut background = 0;
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let app = &mut l.app;
        app.sessions[0].remote_id = Some("codex-session".into());
        app.sessions[1].remote_id = Some("opencode-session".into());
        app.projects.push(caelum_protocol::ProjectInfo {
            path: "/background".into(),
            name: "Background".into(),
        });
        background = app.new_session(Scope {
            project: "/background".into(),
            provider: Provider::OpenCode,
        });
        app.sessions[background].remote_id = Some("background-session".into());
        app.select(0);
        l.sync_editors();
    });

    click(&mut rt, "refresh-sessions");

    let app = &mut rt.state.live.as_mut().unwrap().app;
    assert!(app.sessions[0].loading());
    assert!(app.sessions[1].loading());
    assert!(app.sessions[background].loading());
    let commands = app.commands();
    assert!(commands.iter().any(|(_, command)| {
        matches!(command, Command::Choices(scope)
            if scope.project == "/background" && scope.provider == Provider::OpenCode)
    }));
    assert!(
        !commands
            .iter()
            .any(|(_, command)| matches!(command, Command::RegenerateTitle(_)))
    );
    assert_eq!(app.selected, Some(0));
}

#[test]
fn refresh_sessions_reloads_a_general_chat_with_no_projects() {
    use caelum_core::application::{Command, Provider};

    for archived in [false, true] {
        let mut rt = design_runtime("home-empty", (800.0, 620.0));
        rt.update(|s, _| {
            let l = crate::live::live_mut(s);
            assert!(l.app.projects.is_empty());
            let index = l.app.new_general_session(Provider::Codex);
            l.app.leave_conversation();
            if archived {
                l.app.archive(index, true);
            }
            l.app.sessions[index].remote_id = Some("unbound-chat".into());
            l.sync_editors();
        });
        advance(&mut rt, 0.2);
        if archived {
            click(&mut rt, "toggle-archived");
        }
        click(&mut rt, "refresh-sessions");
        let app = &mut crate::live::live_mut(&mut rt.state).app;
        let commands = app.commands();
        let resumed = commands
            .iter()
            .any(|(_, c)| matches!(c, Command::Resume(key) if key.id == "unbound-chat"));
        assert_eq!(resumed, !archived);
        if archived {
            let session = app
                .sessions
                .iter()
                .find(|s| s.remote_id.as_deref() == Some("unbound-chat"))
                .unwrap();
            assert!(commands.iter().any(|(_, c)| {
                matches!(c, Command::ListArchived(scope) if scope == &session.scope)
            }));
        }
    }
}

#[test]
fn external_session_detach_keeps_the_editor_and_reattaches_without_a_turn() {
    use caelum_core::application::{Command, ExternalSession};
    let mut rt = design_runtime("external-session", (800., 620.));
    fill(&mut rt, "live-draft-0", "unsent local note");
    let app = &mut crate::live::live_mut(&mut rt.state).app;
    let key = app.sessions[0].key().unwrap();
    app.commands();
    assert_eq!(element(&rt, "stop").label.as_deref(), Some("Cancel turn"));
    click(&mut rt, "external-session-action");
    advance(&mut rt, 0.1);
    assert!(rt.find("stop").is_none());
    let l = crate::live::live_mut(&mut rt.state);
    assert_eq!(
        l.app.sessions[0].external(),
        Some(ExternalSession::Detached)
    );
    assert_eq!(l.drafts[0].text, "unsent local note");
    assert!(
        !l.app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Cancel(_)))
    );
    click(&mut rt, "external-session-action");
    let l = crate::live::live_mut(&mut rt.state);
    let commands = l.app.commands();
    assert!(
        commands
            .iter()
            .any(|(_, c)| matches!(c, Command::Attach(k) if k == &key))
    );
    assert!(
        !commands
            .iter()
            .any(|(_, c)| matches!(c, Command::Send(..) | Command::Start(..)))
    );
}

#[test]
fn opencode_picker_prefers_the_running_session_in_the_current_checkout() {
    use caelum_core::application::{Command, Event, Provider, Reply, Summary};
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app.sessions[0].scope.provider = Provider::OpenCode;
        let mut elsewhere = l.app.sessions[0].scope.clone();
        elsewhere.project = "ssh://checkout/ssh-other/opencode".into();
        let other = l.app.new_background_session(elsewhere);
        l.app.sessions[other].remote_id = Some("ses_running".into());
        l.sync_editors();
    });
    fill(&mut rt, "live-draft-0", "/sessions");
    key(&mut rt, Key::Enter, Mods::default());
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        let (id, scope) = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, c)| match c {
                Command::List(scope) if scope.project == "/project" => Some((id, scope)),
                _ => None,
            })
            .unwrap();
        let row = |id: &str, working| Summary {
            key: scope.external_session(id).unwrap(),
            title: "Same title".into(),
            options: Default::default(),
            parent_id: None,
            updated_at: None,
            working,
        };
        l.apply(Event::Completed(
            id,
            Ok(Reply::Sessions(vec![
                row("ses_idle", false),
                row("ses_running", true),
            ])),
        ));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("provider-session-1").is_none());
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    let app = &mut crate::live::live_mut(&mut rt.state).app;
    let owner = app.sessions[app.selected.unwrap()].key().unwrap();
    assert_eq!(owner.scope.project, "/project");
    assert_eq!(owner.id, "ses_running");
    assert!(
        app.commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Attach(k) if k == &owner))
    );
}

#[test]
fn provider_picker_attaches_an_unlisted_exact_id_in_the_displayed_checkout() {
    use caelum_core::application::{Command, Provider};
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| crate::live::live_mut(s).app.sessions[0].scope.provider = Provider::OpenCode);
    fill(&mut rt, "live-draft-0", "/sessions");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    fill(
        &mut rt,
        "scoped-session-search",
        "opencode://session/ses_Outside",
    );
    click(&mut rt, "attach-external");
    let app = &mut crate::live::live_mut(&mut rt.state).app;
    let owner = app.sessions[app.selected.unwrap()].key().unwrap();
    assert_eq!(owner.scope.project, "/project");
    assert_eq!(owner.id, "ses_Outside");
    assert!(
        app.commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Attach(k) if k == &owner))
    );
}

#[test]
fn sessions_slash_command_opens_provider_history_and_resumes_a_selected_session() {
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        app.sessions[0].remote_id = Some("old-codex-session".into());
        app.sessions[0].title = "Earlier Codex work".into();
        app.sessions[0].invalidate_history();
    });
    fill(&mut rt, "live-draft-0", "/sessions");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);

    assert!(rt.state.live.as_ref().unwrap().panels.overlay().is_none());
    assert!(element(&rt, "scoped-session-search").focused);
    assert!(rt.find("provider-session-0").is_some());
    let commands = rt.state.live.as_mut().unwrap().app.commands();
    assert!(commands.iter().any(|(_, command)| {
        matches!(
            command,
            caelum_core::application::Command::ListArchived(scope)
                if scope.project == "/project"
                    && scope.provider == caelum_core::application::Provider::Codex
        )
    }));

    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert!(rt.state.live.as_ref().unwrap().commands.sessions.is_none());
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
    assert_eq!(rt.state.live.as_ref().unwrap().panels.overlay(), None);
    assert!(
        rt.state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .iter()
            .any(|(_, command)| matches!(
                command,
                caelum_core::application::Command::Resume(key)
                    if key.id == "old-codex-session"
            ))
    );
}

#[test]
fn a_provider_refresh_cannot_replace_the_highlight_or_the_opposite_split_draft() {
    use crate::live::{live, live_mut};
    for move_cursor in [false, true] {
        let mut rt = design_runtime("messages", (1280., 900.));
        fill(&mut rt, "live-draft-0", "Keep the primary draft");
        rt.update(|s, _| {
            let l = live_mut(s);
            for i in [1, 2] {
                l.app.sessions[i].scope = l.app.sessions[0].scope.clone();
                l.app.sessions[i].remote_id = Some(format!("remote-{i}"));
                l.app.sessions[i].title = format!("Matching history {i}");
            }
            crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
        });
        advance(&mut rt, 0.3);
        fill(&mut rt, "live-draft-1", "Keep the second draft");
        fill(&mut rt, "live-draft-1", "/sessions");
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.2);
        fill(&mut rt, "scoped-session-search", "matching history");
        if move_cursor {
            key(&mut rt, Key::Down, Mods::default());
        }
        let highlighted = if move_cursor { 2 } else { 1 };
        assert!(element(&rt, &format!("provider-session-{highlighted}")).item_selected);
        rt.update(|s, _| live_mut(s).app.sessions[highlighted].title = "Renamed".into());
        advance(&mut rt, 0.2);
        key(&mut rt, Key::Enter, Mods::default());
        assert!(element(&rt, "scoped-session-search").focused);
        assert_eq!(live(&rt.state).secondary_session(), Some(1));
        key(&mut rt, Key::Down, Mods::default());
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        let l = live(&rt.state);
        assert!(l.commands.sessions.is_none());
        assert_eq!(l.app.selected, Some(0));
        assert_eq!(l.secondary_session(), Some(3 - highlighted));
        assert_eq!(l.drafts[0].text, "Keep the primary draft");
        assert_eq!(l.drafts[1].text, "Keep the second draft");
        assert!(element(&rt, &format!("live-draft-{}", 3 - highlighted)).focused);
    }
}

#[test]
fn dismissing_provider_history_restores_sidebar_filters_visibility_and_draft() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        s.sidebar.set_open(false);
        let l = crate::live::live_mut(s);
        l.panels.archived = true;
        l.panels.sessions.replace_text("original filter");
    });
    fill(&mut rt, "live-draft-0", "Unsent work");
    fill(&mut rt, "live-draft-0", "/sessions");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert!(rt.state.sidebar.is_open());
    fill(&mut rt, "scoped-session-search", "other filter");
    key(&mut rt, Key::Escape, Mods::default());
    let l = crate::live::live(&rt.state);
    assert!(l.commands.sessions.is_none());
    assert!(!rt.state.sidebar.is_open());
    assert_eq!(l.panels.sessions.text, "original filter");
    assert!(l.panels.archived);
    assert_eq!(l.drafts[0].text, "Unsent work");
}

#[test]
fn launcher_opens_a_worktree_in_the_focused_pane_and_preserves_its_draft() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    fill(&mut rt, "live-draft-0", "Leave this in the primary pane");
    rt.update(|s, _| crate::split::open_session(s, 1, crate::split::SplitOrientation::Horizontal));
    advance(&mut rt, 0.3);
    let mut created: Option<usize> = None;
    for _ in 0..2 {
        show_launcher(&mut rt);
        fill(&mut rt, "launch-search", "rune key-navigation");
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        let l = crate::live::live(&rt.state);
        let index = l.secondary_session().unwrap();
        assert_eq!(l.app.selected, Some(0));
        assert_eq!(l.drafts[0].text, "Leave this in the primary pane");
        assert_eq!(
            l.app.sessions[index].scope.project,
            "/worktrees/rune/key-navigation"
        );
        let field = format!("live-draft-{index}");
        assert!(element(&rt, &field).focused);
        if let Some(previous) = created {
            assert_ne!(index, previous);
            assert!(l.drafts[index].text.is_empty());
            assert_eq!(l.drafts[previous].text, "The worktree draft");
        } else {
            created = Some(index);
            fill(&mut rt, &field, "The worktree draft");
        }
    }
}

#[test]
fn launcher_focuses_an_empty_project_draft_and_new_preserves_it_after_typing() {
    let mut rt = live_runtime();
    fill(&mut rt, "live-draft-0", "Keep my original draft");
    key(
        &mut rt,
        Key::Command('n'),
        Mods {
            cmd: true,
            shift: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.3);
    click(&mut rt, "launch-provider-opencode");
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.launch_provider,
        caelum_core::application::Provider::OpenCode
    );
    fill(&mut rt, "launch-search", "project");
    click(&mut rt, &crate::code_view::source_key("/project", "launch"));
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(1));
    rt.paste("OpenCode draft");
    advance(&mut rt, 0.1);
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[1].text,
        "OpenCode draft"
    );
    key(
        &mut rt,
        Key::Command('n'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().app.sessions.len(),
        caelum_core::application::Provider::ALL.len() + 1
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Keep my original draft"
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[1].text,
        "OpenCode draft"
    );
}

#[test]
fn closing_local_sessions_and_undo_keep_the_workspace_editable() {
    for dialog in [false, true] {
        let mut rt = live_runtime();
        click(&mut rt, "live-draft-0");
        rt.paste("Keep the archived draft café ☁️");
        click(&mut rt, "live-session-1");
        click(&mut rt, "live-draft-1");
        rt.paste("Independent background draft");
        click(&mut rt, "live-session-0");
        if dialog {
            click(&mut rt, "session-actions-0");
            click(&mut rt, "archive-session");
            advance(&mut rt, 0.4);
        } else {
            close_session(&mut rt, 0);
        }
        let live = rt.state.live.as_ref().unwrap();
        assert!(live.app.sessions[0].archived());
        assert_eq!(live.app.selected, Some(1));
        assert_eq!(
            live.app.sessions.len(),
            caelum_core::application::Provider::ALL.len()
        );
        assert!(live.panels.overlay().is_none());
        assert_eq!(live.drafts[1].text, "Independent background draft");
        element(&rt, "live-draft-1");
        close_session(&mut rt, 1);
        assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(2));
        element(&rt, "live-draft-2");
        rt.paste("Replacement draft");
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.live.as_ref().unwrap().drafts[2].text,
            "Replacement draft"
        );
        click(&mut rt, "undo-archive");
        let live = rt.state.live.as_ref().unwrap();
        assert_eq!(live.app.selected, Some(1));
        assert!(!live.app.sessions[1].archived());
        assert_eq!(live.drafts[1].text, "Independent background draft");
        assert_eq!(live.drafts[0].text, "Keep the archived draft café ☁️");
        assert_eq!(live.drafts[2].text, "Replacement draft");
        click(&mut rt, "live-session-1");
        click(&mut rt, "live-draft-1");
        rt.paste(" after undo");
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.live.as_ref().unwrap().drafts[1]
                .text
                .ends_with(" after undo")
        );

        click(&mut rt, "toggle-archived");
        advance(&mut rt, 0.4);
        click(&mut rt, "live-session-0");
        click(&mut rt, "session-actions-0");
        click(&mut rt, "archive-session");
        let live = rt.state.live.as_ref().unwrap();
        assert!(!live.panels.archived);
        assert!(!live.app.sessions[0].archived());
        assert_eq!(live.app.selected, Some(0));
        assert_eq!(live.drafts[0].text, "Keep the archived draft café ☁️");
    }
}

#[test]
fn closing_provider_sessions_handles_completion_failure_and_selection_changes() {
    use caelum_core::application::{Command, Event, Provider, Reply};
    for provider in Provider::ALL {
        let mut rt = live_runtime();
        rt.update(|s, _| {
            let session = &mut s.live.as_mut().unwrap().app.sessions[0];
            session.scope.provider = provider;
            session.remote_id = Some("remote-session".into());
        });
        click(&mut rt, "live-draft-0");
        rt.paste("Provider draft");
        close_session(&mut rt, 0);
        let live = rt.state.live.as_mut().unwrap();
        assert!(live.app.sessions[0].archiving());
        assert_eq!(live.app.selected, Some(0));
        let (request, command) = live.app.commands().pop().unwrap();
        assert!(matches!(command, Command::Archive(key, true)
            if key.scope.provider == provider && key.id == "remote-session"));
        rt.update(|s, _| {
            s.live
                .as_mut()
                .unwrap()
                .apply(Event::Completed(request, Err("Offline".into())));
        });
        let session = &rt.state.live.as_ref().unwrap().app.sessions[0];
        assert!(!session.archived() && !session.archiving());
        assert_eq!(session.error.as_deref(), Some("Offline"));
        element(&rt, "live-draft-0");

        close_session(&mut rt, 0);
        let request = rt
            .state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .pop()
            .unwrap()
            .0;
        click(&mut rt, "live-session-1");
        click(&mut rt, "live-draft-1");
        rt.paste("Still writing here");
        rt.update(|s, _| {
            s.live
                .as_mut()
                .unwrap()
                .apply(Event::Completed(request, Ok(Reply::Done)));
        });
        assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(1));
        assert_eq!(
            rt.state.live.as_ref().unwrap().app.sessions.len(),
            caelum_core::application::Provider::ALL.len()
        );
        assert_eq!(rt.state.live.as_ref().unwrap().app.last_archived(), Some(0));
        advance(&mut rt, 0.4);
        click(&mut rt, "undo-archive");
        let (request, command) = rt
            .state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .pop()
            .unwrap();
        assert!(matches!(command, Command::Archive(_, false)));
        rt.update(|s, _| {
            s.live
                .as_mut()
                .unwrap()
                .apply(Event::Completed(request, Ok(Reply::Done)));
        });
        advance(&mut rt, 0.4);
        assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(1));
        assert_eq!(
            rt.state.live.as_ref().unwrap().drafts[1].text,
            "Still writing here"
        );
        click(&mut rt, "live-session-0");
        click(&mut rt, "live-draft-0");
        rt.paste(" after restore");
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.live.as_ref().unwrap().drafts[0].text,
            "Provider draft after restore"
        );

        click(&mut rt, "session-actions-0");
        click(&mut rt, "archive-session");
        let request = rt
            .state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .pop()
            .unwrap()
            .0;
        rt.update(|s, _| {
            s.live
                .as_mut()
                .unwrap()
                .apply(Event::Completed(request, Ok(Reply::Done)));
        });
        advance(&mut rt, 0.4);
        let live = rt.state.live.as_ref().unwrap();
        assert_eq!(live.app.selected, Some(1));
        assert_eq!(
            live.app.sessions.len(),
            caelum_core::application::Provider::ALL.len()
        );
        assert_eq!(live.drafts[1].text, "Still writing here");

        click(&mut rt, "toggle-archived");
        click(&mut rt, "live-session-0");
        click(&mut rt, "session-actions-0");
        click(&mut rt, "archive-session");
        let (request, command) = rt
            .state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .pop()
            .unwrap();
        assert!(matches!(command, Command::Archive(_, false)));
        rt.update(|s, _| {
            s.live
                .as_mut()
                .unwrap()
                .apply(Event::Completed(request, Ok(Reply::Done)));
        });
        advance(&mut rt, 0.4);
        let live = rt.state.live.as_ref().unwrap();
        assert!(!live.app.sessions[0].archived());
        assert_eq!(live.app.selected, Some(0));
        assert!(!live.panels.archived);
    }
}

#[test]
fn deleting_an_archived_session_requires_confirmation() {
    use caelum_core::application::{Command, Event, Reply};

    let mut rt = live_runtime();
    rt.update(|s, _| {
        let live = s.live.as_mut().unwrap();
        live.app.sessions[0].remote_id = Some("remote-session".into());
        live.app.sessions[0].title =
            "A very long session title that must wrap inside the permanent deletion confirmation"
                .into();
        live.app.archive(0, true);
        let request = live
            .app
            .commands()
            .into_iter()
            .find(|(_, command)| matches!(command, Command::Archive(..)))
            .unwrap()
            .0;
        live.app.apply(Event::Completed(request, Ok(Reply::Done)));
        live.app.dismiss_archive(0);
        live.app.select(0);
        live.panels.archived = true;
    });
    advance(&mut rt, 0.3);

    click(&mut rt, "session-actions-0");
    click(&mut rt, "delete-session");
    element(&rt, "confirm-delete-session");
    let dialog = element(&rt, "delete-session-dialog");
    let description = element(&rt, "delete-session-description");
    assert!(description.rect[3] > 20.0, "confirmation copy should wrap");
    assert!(description.rect[0] >= dialog.rect[0]);
    assert!(description.rect[0] + description.rect[2] <= dialog.rect[0] + dialog.rect[2]);
    click(&mut rt, "cancel-delete-session");
    let commands = rt.state.live.as_mut().unwrap().app.commands();
    assert!(
        commands
            .iter()
            .all(|(_, command)| !matches!(command, Command::DeleteSession(_)))
    );
    assert!(!rt.state.live.as_ref().unwrap().app.sessions[0].forgotten());

    close_session(&mut rt, 0);
    element(&rt, "confirm-delete-session");
    click(&mut rt, "confirm-delete-session");
    let (request, command) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .into_iter()
        .find(|(_, command)| matches!(command, Command::DeleteSession(_)))
        .unwrap();
    assert!(matches!(command, Command::DeleteSession(key) if key.id == "remote-session"));
    assert!(!rt.state.live.as_ref().unwrap().app.sessions[0].forgotten());

    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .apply(Event::Completed(request, Ok(Reply::Done)));
    });
    advance(&mut rt, 0.4);
    let live = rt.state.live.as_ref().unwrap();
    assert!(live.app.sessions[0].forgotten());
    assert_ne!(live.app.selected, Some(0));
    assert!(!live.panels.archived);
}

#[test]
fn live_creation_streaming_and_failed_submissions_preserve_independent_editors() {
    use caelum_core::application::{Command, Event, Options, Reply, SessionKey, Summary};
    let mut rt = live_runtime();
    click(&mut rt, "live-draft-0");
    rt.paste("First real prompt");
    key(&mut rt, Key::Enter, Mods::default());
    let (request, command) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .pop()
        .unwrap();
    let Command::Start(scope, _) = command else {
        panic!("expected creation")
    };
    rt.paste("Next draft");
    click(&mut rt, "live-session-1");
    click(&mut rt, "live-draft-1");
    rt.paste("Other provider draft");
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.apply(Event::Completed(
            request,
            Ok(Reply::Session(Summary {
                updated_at: None,
                key: SessionKey {
                    scope,
                    id: "thread-1".into(),
                },
                title: "Created".into(),
                working: false,
                parent_id: None,
                options: Options::default(),
            })),
        ))
    });
    let (send, command) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .pop()
        .unwrap();
    assert!(matches!(command, Command::Send(_, ref prompt, ..) if prompt == "First real prompt"));
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        app.apply(Event::Completed(send, Ok(Reply::Done)));
        app.apply(Event::Codex(caelum_protocol::CodexEvent {
            project_path: "/project".into(), method: "item/agentMessage/delta".into(), request_id: None,
            params: serde_json::json!({ "threadId": "thread-1", "itemId": "answer", "delta": "Background response" }),
        }));
    });
    advance(&mut rt, 0.5);
    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(live.app.selected, Some(1));
    assert_eq!(live.drafts[0].text, "Next draft");
    assert_eq!(live.drafts[1].text, "Other provider draft");
    assert_eq!(
        live.app.sessions[0].conversation.entries[1].text,
        "Background response"
    );
    key(&mut rt, Key::Enter, Mods::default());
    let (request, _) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .pop()
        .unwrap();
    rt.paste("Newer unsent draft");
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.apply(Event::Completed(
            request,
            Err("Provider unavailable".into()),
        ))
    });
    advance(&mut rt, 0.2);
    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(live.drafts[1].text, "Newer unsent draft");
    assert_eq!(
        live.app.sessions[1].failed_prompt.as_deref(),
        Some("Other provider draft")
    );
    click(&mut rt, "live-session-0");
    assert_eq!(rt.state.live.as_ref().unwrap().drafts[0].text, "Next draft");
}

#[test]
fn live_navigation_restores_reading_position_and_approval_decisions_keep_their_owner() {
    use caelum_core::application::{Command, Event, Provider};
    let mut rt = live_runtime();
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        app.sessions[0].remote_id = Some("thread-1".into());
        app.sessions[0].conversation.history(Provider::Codex, &[serde_json::json!({
            "status":"completed", "items":[{"id":"long","type":"agentMessage","text":"A paragraph worth reading.\n\n".repeat(90)}]
        })], false);
    });
    advance(&mut rt, 0.5);
    let (x, y) = rt.find("live-transcript-0").unwrap();
    rt.wheel(x, y, 300.0);
    advance(&mut rt, 0.2);
    let position = element(&rt, "live-entry-0-codex-long").rect[1];
    click(&mut rt, "live-session-1");
    click(&mut rt, "live-session-0");
    advance(&mut rt, 0.5);
    assert!((element(&rt, "live-entry-0-codex-long").rect[1] - position).abs() < 1.0);
    assert_eq!(rt.scroll_at_bottom("live-transcript-0"), Some(false));
    rt.update(|s, tx| {
        s.live.as_mut().unwrap().app.apply(Event::Approvals(vec![
            caelum_protocol::ApprovalPrompt {
                attempt: "fixture".into(),
                repeatable: None,
                supports_allow_always: false,
                provider: "codex".into(),
                project_path: "/project".into(),
                session_id: Some("thread-1".into()),
                request_id: "one".into(),
                summary: "Run command?".into(),
                description: "cargo test".into(),
            },
        ]));
        tx.scroll_to_bottom_instant("live-transcript-0");
    });
    advance(&mut rt, 0.3);
    click(&mut rt, "allow-once-one");
    let (_, command) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .pop()
        .unwrap();
    assert!(
        matches!(command, Command::Approve(prompt, caelum_protocol::ApprovalDecision::AllowOnce)
        if prompt.project_path == "/project" && prompt.session_id.as_deref() == Some("thread-1") && prompt.request_id == "one")
    );
}

use super::*;
use caelum_core::application::{Command, Event, FeedSession, OpenCodeMove, Provider, Reply};
use caelum_protocol::ProjectInfo;
use serde_json::json;

#[test]
fn relocated_chat_switches_sidebar_sections_without_replacing_its_tab() {
    use crate::live::{live, live_mut};

    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.fixture = true;
        l.app.preferences.default_provider = Provider::OpenCode;
        crate::live::new_general_session(s);
        let app = &mut live_mut(s).app;
        let index = app.selected.unwrap();
        app.sessions[index].remote_id = Some("ses_chat".into());
    });
    advance(&mut rt, 0.3);
    let index = live(&rt.state).app.selected.unwrap();
    let row = FeedSession::Local(index);
    let tab = format!("t-local-{index}");
    let item = format!("live-session-{index}");
    fill(&mut rt, &format!("live-draft-{index}"), "Keep this draft");
    assert!(element(&rt, "nav-chats").item_selected);
    assert!(rt.find(&tab).is_some());
    assert!(rt.find("t-local-0").is_none());
    assert!(rt.find(&item).is_some());
    let tabs = live(&rt.state).app.open_tabs.clone();
    let local_id = live(&rt.state).app.sessions[index].local_id;

    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.refresh_session(index);
        let (request, from) = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, command)| match command {
                Command::Resume(key) if key.id == "ses_chat" => Some((id, key)),
                _ => None,
            })
            .unwrap();
        l.apply(Event::Completed(
            request,
            Ok(Reply::SessionMoved(OpenCodeMove {
                from,
                linked_worktree: false,
                archived: false,
                project: l.app.projects[0].clone(),
            })),
        ));
    });
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert!(!element(&rt, "nav-chats").item_selected);
    assert!(rt.find(&item).is_some());
    assert!(rt.find(&tab).is_some());
    assert!(rt.find("t-local-0").is_some());
    assert_eq!(l.app.open_tabs, tabs);
    assert_eq!(l.app.selected, Some(index));
    assert_eq!(l.app.sessions[index].local_id, local_id);
    assert_eq!(l.app.sessions[index].remote_id.as_deref(), Some("ses_chat"));
    assert_eq!(l.drafts[index].text, "Keep this draft");
    assert_eq!(row.project_group(&l.app), Some("/project"));
    assert!(!l.app.general_sidebar_sessions("", false).contains(&row));
    assert!(
        l.app
            .sidebar_sessions(Some("/project"), "", false)
            .contains(&row)
    );
}

#[test]
fn moved_session_keeps_native_draft_selection_undo_and_reading_position() {
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| {
        let live = s.live.as_mut().unwrap();
        live.fixture = true;
        let session = &mut live.app.sessions[0];
        session.scope.provider = Provider::OpenCode;
        session.remote_id = Some("ses_moved".into());
        session.conversation.history(Provider::OpenCode, &(0..60).map(|n| {
            json!({"id":format!("prompt-{n}"), "type":"user", "text":format!("Prompt {n}: keep the reading position")})
        }).collect::<Vec<_>>(), false);
    });
    advance(&mut rt, 0.6);
    fill(&mut rt, "live-draft-0", "Keep this café draft");

    rt.settle_all();
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| {
        s.live.as_mut().unwrap().drafts[0].set_selection(2, 8);
        tx.scroll_center_in_instant("live-transcript-0", "live-entry-0-opencode-prompt-25");
    });
    advance(&mut rt, 0.3);
    let anchor = element(&rt, "live-entry-0-opencode-prompt-25").rect[1];
    assert_eq!(rt.scroll_at_bottom("live-transcript-0"), Some(false));
    rt.update(|s, _| s.live.as_mut().unwrap().app.refresh(0));
    let (request, from) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .into_iter()
        .find_map(|(id, command)| {
            if let Command::Resume(key) = command {
                Some((id, key))
            } else {
                None
            }
        })
        .unwrap();
    rt.update(|s, _| {
        s.live.as_mut().unwrap().apply(Event::Completed(
            request,
            Ok(Reply::SessionMoved(OpenCodeMove {
                from,
                linked_worktree: true,
                archived: false,
                project: ProjectInfo {
                    path: "/linked".into(),
                    name: "Linked checkout".into(),
                },
            })),
        ));
    });
    advance(&mut rt, 0.3);
    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(live.app.selected, Some(0));
    assert_eq!(live.app.active_project.as_deref(), Some("/linked"));
    assert_eq!(live.drafts[0].text, "Keep this café draft");
    assert_eq!((live.drafts[0].anchor, live.drafts[0].focus), (2, 8));

    let current = element(&rt, "live-entry-0-opencode-prompt-25").rect[1];
    assert!(
        (current - anchor).abs() < 1.0,
        "reading anchor moved: {anchor} -> {current}"
    );
    assert_eq!(rt.scroll_at_bottom("live-transcript-0"), Some(false));
    key(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    assert!(rt.state.live.as_ref().unwrap().drafts[0].text.is_empty());
}

use super::*;
use caelum_core::application::{
    Command, Event, ExportFormat, ForkBoundary, Reply, SessionKey, Summary,
};
use serde_json::json;

#[test]
fn inline_rename_and_export_save_panel_keep_their_captured_session() {
    let mut rt = live_runtime();
    rt.update(|s, _| s.live.as_mut().unwrap().app.sessions[0].remote_id = Some("parent".into()));
    fill(&mut rt, "live-draft-0", "preserve this draft");
    fill(&mut rt, "live-draft-0", "/rename");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.1);
    assert!(element(&rt, "rename-title").focused);
    assert!(rt.state.live.as_ref().unwrap().panels.overlay().is_none());
    fill(&mut rt, "rename-title", "My café session");
    key(&mut rt, Key::Enter, Mods::default());
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let (id, owner) = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, c)| match c {
                Command::Rename(key, title) if title == "My café session" => Some((id, key)),
                _ => None,
            })
            .unwrap();
        assert_eq!(owner.id, "parent");
        l.apply(Event::Completed(id, Ok(Reply::Done)));
        assert_eq!(l.drafts[0].text, "preserve this draft");
        assert_eq!(l.app.sessions[0].title, "My café session");
    });
    fill(&mut rt, "live-draft-0", "/export json");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(rt.file_dialog().is_some());
    rt.update(|s, _| s.live.as_mut().unwrap().app.select(1));
    rt.resolve_file_dialog(Some("/example/conversation.json".into()))
        .unwrap();
    advance(&mut rt, 0.1);
    let l = rt.state.live.as_mut().unwrap();
    assert!(l.app.commands().iter().any(|(_,c)|matches!(c,Command::Export(owner,title,ExportFormat::Json,path) if owner.id=="parent" && title=="My café session" && path==std::path::Path::new("/example/conversation.json"))));
    assert_eq!(l.app.selected, Some(1));
    assert_eq!(l.drafts[0].text, "preserve this draft");
}

#[test]
fn background_row_rename_retries_provider_error_without_switching_conversations() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        s.sidebar.set_open(true);
        crate::live::live_mut(s).app.sessions[1].remote_id = Some("background".into());
    });
    fill(&mut rt, "live-draft-0", "Primary draft");
    secondary(&mut rt, "live-session-1");
    choose_context(&mut rt, "Rename session…");
    assert!(element(&rt, "rename-title").path.contains("sidebar-list"));
    fill(&mut rt, "rename-title", " ");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(rt.elements().iter().any(|e| e.role == "alert"));
    fill(&mut rt, "rename-title", "Background title");
    key(&mut rt, Key::Enter, Mods::default());
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        let (id, _) = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Rename(key, _) if key.id == "background"))
            .unwrap();
        l.apply(Event::Completed(id, Err("Provider unavailable".into())));
    });
    advance(&mut rt, 0.1);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.role == "alert" && e.text.as_deref() == Some("Provider unavailable"))
    );
    key(&mut rt, Key::Enter, Mods::default());
    let retry = crate::live::live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Rename(key, title) if key.id == "background" && title == "Background title"))
        .unwrap().0;
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.1);
    assert!(rt.find("rename-title").is_none());
    assert!(element(&rt, "session-actions-1").focused);
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app.sessions[1].remote_id = Some("replacement".into());
        l.apply(Event::Completed(retry, Ok(Reply::Done)));
        assert_ne!(l.app.sessions[1].title, "Background title");
    });
    let l = crate::live::live(&rt.state);
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.drafts[0].text, "Primary draft");
}

#[test]
fn split_rename_completes_for_the_secondary_after_focus_returns_to_primary() {
    let mut rt = live_runtime_size((1280., 1000.));
    fill(&mut rt, "live-draft-0", "Primary draft");
    rt.update(|s, _| {
        crate::live::live_mut(s).app.sessions[1].remote_id = Some("secondary".into());
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "live-draft-1", "Secondary draft");
    fill(&mut rt, "live-draft-1", "/rename");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.1);
    fill(&mut rt, "rename-title", "Secondary title");
    key(&mut rt, Key::Enter, Mods::default());
    click(&mut rt, "split-target-primary");
    click(&mut rt, "live-draft-0");
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        let (id, _) = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Rename(key, _) if key.id == "secondary"))
            .unwrap();
        l.apply(Event::Completed(id, Ok(Reply::Done)));
    });
    advance(&mut rt, 0.2);
    let l = crate::live::live(&rt.state);
    assert_eq!(l.app.sessions[1].title, "Secondary title");
    assert_eq!(l.drafts[1].text, "Secondary draft");
    assert_eq!(l.drafts[0].text, "Primary draft");
    assert!(element(&rt, "live-draft-0").focused);
}

#[test]
fn overview_row_rename_edits_that_row_and_keeps_overview_open() {
    let mut rt = design_runtime("conversation-overview", (1280., 1000.));
    reveal(&mut rt, "overview-session-3");
    secondary(&mut rt, "overview-session-3");
    choose_context(&mut rt, "Rename session…");
    assert!(
        element(&rt, "rename-title")
            .path
            .contains("overview-scroll")
    );
    fill(&mut rt, "rename-title", "Saved from Overview");
    key(&mut rt, Key::Enter, Mods::default());
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        let (id, _) = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Rename(key, _) if key.id == "fixture-3"))
            .unwrap();
        l.apply(Event::Completed(id, Ok(Reply::Done)));
        assert_eq!(l.app.sessions[3].title, "Saved from Overview");
        assert_eq!(l.app.selected, Some(0));
        assert_eq!(l.panels.screen, crate::panels::Screen::Overview);
    });
}
#[test]
fn edit_opens_a_prefilled_independent_composer_and_rewind_requires_a_separate_confirmation() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| s.live.as_mut().unwrap().app.sessions[0].remote_id = Some("parent".into()));
    for command in ["/rewind", "/edit"] {
        fill(&mut rt, "live-draft-0", command);
        key(&mut rt, Key::Enter, Mods::default());
        rt.update(|s,_|{
            let l=s.live.as_mut().unwrap();
            let page=l.app.commands().into_iter().find(|(_,c)|matches!(c,Command::CodexControlHistory(k,_) if k.id=="parent")).unwrap().0;
            l.apply(Event::Completed(page,Ok(Reply::History(caelum_protocol::SessionHistoryPage{
                data:vec![json!({"id":"turn","status":"completed","items":[{"id":"user","type":"userMessage","content":[{"type":"text","text":"Original prompt"}]}]})],next_cursor:None,is_working:Some(false),agent:None,model:None,effort:None
            }))));
        });
        advance(&mut rt, 0.1);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.1);
        if command == "/rewind" {
            assert!(rt.find("rewind-history").is_some());
            assert!(rt.find("rewind-files").is_none());
            assert!(
                rt.state
                    .live
                    .as_mut()
                    .unwrap()
                    .app
                    .commands()
                    .iter()
                    .all(|(_, c)| !matches!(c, Command::Rewind { .. }))
            );
            key(&mut rt, Key::Escape, Mods::default());
            assert!(rt.state.live.as_ref().unwrap().panels.modal().is_none());
            key(&mut rt, Key::Escape, Mods::default());
        } else {
            rt.update(|s, _| {
                let l = s.live.as_mut().unwrap();
                let (id, source, text, attachments) = l
                    .app
                    .commands()
                    .into_iter()
                    .find_map(|(id, c)| match c {
                        Command::EditBranch(k, ForkBoundary::CodexBefore(turn), text, a)
                            if turn == "turn" =>
                        {
                            Some((id, k, text, a))
                        }
                        _ => None,
                    })
                    .unwrap();
                let child = Summary {
                    key: SessionKey {
                        scope: source.scope.clone(),
                        id: "child".into(),
                    },
                    title: "Edited branch".into(),
                    updated_at: None,
                    working: false,
                    parent_id: None,
                    options: Default::default(),
                };
                l.apply(Event::Completed(
                    id,
                    Ok(Reply::EditableBranch {
                        source,
                        child,
                        text,
                        attachments,
                    }),
                ));
            });
            let child_index = caelum_core::application::Provider::ALL.len();
            assert_eq!(
                rt.state.live.as_ref().unwrap().drafts[child_index].text,
                "Original prompt"
            );
            assert_eq!(
                rt.state.live.as_ref().unwrap().app.selected,
                Some(child_index)
            );
        }
    }
}

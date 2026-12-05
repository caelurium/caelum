use super::*;
use crate::{
    live::{live, live_mut},
    split,
};
use caelum_core::application::{Command, Entry, EntryKind, Event, HistoryAction, Reply};
use serde_json::json;

#[test]
fn timeline_navigation_and_composer_input_stay_with_their_split_panes() {
    let mut rt = live_runtime_size((1440., 960.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[1].conversation.entries.push(Entry::new(
            "secondary-prompt".into(),
            EntryKind::User,
            "Secondary only".into(),
            true,
        ));
        l.app.sessions[1].conversation.set_working(true);
        split::open_session(s, 1, split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.3);
    fill(&mut rt, "live-draft-1", "Keep this draft");
    fill(&mut rt, "live-draft-1", "/timeline");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).commands.turns.as_ref().unwrap().index, 1);
    assert!(element(&rt, "timeline-search").focused);
    assert_eq!(live(&rt.state).drafts[1].text, "Keep this draft");
    fill(&mut rt, "live-draft-1", "Continue drafting");
    key(&mut rt, Key::Down, Mods::default());
    assert!(rt.find("timeline-search").is_some());
    click(&mut rt, "choose-timeline-secondary-prompt");
    assert!(live(&rt.state).panels.overlay().is_none());
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert_eq!(split::composer_target(live(&rt.state)), Some(1));
    assert_eq!(live(&rt.state).drafts[1].text, "Continue drafting");
    assert!(live(&rt.state).app.sessions[1].working());
    assert!(!live(&rt.state).app.sessions[1].stopping());
    click(&mut rt, "split-heading-1");
    assert!(element(&rt, "timeline-search").focused);
    key(&mut rt, Key::Escape, Mods::default());
    assert!(live(&rt.state).panels.overlay().is_none());
    rt.repeat_key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    assert!(!live(&rt.state).app.sessions[1].stopping());
}

#[test]
fn a_late_split_edit_creates_the_child_without_replacing_the_newly_focused_draft() {
    split_edit(true);
}

#[test]
fn a_foreground_split_edit_opens_the_child_in_its_source_pane() {
    split_edit(false);
}

fn split_edit(switch_away: bool) {
    let mut rt = live_runtime_size((1440., 960.));
    rt.update(|s, _| {
        live_mut(s).app.sessions[1].remote_id = Some("secondary".into());
        split::open_session(s, 1, split::SplitOrientation::Vertical);
        assert!(crate::commands::history(
            s,
            1,
            HistoryAction::Edit,
            Some("opencode-msg_source".into())
        ));
        let l = live_mut(s);
        let (id, _) = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c,Command::History(key, None) if key.id == "secondary"))
            .unwrap();
        l.apply(Event::Completed(
            id,
            Ok(Reply::History(caelum_protocol::SessionHistoryPage {
                data: vec![json!({"id":"msg_source","type":"user","text":"Original prompt"})],
                next_cursor: None,
                is_working: Some(false),
                model: None,
                agent: None,
                effort: None,
            })),
        ));
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "choose-fork-before-msg_source");
    rt.update(|s, _| {
        if switch_away {
            split::focus_pane(s, split::ActivePane::Primary);
        }
        let l = live_mut(s);
        let (id, source, text, attachments) = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, c)| match c {
                Command::EditBranch(source, _, text, attachments) => {
                    Some((id, source, text, attachments))
                }
                _ => None,
            })
            .unwrap();
        let mut key = source.clone();
        key.id = "child".into();
        l.apply(Event::Completed(
            id,
            Ok(Reply::EditableBranch {
                source,
                child: caelum_core::application::Summary {
                    key,
                    title: "Edited".into(),
                    options: Default::default(),
                    updated_at: None,
                    working: false,
                    parent_id: None,
                },
                text,
                attachments,
            }),
        ));
    });
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(0));
    let child = l.drafts.len() - 1;
    assert_eq!(
        split::composer_target(l),
        Some(if switch_away { 0 } else { child })
    );
    assert_eq!(
        l.split.visible_secondary(),
        Some(&split::SecondaryPane::Session(if switch_away {
            1
        } else {
            child
        }))
    );
    assert_eq!(l.drafts.last().unwrap().text, "Original prompt");
}

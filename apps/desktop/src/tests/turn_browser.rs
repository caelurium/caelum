use super::*;
use crate::{
    live::{live, live_mut},
    split,
};
use caelum_core::application::{
    Command, Entry, EntryKind, Event, HistoryAction, Provider, Reply, Summary,
};
use serde_json::json;

fn prompt(n: usize) -> serde_json::Value {
    json!({
        "id": format!("prompt-{n}"),
        "status": "completed",
        "items": [{
            "id": format!("user-{n}"),
            "type": "userMessage",
            "content": [{"text": format!("Prompt {n}: preserve the reading position.")}]
        }]
    })
}

fn history_page(
    range: std::ops::Range<usize>,
    next: Option<&str>,
) -> caelum_protocol::SessionHistoryPage {
    caelum_protocol::SessionHistoryPage {
        data: range.map(prompt).collect(),
        next_cursor: next.map(str::to_owned),
        is_working: Some(false),
        model: None,
        effort: None,
        agent: None,
    }
}

fn revealed(rt: &Runtime<Workspace>, key: &str) -> bool {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .is_some_and(|e| e.visible[3] >= e.rect[3] - 1.0)
}

fn seed_prompts(rt: &mut Runtime<Workspace>, count: usize) {
    rt.update(|s, _| {
        let l = live_mut(s);
        let turns: Vec<_> = (0..count).map(prompt).collect();
        l.app.sessions[0]
            .conversation
            .history(Provider::Codex, &turns, false);
    });
}

#[test]
fn timeline_reveals_the_current_turn_once_without_stealing_search_focus() {
    let mut rt = live_runtime_size((1280., 1000.));
    seed_prompts(&mut rt, 60);
    rt.update(|s, _| {
        let l = live_mut(s);
        l.current_prompt = Some("codex-user-42".into());
        crate::commands::open_timeline(s);
    });
    advance(&mut rt, 0.4);
    assert!(element(&rt, "timeline-search").focused);
    let current = element(&rt, "choose-timeline-codex-user-42");
    assert!(
        current.visible[3] >= current.rect[3] - 1.0,
        "current turn was not revealed: {current:?}"
    );
    let kit = crate::theme::kit(true);
    assert_eq!(
        current.fill, kit.c.pressed,
        "current row uses the selection fill"
    );

    // Reading away from the current turn must stay where the reader put it.
    rt.update(|_, tx| tx.scroll_to_y("timeline-scroll", 0.0));
    advance(&mut rt, 0.4);
    assert_eq!(rt.scroll_at_bottom("timeline-scroll"), Some(false));
    assert!(!revealed(&rt, "choose-timeline-codex-user-42"));
    advance(&mut rt, 0.6);
    assert!(
        !revealed(&rt, "choose-timeline-codex-user-42"),
        "the timeline jumped back to the current turn"
    );
    assert!(element(&rt, "timeline-search").focused);
}

#[test]
fn timeline_down_from_no_selection_starts_at_the_first_filtered_turn() {
    let mut rt = live_runtime_size((1280., 1000.));
    seed_prompts(&mut rt, 3);
    rt.update(|s, _| crate::commands::open_timeline(s));
    advance(&mut rt, 0.3);
    fill(&mut rt, "timeline-search", "Prompt");
    assert!(element(&rt, "timeline-search").focused);
    assert_eq!(
        element(&rt, "choose-timeline-codex-user-0").fill,
        rune::Color::TRANSPARENT,
        "filtering clears the selection highlight"
    );
    key(&mut rt, Key::Down, Mods::default());
    advance(&mut rt, 0.4);
    let kit = crate::theme::kit(true);
    let first = element(&rt, "choose-timeline-codex-user-0");
    assert_eq!(first.fill, kit.c.pressed, "first filtered row is selected");
    assert_eq!(
        element(&rt, "choose-timeline-codex-user-1").fill,
        rune::Color::TRANSPARENT
    );
    assert!(element(&rt, "timeline-search").focused);
}

#[test]
fn timeline_earlier_turns_page_into_the_same_list() {
    let mut rt = live_runtime_size((1280., 1000.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[0].remote_id = Some("timeline-pages".into());
        l.app.sessions[0].invalidate_history();
        l.app.refresh(0);
    });
    advance(&mut rt, 0.1);
    rt.update(|s, _| {
        let l = live_mut(s);
        let (request, key) = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, c)| match c {
                Command::Resume(key) if key.id == "timeline-pages" => Some((id, key)),
                _ => None,
            })
            .expect("timeline session resumes");
        l.apply(Event::Completed(
            request,
            Ok(Reply::Resumed(
                Summary {
                    key,
                    title: "Timeline pagination".into(),
                    options: Default::default(),
                    updated_at: None,
                    working: false,
                    parent_id: None,
                },
                history_page(30..40, Some("older")),
            )),
        ));
    });
    advance(&mut rt, 0.2);
    rt.update(|s, _| crate::commands::open_timeline(s));
    advance(&mut rt, 0.3);
    assert!(rt.find("timeline-earlier").is_some());
    click(&mut rt, "timeline-earlier");
    rt.update(|s, _| {
        let l = live_mut(s);
        let (request, _) = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, c)| match c {
                Command::History(key, Some(cursor))
                    if key.id == "timeline-pages" && cursor == "older" =>
                {
                    Some((id, key))
                }
                _ => None,
            })
            .expect("earlier turns request uses the stored cursor");
        l.apply(Event::Completed(
            request,
            Ok(Reply::History(history_page(20..30, None))),
        ));
    });
    advance(&mut rt, 0.2);
    rt.update(|_, tx| tx.scroll_to_y("timeline-scroll", 0.0));
    advance(&mut rt, 0.2);
    assert!(rt.find("choose-timeline-codex-user-20").is_some());
    assert!(rt.find("timeline-earlier").is_none());
    assert!(
        rt.state.live.as_ref().unwrap().app.sessions[0]
            .conversation
            .entries
            .iter()
            .filter(|entry| entry.kind() == EntryKind::User)
            .count()
            == 20
    );
}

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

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
fn paging_in_the_transcript_keeps_the_reading_position_while_loading() {
    let mut rt = design_runtime("vercel-timeline", (800., 620.));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.4);
    rt.update(|_, tx| tx.scroll_to_y("live-transcript-0", 0.));
    advance(&mut rt, 0.3);
    let button = element(&rt, "load-older");
    let first = element(&rt, "live-entry-0-codex-answer-0").rect;
    assert!(button.focusable && revealed(&rt, "load-older"));
    click(&mut rt, "load-older");
    advance(&mut rt, 0.3);
    let progress = element(&rt, "load-older");
    assert!(!progress.focusable);
    assert_eq!(progress.rect, button.rect);
    assert_eq!(element(&rt, "live-entry-0-codex-answer-0").rect, first);
    rt.update(|s, _| {
        let l = live_mut(s);
        let request = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, command)| match command {
                Command::History(_, Some(cursor)) if cursor == "earlier" => Some(id),
                _ => None,
            })
            .expect("the transcript requests the preceding page");
        l.apply(Event::Completed(
            request,
            Ok(Reply::History(history_page(0..1, None))),
        ));
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("load-older").is_none());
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
                Box::new(history_page(30..40, Some("older"))),
            )),
        ));
    });
    advance(&mut rt, 0.2);
    rt.update(|s, _| live_mut(s).current_prompt = Some("codex-user-35".into()));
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
    assert!(element(&rt, "timeline-search").focused);
    key(&mut rt, Key::Up, Mods::default());
    advance(&mut rt, 0.4);
    let previous = element(&rt, "choose-timeline-codex-user-34");
    assert_eq!(previous.fill, crate::theme::kit(true).c.pressed);
    assert!(previous.label.unwrap().contains("Prompt 34:"));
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

fn seed_exchanges(rt: &mut Runtime<Workspace>, turns: &[(&str, &str)]) {
    rt.update(|s, _| {
        let entries = &mut live_mut(s).app.sessions[0].conversation.entries;
        entries.clear();
        for (n, (prompt, reply)) in turns.iter().enumerate() {
            entries.push(Entry::new(
                format!("prompt-{n}"),
                EntryKind::User,
                (*prompt).into(),
                true,
            ));
            entries.push(Entry::new(
                format!("reply-{n}"),
                EntryKind::Assistant,
                (*reply).into(),
                true,
            ));
        }
    });
    advance(rt, 0.1);
}

#[test]
fn timeline_finds_a_reply_and_jumps_to_that_specific_message() {
    let mut rt = live_runtime_size((1280., 900.));
    seed_exchanges(
        &mut rt,
        &[
            (
                "Continue the release checklist.",
                "Packages are signed and uploaded.",
            ),
            (
                "Tidy the stale notes.",
                "The tab strip now restores the selected thread.",
            ),
            ("Review the diff.", "No regressions found."),
        ],
    );
    rt.update(|s, _| crate::commands::open_timeline(s));
    advance(&mut rt, 0.3);
    fill(&mut rt, "timeline-search", "tab strip");
    advance(&mut rt, 0.2);
    assert!(
        rt.find("choose-timeline-reply-1").is_some(),
        "the matched reply owns the row"
    );
    assert!(
        rt.find("choose-timeline-prompt-1").is_none(),
        "a reply match must not duplicate its turn"
    );
    assert_eq!(
        rt.elements()
            .into_iter()
            .filter(|element| {
                !element.exiting
                    && element
                        .key
                        .as_deref()
                        .is_some_and(|key| key.starts_with("choose-timeline-"))
            })
            .count(),
        1
    );
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.5);
    assert!(live(&rt.state).panels.overlay().is_none());
    assert!(revealed(&rt, "live-entry-0-reply-1"));
}

#[test]
fn timeline_finds_a_reply_before_its_prompt_has_loaded() {
    let mut rt = live_runtime_size((800., 620.));
    seed_exchanges(&mut rt, &[("Continue.", "The deployment finished.")]);
    rt.update(|s, _| {
        let session = &mut live_mut(s).app.sessions[0];
        session.conversation.entries.remove(0);
        crate::commands::open_timeline(s);
    });
    advance(&mut rt, 0.3);
    fill(&mut rt, "timeline-search", "deployment");
    let result = element(&rt, "choose-timeline-reply-0");
    assert!(result.label.as_deref().is_some_and(|text| {
        text.contains("The deployment finished.") && !text.contains("prompt:")
    }));
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.4);
    assert!(revealed(&rt, "live-entry-0-reply-0"));
}

#[test]
fn timeline_search_matches_rendered_link_labels_and_original_destinations() {
    let mut rt = live_runtime_size((800., 620.));
    seed_exchanges(
        &mut rt,
        &[(
            "Show the update.\nInclude the release notes.",
            "Shipped in [**PR #610**](https://example.org/pull/610) with `a_b`.",
        )],
    );
    rt.update(|s, _| crate::commands::open_timeline(s));
    advance(&mut rt, 0.3);
    let prompt = element(&rt, "choose-timeline-prompt-0").label.unwrap();
    assert!(prompt.contains("Show the update. Include the release notes."));
    assert!(prompt.contains("Shipped in PR #610 with a_b."));
    assert!(!prompt.contains("https://"));

    fill(&mut rt, "timeline-search", "example.org/pull");
    let reply = element(&rt, "choose-timeline-reply-0").label.unwrap();
    assert!(reply.starts_with("https://example.org/pull/610, reply"));
    fill(&mut rt, "timeline-search", "in pr #610");
    let reply = element(&rt, "choose-timeline-reply-0").label.unwrap();
    assert!(reply.starts_with("Shipped in PR #610 with a_b."));
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.4);
    assert!(revealed(&rt, "live-entry-0-reply-0"));
}

#[test]
fn timeline_keeps_undated_turns_between_local_day_boundaries() {
    use chrono::{Local, TimeZone};
    let mut rt = live_runtime_size((800., 620.));
    seed_exchanges(
        &mut rt,
        &[
            ("Start the job.", "Started."),
            ("Continue.", "Still running."),
            ("Check again.", "Almost done."),
            ("Did it finish?", "Done."),
        ],
    );
    let midnight = Local
        .with_ymd_and_hms(2026, 1, 15, 0, 0, 0)
        .unwrap()
        .timestamp_millis() as u64;
    rt.update(|s, _| {
        let l = live_mut(s);
        l.fixture = true;
        l.feed.set_display_clock(midnight + 600_000);
        let entries = &mut l.app.sessions[0].conversation.entries;
        entries[0].started_at = Some(midnight - 120_000);
        entries[4].started_at = Some(midnight - 60_000);
        entries[7].metadata = json!({"ended": midnight + 60_000});
        crate::commands::open_timeline(s);
    });
    advance(&mut rt, 0.3);
    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.contains("timeline-scroll"))
        .filter_map(|e| e.text)
        .collect();
    assert_eq!(texts.iter().filter(|t| *t == "Yesterday").count(), 1);
    assert_eq!(texts.iter().filter(|t| *t == "Today").count(), 1);
    assert!(!texts.iter().any(|t| t == "This session"));
    assert!(texts.iter().any(|t| t == "23:58"));
    assert!(texts.iter().any(|t| t == "00:01"));
}

#[test]
fn timeline_rows_keep_one_reply_excerpt_when_prompt_and_reply_match() {
    let mut rt = live_runtime_size((1280., 900.));
    seed_exchanges(
        &mut rt,
        &[("Keep the shared plan.", "The shared outcome is ready.")],
    );
    rt.update(|s, _| crate::commands::open_timeline(s));
    advance(&mut rt, 0.3);
    fill(&mut rt, "timeline-search", "shared");
    advance(&mut rt, 0.2);
    assert!(rt.find("choose-timeline-prompt-0").is_some());
    assert!(rt.find("choose-timeline-reply-0").is_none());
    let turn = element(&rt, "choose-timeline-prompt-0");
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|element| {
                !element.exiting
                    && element.path.starts_with(&turn.path)
                    && element.text.as_deref() == Some("The shared outcome is ready.")
            })
            .count(),
        1
    );
}

#[test]
fn timeline_search_reads_the_reply_in_the_design_fixture() {
    let mut rt = design_runtime("timeline", (1280., 1000.));
    fill(&mut rt, "timeline-search", "tab strip");
    advance(&mut rt, 0.3);
    let result = element(&rt, "choose-timeline-codex-answer-42");
    let texts = rt
        .elements()
        .into_iter()
        .filter(|element| !element.exiting && element.path.starts_with(&result.path))
        .filter_map(|element| element.text)
        .collect::<Vec<_>>();
    assert!(
        texts
            .iter()
            .any(|text| { text.contains("The tab strip now restores the selected thread.") })
    );
    assert!(texts.iter().any(|text| text.contains("continue")));
}

#[test]
fn timeline_short_prompts_show_the_reply_excerpt() {
    let mut rt = live_runtime_size((1280., 900.));
    seed_exchanges(&mut rt, &[("continue", "I'll check the tab strip.")]);
    rt.update(|s, _| {
        live_mut(s).app.sessions[0]
            .conversation
            .entries
            .push(Entry::new(
                "final-reply".into(),
                EntryKind::Assistant,
                "The tab strip now restores the selected thread.".into(),
                true,
            ));
    });
    rt.update(|s: &mut Workspace, _| crate::commands::open_timeline(s));
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, "timeline-filter-bookmarked").role, "button");
    let turn = element(&rt, "choose-timeline-prompt-0");
    assert!(rt.elements().iter().any(|element| {
        !element.exiting
            && element.path.starts_with(&turn.path)
            && element.text.as_deref() == Some("The tab strip now restores the selected thread.")
    }));
}

#[test]
fn timeline_centers_a_unicode_match_past_the_start_of_a_reply() {
    let mut rt = live_runtime_size((800., 620.));
    let answer = format!("{}Οδός στην Αθήνα", "日本語 ".repeat(150));
    seed_exchanges(
        &mut rt,
        &[
            ("continue", &answer),
            (
                "more",
                "A previous paragraph.\nΟδός στην Αθήνα\nNext paragraph.",
            ),
        ],
    );
    rt.update(|s, _| crate::commands::open_timeline(s));
    advance(&mut rt, 0.3);
    fill(&mut rt, "timeline-search", "ΟΔΌΣ");
    let result = element(&rt, "choose-timeline-reply-0");
    let label = result.label.as_deref().unwrap();
    let (prefix, _) = label.split_once("Οδός στην Αθήνα").unwrap();
    assert!(prefix.starts_with('…') && prefix.chars().count() <= 14);
    let result = element(&rt, "choose-timeline-reply-1");
    assert!(
        result
            .label
            .as_deref()
            .unwrap()
            .starts_with("… Οδός στην Αθήνα…")
    );
}

#[test]
fn timeline_shows_exceptional_status_without_routine_counts() {
    let mut rt = live_runtime_size((1280., 900.));
    seed_exchanges(
        &mut rt,
        &[("Run the checks.", "The workspace checks failed.")],
    );
    rt.update(|s, _| {
        let entries = &mut live_mut(s).app.sessions[0].conversation.entries;
        entries[1].error = "cargo test exited 1".into();
        entries.push(Entry::new(
            "tool-0".into(),
            EntryKind::Tool,
            "cargo test".into(),
            true,
        ));
    });
    rt.update(|s, _| crate::commands::open_timeline(s));
    advance(&mut rt, 0.3);
    let texts = rt
        .elements()
        .into_iter()
        .filter(|element| !element.exiting)
        .filter_map(|element| element.text)
        .collect::<Vec<_>>();
    assert!(texts.iter().any(|text| text == "Error"));
    assert!(!texts.iter().any(|text| text.contains("1 tool")));
}

#[test]
fn timeline_bookmarks_include_replies_and_jump_to_them() {
    let mut rt = live_runtime_size((1280., 900.));
    seed_exchanges(
        &mut rt,
        &[
            ("First prompt", "The first reply."),
            ("Continue", "A bookmarked reply."),
        ],
    );
    rt.update(|s, _| {
        live_mut(s).app.toggle_bookmark(0, "prompt-0".into());
        live_mut(s).app.toggle_bookmark(0, "prompt-1".into());
        live_mut(s).app.toggle_bookmark(0, "reply-1".into());
    });
    rt.update(|s, _| crate::commands::open_timeline(s));
    advance(&mut rt, 0.3);
    click(&mut rt, "timeline-filter-bookmarked");
    assert!(rt.find("choose-timeline-prompt-0").is_some());
    assert!(rt.find("choose-timeline-prompt-1").is_some());
    assert!(rt.find("choose-timeline-reply-1").is_some());
    fill(&mut rt, "timeline-search", "bookmarked");
    assert!(rt.find("choose-timeline-prompt-1").is_none());
    click(&mut rt, "choose-timeline-reply-1");
    advance(&mut rt, 0.4);
    assert!(live(&rt.state).panels.overlay().is_none());
    assert!(revealed(&rt, "live-entry-0-reply-1"));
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

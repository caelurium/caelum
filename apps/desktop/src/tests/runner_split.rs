use super::*;
use caelum_core::{
    application::{Command, Event},
    runner::RunnerEvent,
};

#[test]
fn checkout_command_runner_runs_stops_reruns_and_attaches_output() {
    let mut rt = live_runtime();
    rt.update(|s, _| crate::runner::open(s));
    advance(&mut rt, 0.25);
    assert!(rt.find("runner-panel").is_some());

    fill(&mut rt, "runner-command", "cargo test");
    click(&mut rt, "runner-run");
    let cmds = rt.state.live.as_mut().unwrap().app.commands();
    let run_id = cmds
        .iter()
        .find_map(|(_, c)| match c {
            Command::RunCommand {
                project,
                run_id,
                command,
            } if project == "/project" && command == "cargo test" => Some(*run_id),
            _ => None,
        })
        .expect("expected RunCommand");

    // Stop rejections stay visible and retryable in this runner.
    click(&mut rt, "runner-stop");
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        let (id, _) = l.app.commands().into_iter()
            .find(|(_, c)| matches!(c, Command::StopCommand { project, run_id: id } if project == "/project" && *id == run_id))
            .expect("expected StopCommand");
        l.apply(Event::Completed(id, Err("queue full".into())));
    });
    advance(&mut rt, 0.1);
    assert_eq!(
        element(&rt, "runner-stop-error").text.as_deref(),
        Some("Could not stop: queue full")
    );
    click(&mut rt, "runner-stop");
    assert!(rt.find("runner-stop-error").is_none());

    // Apply finished output and attach to the active session prompt.
    rt.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .apply(Event::Runner(RunnerEvent::Finished {
                project: "/project".into(),
                run_id,
                code: Some(1),
                duration_ms: 1200,
                output: "test failed: assertion error".into(),
                truncated: false,
                cancelled: false,
            }));
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "runner-attach");
    let l = rt.state.live.as_ref().unwrap();
    assert!(l.panels.overlay().is_none());
    assert_eq!(l.app.sessions[0].attachments.len(), 1);
    assert!(
        l.app.sessions[0].attachments[0]
            .content
            .contains("test failed: assertion error")
    );
}

#[test]
fn checkout_output_stays_with_its_split_draft_through_streaming_and_close() {
    let mut rt = live_runtime_size((1440.0, 900.0));
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app.sessions[1].scope.project = "/worktree".into();
        l.app.sessions[1].title = "Beta changes".into();
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Horizontal);
    });
    advance(&mut rt, 0.1);
    fill(&mut rt, "live-draft-1", "Secondary draft");
    rt.update(|s, _| crate::runner::open(s));
    advance(&mut rt, 0.1);
    assert!(crate::live::live(&rt.state).panels.modal().is_none());
    fill(&mut rt, "runner-command", "cargo test");
    key(&mut rt, Key::Enter, Mods::default());
    let run_id = crate::live::live(&rt.state)
        .app
        .runner
        .running_id("/worktree")
        .unwrap();
    assert_eq!(
        crate::live::live(&rt.state).drafts[1].text,
        "Secondary draft"
    );
    key(&mut rt, Key::Escape, Mods::default());
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        assert_eq!(l.app.runner.running_id("/worktree"), Some(run_id));
        l.apply_events([Event::Runner(RunnerEvent::Output {
            run_id,
            project: "/worktree".into(),
            output: "Building…".into(),
            truncated: false,
        })]);
        crate::runner::open(s);
        crate::split::focus_pane(s, crate::split::ActivePane::Primary);
    });
    advance(&mut rt, 0.1);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Building…"))
    );
    assert_eq!(
        element(&rt, "runner-attach").label.as_deref(),
        Some("Attach output to Beta changes")
    );
    rt.update(|s, _| {
        assert!(
            crate::live::live_mut(s).apply_events([Event::Runner(RunnerEvent::Finished {
                run_id,
                project: "/worktree".into(),
                code: Some(0),
                duration_ms: 10,
                output: "Tests passed".into(),
                truncated: false,
                cancelled: false
            })])
        );
    });
    click(&mut rt, "runner-attach");
    let l = crate::live::live(&rt.state);
    assert!(l.app.sessions[0].attachments.is_empty());
    assert!(
        l.app.sessions[1].attachments[0]
            .content
            .ends_with("Tests passed")
    );
}

#[test]
fn enter_in_the_composer_does_not_run_the_inspected_command() {
    let mut rt = live_runtime();
    rt.update(|s, _| crate::runner::open(s));
    advance(&mut rt, 0.1);
    fill(&mut rt, "runner-command", "cargo test");
    fill(&mut rt, "live-draft-0", "Send from the composer");
    key(&mut rt, Key::Enter, Mods::default());
    let l = crate::live::live_mut(&mut rt.state);
    assert!(l.app.runner.running_id("/project").is_none());
    let commands = l.app.commands();
    assert!(
        commands
            .iter()
            .any(|(_, c)| matches!(c, Command::Start(..) | Command::Send(..)))
    );
}

#[test]
fn checkout_output_without_an_originating_draft_requires_a_destination() {
    let mut rt = live_runtime();
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app.sessions[1].scope.project = "/worktree".into();
        let run_id = l
            .app
            .run_checkout_command("/worktree".into(), "cargo test".into())
            .unwrap();
        l.apply_events([Event::Runner(RunnerEvent::Output {
            run_id,
            project: "/worktree".into(),
            output: "A captured failure".into(),
            truncated: true,
        })]);
        crate::runner::open_for(s, "/worktree".into());
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "runner-attach");
    assert!(
        crate::live::live(&rt.state).app.sessions[0]
            .attachments
            .is_empty()
    );
    click(&mut rt, "runner-destination-1");
    let l = crate::live::live(&rt.state);
    assert!(l.app.sessions[0].attachments.is_empty());
    assert!(l.app.sessions[1].attachments[0].truncated);
    assert!(
        l.app.sessions[1].attachments[0]
            .content
            .ends_with("A captured failure")
    );
}

#[test]
fn command_palette_split_asks_which_session_to_open_and_keeps_the_primary_draft() {
    let mut rt = live_runtime();
    fill(&mut rt, "live-draft-0", "Keep this on the left");
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app.sessions[0].title = "Original pane".into();
        l.app.sessions[2].title = "Check new keyboard shortcuts".into();
        crate::palette::open(s);
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "Split vertical");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "palette-search").focused);
    assert!(!crate::live::live(&rt.state).split.is_open());
    fill(&mut rt, "palette-search", "Original pane");
    assert!(rt.find("palette-item-0").is_none());
    fill(&mut rt, "palette-search", "keyboard shortcuts");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    let l = crate::live::live(&rt.state);
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(
        l.split.orientation,
        crate::split::SplitOrientation::Vertical
    );
    assert_eq!(crate::split::composer_target(l), Some(2));
    assert_eq!(l.drafts[0].text, "Keep this on the left");
    assert!(element(&rt, "live-draft-2").focused);
}

#[test]
fn overview_and_pull_requests_share_a_split_beside_the_draft_with_separate_searches() {
    use crate::{live::live, split::SecondaryPane};
    for (size, pane) in [
        ((800., 620.), "split-bottom-pane"),
        ((1280., 900.), "split-right-pane"),
    ] {
        let mut rt = design_runtime("session-feed", size);
        fill(&mut rt, "live-draft-0", "Hold this thought");
        rt.update(|s, _| crate::palette::open(s));
        advance(&mut rt, 0.2);
        fill(&mut rt, "palette-search", "Overview");
        key(
            &mut rt,
            Key::Enter,
            Mods {
                shift: true,
                ..Default::default()
            },
        );
        advance(&mut rt, 0.3);
        assert!(rt.find(pane).is_some());
        assert!(element(&rt, "overview-search").focused);
        assert_eq!(live(&rt.state).split.deck, [SecondaryPane::Overview]);
        fill(&mut rt, "overview-search", "rune keyboard");
        assert!(element(&rt, "overview-session-3").item_selected);
        click(&mut rt, "nav-pull-requests");
        advance(&mut rt, 0.2);
        assert!(rt.find("overview-tabs").is_none());
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Pull requests"))
        );
        let search = element(&rt, "overview-search");
        assert!(search.focused);
        assert_eq!(search.text.as_deref(), Some(""));
        fill(&mut rt, "overview-search", "rune keyboard");
        key(&mut rt, Key::Enter, Mods::default());
        assert!(
            matches!(&live(&rt.state).panels.review, Some((p,u)) if p == "/projects/rune" && u.ends_with("/42"))
        );
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.3);
        assert_eq!(
            element(&rt, "live-draft-0").text.as_deref(),
            Some("Hold this thought")
        );
        assert_eq!(
            element(&rt, "overview-search").text.as_deref(),
            Some("rune keyboard")
        );
    }
}

#[test]
fn split_picker_offers_pull_requests_only_when_opening_a_column() {
    use crate::{live::live, split::SecondaryPane};
    let mut rt = design_runtime("session-feed", (1280., 900.));
    for direction in ["Split below", "Split right"] {
        rt.update(|s, _| crate::palette::open(s));
        advance(&mut rt, 0.2);
        fill(&mut rt, "palette-search", direction);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.2);
        fill(&mut rt, "palette-search", "website #42");
        if direction == "Split below" {
            assert!(rt.find("palette-item-0").is_none());
            key(&mut rt, Key::Escape, Mods::default());
        } else {
            key(&mut rt, Key::Enter, Mods::default());
            advance(&mut rt, 0.3);
            assert!(matches!(live(&rt.state).split.visible_secondary(),
                Some(SecondaryPane::Review(p,u)) if p == "/projects/website" && u.ends_with("/42")));
            assert!(rt.find("review-header").is_some());
            assert!(rt.find("live-draft-0").is_some());
        }
    }
}

#[test]
fn home_parks_the_deck_and_its_drafts_until_a_primary_conversation_is_open() {
    use crate::{
        live::live,
        split::{self, SplitOrientation::Horizontal},
    };
    let mut rt = design_runtime("session-feed", (800., 620.));
    fill(&mut rt, "live-draft-0", "The primary");
    rt.update(|s, _| split::open_session(s, 3, Horizontal));
    advance(&mut rt, 0.2);
    fill(&mut rt, "live-draft-3", "The other draft");
    click(&mut rt, "nav-home");
    advance(&mut rt, 0.3);
    for key in ["split-bottom-pane", "split-close", "live-draft-3"] {
        assert!(rt.find(key).is_none(), "{key}");
    }
    fill(&mut rt, "home-draft", "New idea");
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "New chat");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    let primary = l.app.selected.unwrap();
    assert!(l.app.sessions[primary].unbound);
    assert!(element(&rt, &format!("live-draft-{primary}")).focused);
    assert_eq!(l.secondary_session(), Some(3));
    assert_eq!(l.drafts[0].text, "The primary");
    assert_eq!(l.home.editor.text, "New idea");
    click(&mut rt, "split-target-secondary");
    assert_eq!(
        element(&rt, "live-draft-3").text.as_deref(),
        Some("The other draft")
    );
}

#[test]
fn splitting_the_current_session_chooses_a_neighbour_and_swap_keeps_the_focused_draft() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        let app = &mut crate::live::live_mut(s).app;
        app.sessions[0].title = "Build report\nPrimary details".into();
        app.sessions[1].title = "Build report\nSecondary details".into();
    });
    advance(&mut rt, 0.2);
    secondary(&mut rt, "live-session-0");
    choose_context(&mut rt, "Split below…");
    assert!(element(&rt, "palette-search").focused);
    fill(&mut rt, "palette-search", "Build report");
    assert!(rt.find("palette-item-1").is_none());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    for (pane, position) in [("primary", "Top"), ("secondary", "Bottom")] {
        let target = element(&rt, &format!("split-target-{pane}"));
        assert_eq!(
            target.label.unwrap(),
            format!("Send to {pane} pane: {position} · Build report")
        );
    }
    click(&mut rt, "split-target-primary");
    fill(&mut rt, "live-draft-0", "This belongs to the first report");
    click(&mut rt, "split-swap");
    assert_eq!(crate::live::live(&rt.state).app.selected, Some(1));
    assert!(element(&rt, "split-target-secondary").item_selected);
    assert!(element(&rt, "live-draft-0").focused);
}

#[test]
fn shift_enter_in_the_compact_palette_opens_the_exact_worktree_below() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "rune fix/ navigation");
    assert_eq!(
        element(&rt, "palette-item-0").label.as_deref(),
        Some("rune / key-navigation")
    );
    assert!(
        rt.find("palette-item-1").is_none(),
        "one choice per checkout"
    );
    key(
        &mut rt,
        Key::Enter,
        Mods {
            shift: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.3);
    let l = crate::live::live(&rt.state);
    let index = crate::split::composer_target(l).unwrap();
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(
        l.app.sessions[index].scope.project,
        "/worktrees/rune/key-navigation"
    );
    assert!(rt.find("split-bottom-pane").is_some());
    assert!(element(&rt, &format!("live-draft-{index}")).focused);
}

#[test]
fn crowded_splits_keep_both_targets_visible_and_reopen_the_chosen_draft_once() {
    use crate::split::{SecondaryPane::Session, SplitOrientation::Horizontal, composer_target};
    let mut rt = design_runtime("session-feed", (800., 620.));
    fill(&mut rt, "live-draft-0", "Keep this with the first thread");
    rt.update(|s, _| {
        for i in 1..=4 {
            crate::split::open_session(s, i, Horizontal);
        }
    });
    advance(&mut rt, 0.3);
    for key in [
        "split-target-primary",
        "split-target-secondary",
        "split-switcher-trigger",
    ] {
        let control = element(&rt, key);
        assert!(
            control.visible[2] >= control.rect[2] - 1. && control.visible[2] >= 20.,
            "{control:?}"
        );
    }
    assert!(rt.find("split-target-offscreen-0").is_none());
    click(&mut rt, "split-switcher-trigger");
    key(&mut rt, Key::End, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(composer_target(crate::live::live(&rt.state)), Some(2));
    assert!(element(&rt, "live-draft-2").focused);

    rt.update(|s, _| crate::live::select_session(s, 0));
    advance(&mut rt, 0.2);
    let l = crate::live::live(&rt.state);
    assert_eq!(composer_target(l), Some(0));
    assert_eq!(l.split.visible_secondary(), Some(&Session(0)));
    assert!(!l.split.deck.contains(&Session(l.app.selected.unwrap())));
    assert_eq!(
        l.split
            .deck
            .iter()
            .filter(|pane| **pane == Session(0))
            .count(),
        1
    );
    assert_eq!(
        element(&rt, "live-draft-0").text.as_deref(),
        Some("Keep this with the first thread")
    );
}

#[test]
fn closing_a_split_project_and_archiving_an_offscreen_thread_retires_only_their_panes() {
    use crate::split::{SecondaryPane::Session, SplitOrientation::Horizontal, composer_target};
    use caelum_core::application::Reply;
    let mut rt = design_runtime("session-feed", (800., 620.));
    rt.update(|s, _| {
        crate::split::open_session(s, 3, Horizontal);
        crate::split::open_session(s, 4, Horizontal);
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "live-draft-4", "Keep the website draft");
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app.sessions[0].remote_id = Some("old-session".into());
        l.archive(0, true);
        let request = l
            .app
            .commands()
            .into_iter()
            .find_map(|(id, c)| matches!(c, Command::Archive(_, true)).then_some(id))
            .unwrap();
        l.apply(Event::Completed(request, Ok(Reply::Done)));
    });
    advance(&mut rt, 0.2);
    let l = crate::live::live(&rt.state);
    assert_eq!(l.split.deck, [Session(4)]);
    assert_eq!(composer_target(l), Some(4));
    rt.update(|s, _| crate::live::live_mut(s).close_project("/projects/website"));
    advance(&mut rt, 0.3);
    let l = crate::live::live(&rt.state);
    assert!(!l.split.is_open());
    assert_eq!(l.app.selected, Some(3));
    assert_eq!(l.app.active_project.as_deref(), Some("/projects/rune"));
    assert_eq!(l.drafts[4].text, "Keep the website draft");
    assert!(element(&rt, "live-draft-3").focused);
}

#[test]
fn closing_the_primary_project_promotes_the_visible_draft_instead_of_a_neighbour() {
    let mut rt = design_runtime("session-feed", (1280., 1000.));
    rt.update(|s, _| crate::split::open_session(s, 4, crate::split::SplitOrientation::Vertical));
    advance(&mut rt, 0.3);
    fill(&mut rt, "live-draft-4", "Website edits");
    click(&mut rt, "split-target-primary");
    rt.update(|s, _| crate::live::live_mut(s).close_project("/projects/caelum"));
    advance(&mut rt, 0.3);
    let l = crate::live::live(&rt.state);
    assert!(!l.split.is_open());
    assert_eq!(l.app.selected, Some(4));
    assert_eq!(l.app.active_project.as_deref(), Some("/projects/website"));
    let draft = element(&rt, "live-draft-4");
    assert!(draft.focused);
    assert_eq!(draft.text.as_deref(), Some("Website edits"));
}

#[test]
fn creating_a_checkout_in_a_split_keeps_the_primary_side_answer_alive() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    rt.update(|s, tx| {
        let l = crate::live::live_mut(s);
        l.app.sessions[0].remote_id = Some("primary".into());
        l.app.projects.push(caelum_protocol::ProjectInfo {
            name: "fresh".into(),
            path: "/fresh".into(),
        });
        crate::commands::open_side(s, 0, "What changed?", tx);
        crate::split::open_checkout(s, "/fresh", crate::split::SplitOrientation::Horizontal);
    });
    advance(&mut rt, 0.2);
    let l = crate::live::live(&rt.state);
    assert!(l.app.sessions[0].generating_side_answer());
    assert_eq!(
        l.app.sessions[crate::split::composer_target(l).unwrap()]
            .scope
            .project,
        "/fresh"
    );
    click(&mut rt, "split-target-primary");
    assert!(rt.find("side-question").is_some());
    assert!(crate::live::live(&rt.state).app.sessions[0].generating_side_answer());
}

#[test]
fn escape_in_an_idle_secondary_does_not_stop_the_running_primary() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        let l = crate::live::live_mut(s);
        l.app.sessions[0].remote_id = Some("running".into());
        l.app.sessions[0].conversation.set_working(true);
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Horizontal);
    });
    advance(&mut rt, 0.2);
    assert!(element(&rt, "live-draft-1").focused);
    key(&mut rt, Key::Escape, Mods::default());
    assert!(!crate::live::live(&rt.state).app.sessions[0].stopping());
    click(&mut rt, "split-target-primary");
    key(&mut rt, Key::Escape, Mods::default());
    assert!(crate::live::live(&rt.state).app.sessions[0].stopping());
}

#[test]
fn split_pane_supports_vertical_horizontal_and_offscreen_deck_rotation() {
    let mut rt = live_runtime_size((1280.0, 900.0));
    fill(&mut rt, "live-draft-0", "Primary draft");

    rt.update(|s, _| {
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("split-secondary-pane").is_some());
    assert!(rt.find("split-composer-target").is_some());
    assert_eq!(
        rt.state.live.as_ref().unwrap().split.active,
        crate::split::ActivePane::Secondary
    );

    fill(&mut rt, "live-draft-1", "Secondary draft");
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Primary draft"
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[1].text,
        "Secondary draft"
    );

    // Clicking the target tabs switches active pane and draft.
    click(&mut rt, "split-target-primary");
    assert_eq!(
        rt.state.live.as_ref().unwrap().split.active,
        crate::split::ActivePane::Primary
    );
    assert!(rt.find("live-draft-0").is_some());
    click(&mut rt, "split-target-secondary");
    assert_eq!(
        rt.state.live.as_ref().unwrap().split.active,
        crate::split::ActivePane::Secondary
    );
    assert!(rt.find("live-draft-1").is_some());

    // Opening a 3rd session slides session 0 off-screen into the deck (visible: 1 | 2, offscreen: 0).
    rt.update(|s, _| {
        crate::split::open_session(s, 2, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.2);
    {
        let l = rt.state.live.as_ref().unwrap();
        assert_eq!(l.app.selected, Some(1));
        assert_eq!(
            l.split.visible_secondary(),
            Some(&crate::split::SecondaryPane::Session(2))
        );
        assert_eq!(l.split.deck.len(), 2);
    }
    assert!(rt.find("split-target-offscreen-0").is_some());

    // ⌥⌘] rotates session 0 back into view (visible: 2 | 0, offscreen: 1).
    key(
        &mut rt,
        Key::Command(']'),
        Mods {
            cmd: true,
            alt: true,
            ..Default::default()
        },
    );
    {
        let l = rt.state.live.as_ref().unwrap();
        assert_eq!(l.app.selected, Some(2));
        assert_eq!(
            l.split.visible_secondary(),
            Some(&crate::split::SecondaryPane::Session(0))
        );
    }

    // ⌥⌘[ rotates back (visible: 1 | 2).
    key(
        &mut rt,
        Key::Command('['),
        Mods {
            cmd: true,
            alt: true,
            ..Default::default()
        },
    );
    {
        let l = rt.state.live.as_ref().unwrap();
        assert_eq!(l.app.selected, Some(1));
        assert_eq!(
            l.split.visible_secondary(),
            Some(&crate::split::SecondaryPane::Session(2))
        );
    }

    // Clicking the off-screen pill brings session 0 back into view immediately.
    click(&mut rt, "split-target-offscreen-0");
    assert_eq!(
        rt.state.live.as_ref().unwrap().split.visible_secondary(),
        Some(&crate::split::SecondaryPane::Session(0))
    );

    // Toggle to horizontal split (top/bottom) and navigate with ⌥⌘↑ / ⌥⌘↓.
    click(&mut rt, "split-toggle-orientation");
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.state.live.as_ref().unwrap().split.orientation,
        crate::split::SplitOrientation::Horizontal
    );
    assert!(rt.find("split-top-pane").is_some());
    assert!(rt.find("split-bottom-pane").is_some());
    assert!(rt.find("split-bottom-header").is_some());
    let bottom = element(&rt, "split-bottom-pane").rect;
    let composer = element(&rt, "message-composer").rect;
    assert!(bottom[3] >= 80. && bottom[1] + bottom[3] <= composer[1] + 1.);
    key(
        &mut rt,
        Key::Up,
        Mods {
            cmd: true,
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().split.active,
        crate::split::ActivePane::Primary
    );
    key(
        &mut rt,
        Key::Down,
        Mods {
            cmd: true,
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(
        rt.state.live.as_ref().unwrap().split.active,
        crate::split::ActivePane::Secondary
    );

    // Escape stops the active working secondary session without stopping primary.
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.sessions[0].remote_id = Some("s0".into());
        l.app.sessions[0].conversation.set_working(true);
        l.app.sessions[2].remote_id = Some("s2".into());
        l.app.sessions[2].conversation.set_working(true);
    });
    key(&mut rt, Key::Escape, Mods::default());
    assert!(
        rt.state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Cancel(k) if k.id == "s0"))
    );

    // Opening Overview while Secondary is active takes over Secondary and keeps the composer for Primary.
    rt.update(crate::overview::open);
    advance(&mut rt, 0.2);
    {
        let l = rt.state.live.as_ref().unwrap();
        assert_eq!(
            l.split.visible_secondary(),
            Some(&crate::split::SecondaryPane::Overview)
        );
        assert_eq!(l.panels.screen, crate::panels::Screen::Conversation);
        assert_eq!(crate::split::composer_target(l), l.app.selected);
    }
    assert!(rt.find("message-composer").is_some());

    // Compact window width (< 1100pt) collapses vertical split, while horizontal stays visible.
    let mut compact = live_runtime_size((960.0, 720.0));
    compact.update(|s, _| {
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut compact, 0.2);
    assert!(compact.find("split-secondary-pane").is_none());
    compact.update(|s, _| crate::split::toggle_orientation(s));
    advance(&mut compact, 0.2);
    assert!(compact.find("split-bottom-pane").is_some());
}

#[test]
fn composer_target_bar_keeps_long_titles_within_the_tab() {
    let mut rt = live_runtime_size((1280.0, 900.0));
    let first_line =
        "find an implicit state machine in this repository and replace it with an explicit enum";
    let multiline_title = format!("{first_line}\n\nMore details on a later line");
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.sessions[0].title = multiline_title.clone();
        l.app.sessions[1].title = "Feature worktree".into();
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "split-target-primary");
    let tab = element(&rt, "split-target-primary").rect;
    let label = rt
        .elements()
        .iter()
        .find(|e| {
            e.text.as_deref().is_some_and(|t| t.starts_with(first_line))
                && e.rect[0] > 250.0
                && e.rect[1] > 600.0
        })
        .expect("missing primary target title")
        .rect;
    assert!(
        label[1] >= tab[1] - 0.5 && label[1] + label[3] <= tab[1] + tab[3] + 0.5,
        "target title clipped vertically: tab={tab:?} label={label:?}"
    );
    assert!(
        label[0] >= tab[0] && label[0] + label[2] <= tab[0] + tab[2] + 0.5,
        "target title overflowed horizontally: tab={tab:?} label={label:?}"
    );
}

#[test]
fn remote_and_home_screens_do_not_render_a_second_shared_composer_in_split() {
    let mut rt = live_runtime_size((1280.0, 900.0));
    rt.update(|s, _| {
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("message-composer").is_some());

    rt.update(|s, _| crate::remote::scene(s, "remote-working"));
    advance(&mut rt, 0.2);
    assert_eq!(
        crate::split::composer_target(rt.state.live.as_ref().unwrap()),
        None
    );
    assert!(rt.find("remote-draft-checkout-example").is_some());
    assert!(rt.find("live-draft-1").is_none());
    rt.update(|s, _| crate::home::open(s));
    advance(&mut rt, 0.2);
    assert_eq!(
        crate::split::composer_target(rt.state.live.as_ref().unwrap()),
        None
    );
    assert!(rt.find("remote-draft-checkout-example").is_none());
    assert!(rt.find("live-draft-1").is_none());
}

#[test]
fn splitting_projects_keeps_primary_syncs_active_project_and_creates_draft_when_empty() {
    use caelum_protocol::ProjectInfo;

    let mut rt = live_runtime_size((1280.0, 900.0));
    let project_a = rt.state.live.as_ref().unwrap().app.sessions[0]
        .scope
        .project
        .clone();
    let project_b = "/workspace/beta".to_owned();
    let project_c = "/workspace/gamma".to_owned();
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.projects.push(ProjectInfo {
            name: "beta".into(),
            path: project_b.clone(),
        });
        l.app.projects.push(ProjectInfo {
            name: "gamma".into(),
            path: project_c.clone(),
        });
        let b_idx = l.app.new_session(caelum_core::application::Scope {
            project: project_b.clone(),
            provider: caelum_core::application::Provider::Codex,
        });
        l.app.sessions[b_idx].title = "Beta work".into();
        l.app.select(0);
        l.sync_editors();
    });
    advance(&mut rt, 0.2);
    assert_eq!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .app
            .active_project
            .as_deref(),
        Some(project_a.as_str())
    );

    // Open beta in the split pane from its project context menu.
    show_launcher(&mut rt);
    let beta = launch_key(&project_b);
    reveal(&mut rt, &beta);
    secondary(&mut rt, &beta);
    choose_context(&mut rt, "Open in split right");
    assert!(rt.find("launch-search").is_none());

    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.app.selected, Some(0));
    let Some(crate::split::SecondaryPane::Session(sec_b)) = l.split.visible_secondary().cloned()
    else {
        panic!("expected beta session in secondary pane");
    };
    assert_eq!(l.app.sessions[sec_b].scope.project, project_b);
    assert_eq!(l.split.active, crate::split::ActivePane::Secondary);
    assert_eq!(l.app.active_project.as_deref(), Some(project_b.as_str()));
    assert_eq!(
        element(&rt, "open-launcher").label.as_deref(),
        Some("All projects, switch project, current: beta")
    );
    assert!(
        element(&rt, "composer-target")
            .help
            .unwrap()
            .contains("beta")
    );
    assert!(element(&rt, &format!("live-session-{sec_b}")).item_selected);
    assert!(!element(&rt, "live-session-0").item_selected);

    // Focusing back to primary syncs active_project back to project_a.
    click(&mut rt, "split-target-primary");
    advance(&mut rt, 0.1);
    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.split.active, crate::split::ActivePane::Primary);
    assert_eq!(l.app.active_project.as_deref(), Some(project_a.as_str()));
    assert!(element(&rt, "live-session-0").item_selected);

    // Clicking an already visible conversation focuses its pane without duplicating it.
    click(&mut rt, &format!("live-session-{sec_b}"));
    let l = rt.state.live.as_ref().unwrap();
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(crate::split::composer_target(l), Some(sec_b));
    assert!(
        element(&rt, "composer-target")
            .help
            .unwrap()
            .contains("beta")
    );
    click(&mut rt, "live-session-0");
    assert_eq!(
        crate::split::composer_target(rt.state.live.as_ref().unwrap()),
        Some(0)
    );

    // Splitting a project with no sessions creates a draft for it in the split pane.
    rt.update(|s, _| {
        crate::split::open_project(s, &project_c, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.2);
    let l = rt.state.live.as_ref().unwrap();
    let Some(crate::split::SecondaryPane::Session(sec_c)) = l.split.visible_secondary().cloned()
    else {
        panic!("expected gamma draft session in secondary pane");
    };
    assert_eq!(l.app.sessions[sec_c].scope.project, project_c);
    assert_eq!(l.app.active_project.as_deref(), Some(project_c.as_str()));

    // A compact window hides the secondary without discarding its selection.
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.preferences.session_scope =
            caelum_core::application::SessionScope::CurrentProject;
    });
    for (width, project, visible, hidden) in
        [(800., "beta", sec_b, sec_c), (1280., "gamma", sec_c, sec_b)]
    {
        rt.set_viewport((width, 900.), 1.);
        advance(&mut rt, 0.3);
        assert_eq!(
            element(&rt, "sidebar-project-name").text.as_deref(),
            Some(project)
        );
        assert!(
            element(&rt, "composer-target")
                .help
                .unwrap()
                .contains(project)
        );
        assert!(element(&rt, &format!("live-session-{visible}")).item_selected);
        assert!(rt.find(&format!("live-session-{hidden}")).is_none());
    }
}

#[test]
fn silent_checkout_ticks_once_per_second_only_while_visible_in_foreground() {
    let mut rt = live_runtime();
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| {
        crate::runner::open(s);
        let l = crate::live::live_mut(s);
        l.app.preferences.group_tool_calls = false;
        l.app
            .run_checkout_command("/project".into(), "sleep 5".into());
    });
    advance(&mut rt, 0.6);
    let first = rt.wake_deadline().unwrap();
    let before = rt.stats.commits;
    rt.frame(first - rt.clock());
    assert!(rt.stats.commits > before);
    assert!(rt.wake_deadline().unwrap() - first > 0.99);
    for background in [true, false] {
        rt.update(|s, tx| {
            crate::live::live_mut(s).app.window_background = background;
            if !background {
                crate::panels::back(s, tx);
            }
        });
        advance(&mut rt, 0.6);
        let before = rt.stats.commits;
        advance(&mut rt, 1.1);
        assert_eq!(rt.stats.commits, before);
    }
}

#[test]
fn split_drag_clamps_the_primary_pane_on_each_axis() {
    use crate::split::SplitOrientation::{Horizontal, Vertical};
    for orientation in [Vertical, Horizontal] {
        let mut rt = live_runtime();
        rt.update(|s, _| crate::split::open_session(s, 1, orientation));
        advance(&mut rt, 0.4);
        let (x, y) = rt.find("split-divider").unwrap();
        let [left, top, w, h] = element(&rt, "split-workspace").rect;
        let (across, min, max) = match orientation {
            Vertical => ((x, y + 40.), (left + 10., y), (left + w - 10., y)),
            Horizontal => ((x + 40., y), (x, top + 10.), (x, top + h - 10.)),
        };
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        for ((x, y), expected) in [(across, 0.5), (min, 0.25), (max, 0.75)] {
            rt.pointer_move(x, y);
            advance(&mut rt, 0.1);
            let ratio = crate::live::live(&rt.state).split.ratio;
            assert_eq!(ratio, expected, "{orientation:?}");
        }
        rt.pointer_up(max.0, max.1);
        advance(&mut rt, 0.1);
        assert_eq!(crate::live::live(&rt.state).split.ratio, 0.75);
    }
}

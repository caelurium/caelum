use super::*;
use crate::live;
use caelum_core::application::{Command, Event, FeedSession, Provider};
use serde_json::json;

mod pane;

fn fixture(size: (f32, f32), status: &str) -> Runtime<Workspace> {
    let mut rt = live_runtime_size(size);
    rt.update(|s, _| {
        s.live.as_mut().unwrap().fixture = true;
        crate::subagents::scene(s, status);
    });
    advance(&mut rt, 0.3);
    rt
}

fn composer_strip_text(rt: &Runtime<Workspace>) -> String {
    let strip = element(rt, "subagents-composer-strip").path;
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.starts_with(&strip))
        .filter_map(|e| e.text)
        .collect::<Vec<_>>()
        .join(" ")
}

fn sidebar_counts(rt: &Runtime<Workspace>) -> String {
    element(rt, "session-waiting-0").text.unwrap()
}

#[test]
fn grouped_calls_take_one_transcript_row_above_the_expanded_composer() {
    let mut rt = fixture((800.0, 620.0), "mixed");
    let batch = "subagent-0-batch-opencode-tool-explore";
    assert_eq!(element(&rt, batch).expanded, Some(false));
    assert!(rt.find("live-entry-0-opencode-tool-review-0").is_none());
    click(&mut rt, batch);
    assert_eq!(element(&rt, batch).expanded, Some(true));
    assert!(
        rt.find("subagent-batch-open-0-opencode-tool-explore")
            .is_some()
    );
    click(&mut rt, batch);
    click(&mut rt, "subagents-composer-toggle");
    let row = element(&rt, batch).visible;
    assert!(row[3] > 0.0);
    assert!(row[1] + row[3] <= element(&rt, "message-composer").rect[1]);
    advance(&mut rt, 0.3);
    let header = element(&rt, "subagents-composer-toggle").rect;
    let editor = element(&rt, "composer-editor").rect;
    let last = "subagent-task-0-opencode-tool-review-0";
    assert_eq!(element(&rt, last).visible[3], 0.);
    let (x, y) = rt.find("subagents-composer-list-0").unwrap();
    rt.wheel(x, y, -500.);
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, "subagents-composer-toggle").rect, header);
    assert_eq!(element(&rt, "composer-editor").rect, editor);
    let task = element(&rt, last);
    assert!(task.visible[3] >= task.rect[3] - 1.);
    assert!(task.rect[1] + task.rect[3] < editor[1]);
    click(&mut rt, last);
    let app = &live::live(&rt.state).app;
    assert_eq!(app.selected, app.subagent_session(0, "ses_review_0"));
    assert_eq!(app.open_tabs, [FeedSession::Local(0)]);
    click(&mut rt, "subagent-parent");
    assert_eq!(live::live(&rt.state).app.selected, Some(0));
}

#[test]
fn composer_keeps_live_counts_and_waiting_children_ahead_of_history() {
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    let mut rt = design_runtime("thread-subagents", (1512., 982.));
    let toggle = "subagents-composer-toggle";
    let counts = "subagents-composer-counts";
    let full = element(&rt, toggle).label.unwrap();
    assert!(
        full.contains("1 waiting · 6 running · 1 completed"),
        "{full}"
    );
    let sidebar = element(&rt, "session-waiting-0");
    assert_eq!(sidebar.text.as_deref(), Some("1 waiting · 6 running"));
    assert!(!sidebar.text_cut);
    for (size, expected) in [
        ((704., 620.), "1 waiting · 6 running"),
        ((800., 620.), "1 waiting · 6 running · 1 completed"),
        ((1512., 982.), "1 waiting · 6 running · 1 completed"),
    ] {
        rt.set_viewport(size, 1.);
        advance(&mut rt, 0.4);
        let status = element(&rt, counts);
        assert_eq!(status.text.as_deref(), Some(expected));
        assert!(!status.text_cut, "{status:?}");
        let (x, y) = rt.find(counts).unwrap();
        rt.pointer_move(x, y);
        advance(&mut rt, 1.);
        assert_eq!(
            rt.help_tooltip().map(|(text, _)| text),
            (size.0 == 704.).then_some(full.as_str())
        );
    }
    click(&mut rt, "toggle-queued-messages");
    click(&mut rt, toggle);
    advance(&mut rt, 0.3);
    let first = element(&rt, "subagent-task-0-opencode-tool-review-0");
    assert_eq!(first.description.as_deref(), Some("Waiting"));
    assert!(first.rect[1] < element(&rt, "subagent-task-0-opencode-tool-review-6").rect[1]);
    assert!(first.visible[3] >= first.rect[3] - 1.);
    rt.update(|_, tx| tx.focus("subagent-task-0-opencode-tool-review-0", true));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, toggle).expanded, Some(false));
    assert!(element(&rt, toggle).focus_visible);
    assert_eq!(element(&rt, "toggle-queued-messages").expanded, Some(true));
    let parent = &live::live(&rt.state).app.sessions[0];
    assert!(parent.working() && !parent.stopping());

    click(&mut rt, "subagents-composer-inspect");
    assert_drawer_counts(&rt, 1, 6, 1);
    let waiting = "subagent-drawer-row-0-opencode-tool-review-0";
    assert_eq!(
        element(&rt, "subagent-drawer-stop-all").label.as_deref(),
        Some("Stop all")
    );
    click(&mut rt, "subagent-filter-running");
    assert!(rt.find(waiting).is_none());
    click(&mut rt, "subagent-filter-waiting");
    click(&mut rt, waiting);
    assert!(rt.find("subagent-detail-respond").is_some());
    assert!(rt.find("subagent-detail-open").is_none());
    rt.update(|s, _| live::live_mut(s).apply(Event::Questions(vec![])));
    advance(&mut rt, 0.3);
    assert!(rt.find("subagent-detail-respond").is_none());
    assert!(rt.find("subagent-detail-open").is_some());
    click(&mut rt, "subagents-tab-list");
    assert!(rt.find(waiting).is_none());
    assert_drawer_counts(&rt, 0, 7, 1);
    assert_eq!(sidebar_counts(&rt), "7 subagents running");
}

fn provider_event(
    rt: &mut Runtime<Workspace>,
    session: &str,
    method: &str,
    at: u64,
    mut data: serde_json::Value,
) {
    data["sessionID"] = session.into();
    let event = Event::OpenCode(caelum_protocol::OpenCodeEvent {
        project_path: "/project".into(),
        event_type: method.into(),
        id: Some(format!("evt_{at}")),
        created: Some(at),
        location: None,
        data,
    });
    rt.update(|s, _| {
        live::live_mut(s).apply_events([event]);
    });
    advance(rt, 0.1);
}

fn report(rt: &mut Runtime<Workspace>, child: &str, state: &str, at: u64) {
    provider_event(
        rt,
        "ses_parent",
        "session.synthetic",
        at,
        json!({"metadata":{"source":"subagent","childID":child,"agent":"general","state":state}}),
    );
}

fn assert_parent_composer(rt: &Runtime<Workspace>, running: usize) {
    let l = live::live(&rt.state);
    assert!(l.panels.overlay().is_none());
    let app = &l.app;
    let parent = &app.sessions[0];
    assert_eq!(app.selected, Some(0));
    assert!(parent.can_send());
    let send = element(rt, "send");
    assert_eq!(send.label.as_deref(), Some("Send message"));
    assert!(send.focusable);
    assert!(parent.shells.is_empty());
    assert!(rt.find("shell-command-sh_wait").is_none());
    assert!(
        !parent
            .conversation
            .entries
            .iter()
            .any(|e| e.name == "shell" || e.id == "opencode-shell-sh_wait")
    );
    if running == 0 {
        assert!(rt.find("session-activity").is_none());
        assert!(rt.find("subagents-composer-strip").is_none());
        return;
    }

    let label = match running {
        2 => "2 subagents running",
        1 => "1 subagent running · 1 completed",
        _ => unreachable!(),
    };
    let toggle = element(rt, "subagents-composer-toggle");
    assert_eq!(toggle.label.as_deref(), Some(label));
    assert!(toggle.visible[3] > 0.0);
}

fn assert_drawer_counts(rt: &Runtime<Workspace>, waiting: usize, running: usize, completed: usize) {
    if waiting > 0 {
        assert_eq!(
            element(rt, "subagent-filter-waiting").label,
            Some(format!("Waiting ({waiting})"))
        );
    }
    for (key, label) in [
        ("all", format!("All ({})", waiting + running + completed)),
        ("running", format!("Running ({running})")),
        ("completed", format!("Completed ({completed})")),
    ] {
        let tab = element(rt, &format!("subagent-filter-{key}"));
        assert_eq!(tab.label.as_deref(), Some(label.as_str()));
    }
}

fn assert_small_list(rt: &Runtime<Workspace>, summary: &str) {
    assert!(rt.find("subagent-search").is_none());
    assert!(rt.find("subagent-filter-all").is_none());
    assert!(rt.find("subagent-detail-scroll").is_none());
    assert_eq!(
        element(rt, "subagents-summary").text.as_deref(),
        Some(summary)
    );
}

#[test]
fn single_active_subagent_uses_flat_row_with_singular_stop_and_inspect() {
    let mut rt = fixture((800.0, 620.0), "running");
    assert!(rt.find("subagents-composer-strip").is_some());
    assert!(rt.find("subagents-composer-toggle").is_none());
    assert!(rt.find("subagents-composer-stop-all").is_none());
    let strip = composer_strip_text(&rt);
    assert!(strip.contains("Map request flow"), "{strip}");
    assert!(strip.contains("Running"), "{strip}");
    assert!(!strip.to_lowercase().contains("1 subagent"), "{strip}");

    fill(&mut rt, "live-draft-0", "Keep the parent draft");
    click(&mut rt, "subagents-composer-task");
    let app = &live::live(&rt.state).app;
    assert_eq!(app.selected, app.subagent_session(0, "ses_explore"));
    assert_eq!(app.open_tabs, [FeedSession::Local(0)]);
    click(&mut rt, "subagent-parent");
    assert_eq!(
        live::live(&rt.state).drafts[0].text,
        "Keep the parent draft"
    );

    click(&mut rt, "subagents-composer-stop");
    let commands = rt.state.live.as_mut().unwrap().app.commands();
    assert!(commands.iter().any(|(_, command)| matches!(
        command,
        Command::Cancel(key) if key.id == "ses_explore"
    )));

    click(&mut rt, "subagents-composer-inspect");
    assert_eq!(
        live::live(&rt.state).panels.overlay(),
        Some(crate::panels::Screen::Subagents)
    );
    assert!(
        rt.find("subagent-drawer-row-0-opencode-tool-explore")
            .is_some()
    );
}

#[test]
fn idle_parent_shows_running_sibling_until_its_own_terminal_report() {
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    let mut rt = live_runtime();
    rt.update(|s, _| {
        let l = live::live_mut(s);
        l.fixture = true;
        l.app.sessions[0].scope.provider = Provider::OpenCode;
        l.app.sessions[0].remote_id = Some("ses_parent".into());
        l.app.sessions[1].remote_id = Some("ses_b".into());
    });
    fill(&mut rt, "live-draft-0", "Follow-up for the parent");
    for (at, id, child) in [(1000, "a", "ses_a"), (1100, "b", "ses_b")] {
        provider_event(
            &mut rt,
            "ses_parent",
            "session.tool.success",
            at,
            json!({"id":id,"name":"subagent","input":{
                "agent":"general","description":format!("Task {id}"),"background":true
            },"metadata":{"sessionID":child,"status":"running"}}),
        );
    }
    provider_event(&mut rt, "ses_parent", "session.idle", 1200, json!({}));
    provider_event(
        &mut rt,
        "ses_b",
        "session.shell.started",
        1300,
        json!({"shell":{"id":"sh_wait","command":"sleep 60","status":"running","time":{"started":1300}}}),
    );
    assert_eq!(
        live::live(&rt.state).app.sessions[1].shells[0].id,
        "sh_wait"
    );
    assert_parent_composer(&rt, 2);

    report(&mut rt, "ses_a", "completed", 1400);
    assert_parent_composer(&rt, 1);
    click(&mut rt, "subagents-composer-inspect");
    assert_small_list(&rt, "1 running · 1 done · 2 subagents");
    assert_eq!(
        element(&rt, "subagent-drawer-stop-all").label.as_deref(),
        Some("Stop")
    );
    click(&mut rt, "subagent-drawer-row-0-opencode-tool-a");
    assert!(rt.find("subagent-detail-stop").is_none());
    click(&mut rt, "subagents-tab-list");
    click(&mut rt, "subagent-drawer-row-0-opencode-tool-b");
    assert!(rt.find("subagent-detail-stop").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);

    provider_event(
        &mut rt,
        "ses_b",
        "session.shell.ended",
        61300,
        json!({"shell":{"id":"sh_wait","command":"sleep 60","status":"exited","exit":0,
            "time":{"started":1300,"completed":61300}}}),
    );
    let child = &live::live(&rt.state).app.sessions[1];
    assert!(child.shells.is_empty());
    assert!(
        child
            .conversation
            .entries
            .iter()
            .any(|e| e.id == "opencode-shell-sh_wait" && e.complete())
    );
    assert_parent_composer(&rt, 1);

    let text = "<background-result>Child B finished sleep 60.</background-result>";
    provider_event(
        &mut rt,
        "ses_parent",
        "session.synthetic",
        61400,
        json!({"text": text}),
    );
    assert!(
        live::live(&rt.state).app.sessions[0]
            .conversation
            .entries
            .iter()
            .any(|e| e.text == text)
    );
    assert_parent_composer(&rt, 1);

    report(&mut rt, "ses_b", "running", 61500);
    assert_parent_composer(&rt, 1);
    click(&mut rt, "subagents-composer-inspect");
    assert_small_list(&rt, "1 running · 1 done · 2 subagents");
    provider_event(
        &mut rt,
        "ses_parent",
        "session.inbox.enqueued",
        61600,
        json!({"inboxID":"msg_b_done", "item":{"type":"synthetic","payload":{
            "description":"Task b", "metadata":{"source":"subagent","childID":"ses_b","state":"completed"},
            "text":"<background-result kind=\"subagent\" sessionID=\"ses_b\" state=\"completed\" description=\"Task b\">\nDone.\n</background-result>"
        }}}),
    );
    assert_small_list(&rt, "2 done · 2 subagents");
    assert!(rt.find("subagent-drawer-stop-all").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    assert_parent_composer(&rt, 0);
    assert!(rt.find("session-waiting-0").is_none());
    assert!(live::live(&rt.state).app.overview_sessions("").is_empty());
}

#[test]
fn tasks_show_named_progress_complete_in_place_and_copy_prompt_and_result() {
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = fixture(size, "running");
        let clipboard = rune::clipboard::memory();
        rt.use_clipboard(&clipboard);
        let key = "subagent-0-opencode-tool-explore";
        assert_eq!(
            live::live(&rt.state).app.overview_sessions(""),
            [FeedSession::Local(0)]
        );
        assert!(element(&rt, key).visible[3] > 0.0);
        assert_eq!(element(&rt, key).expanded, Some(true));
        assert!(rt.find("subagents-composer-strip").is_some());
        assert!(rt.find("session-activity").is_none());
        assert_eq!(
            element(&rt, "session-waiting-0").label.as_deref(),
            Some("1 subagent running")
        );
        assert!(rt.find("subagents-composer-toggle").is_none());
        let strip = composer_strip_text(&rt);
        assert!(strip.contains("Map request flow"), "{strip}");
        assert!(strip.contains("Running"), "{strip}");
        assert!(rt.find("subagents-composer-stop").is_some());
        assert!(rt.find("subagents-composer-inspect").is_some());
        assert_eq!(
            element(&rt, key).label.as_deref(),
            Some("explore: Map request flow")
        );
        click(&mut rt, "subagent-Prompt-0-opencode-tool-explore-copy");
        let launch = &live::live(&rt.state).app.sessions[0].conversation.entries[1];
        let task = caelum_core::application::subagents::Subagent::from_entry(launch).unwrap();
        assert_eq!(clipboard.text().unwrap().as_str(), task.prompt);
        click(&mut rt, key);
        assert_eq!(element(&rt, key).expanded, Some(false));
        rt.update(|s, _| s.live.as_mut().unwrap().apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
            project_path: "/project".into(), event_type: "session.synthetic".into(),
            id: Some("evt_report".into()), created: Some(caelum_core::application::presentation::now()), location: None,
            data: json!({"sessionID":"ses_parent", "description":"Map request flow",
                "metadata":{"source":"subagent","childID":"ses_explore","agent":"explore","state":"completed"},
                "text":"<subagent sessionID=\"ses_explore\" state=\"completed\" description=\"Map request flow\">\nFound the café handler.\n</subagent>"}),
        })));
        advance(&mut rt, 0.3);
        assert_eq!(element(&rt, key).expanded, Some(false));
        assert!(rt.find("subagents-composer-strip").is_none());
        assert!(rt.find("session-activity").is_none());
        assert!(rt.find("session-waiting-0").is_none());
        assert!(live::live(&rt.state).app.overview_sessions("").is_empty());
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("Completed"))
        );
        click(&mut rt, key);
        reveal(&mut rt, "subagent-Result-0-opencode-tool-explore-copy");
        click(&mut rt, "subagent-Result-0-opencode-tool-explore-copy");
        assert_eq!(
            clipboard.text().unwrap().as_str(),
            "Found the café handler."
        );
        assert!(!rt.elements().iter().any(|e| {
            !e.exiting
                && e.text
                    .as_deref()
                    .is_some_and(|text| text.contains("<subagent") || text.contains("ses_explore"))
        }));
        assert_eq!(
            rt.state.live.as_ref().unwrap().app.sessions[0]
                .conversation
                .entries
                .len(),
            2
        );
    }
}

#[test]
fn parent_activity_takes_precedence_while_subagents_are_running() {
    use caelum_core::application::{Command, Event, Reply, presentation::ActivityKind};
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    let mut rt = fixture((800.0, 620.0), "running");
    let state = &mut rt.state;
    let activity = |state: &Workspace| crate::activity::session_activity(state, 0).map(|a| a.kind);
    assert!(
        state
            .live
            .as_mut()
            .unwrap()
            .app
            .send(0, "Start turn".into())
    );
    assert_eq!(activity(state), Some(ActivityKind::Working));
    {
        let app = &mut state.live.as_mut().unwrap().app;
        let request = app
            .commands()
            .into_iter()
            .find(|(_, command)| matches!(command, Command::Send(..)))
            .unwrap()
            .0;
        app.apply(Event::Completed(request, Ok(Reply::Done)));
    }
    state.live.as_mut().unwrap().app.sessions[0]
        .conversation
        .set_working(true);
    state.live.as_mut().unwrap().app.sessions[0]
        .conversation
        .set_retrying(true);
    assert_eq!(activity(state), Some(ActivityKind::Retrying));
    state.live.as_mut().unwrap().app.sessions[0]
        .conversation
        .set_retrying(false);
    state.live.as_mut().unwrap().app.sessions[0]
        .conversation
        .apply(
            Provider::OpenCode,
            "session.compaction.started",
            &json!({"inputID":"msg_compact", "_created": 1000}),
        );
    assert_eq!(activity(state), Some(ActivityKind::Working));
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.cancel(0);
    });
    advance(&mut rt, 0.2);
    let stopping = crate::activity::session_activity(&rt.state, 0).unwrap();
    assert_eq!(stopping.kind, ActivityKind::Stopping);
    assert_eq!(element(&rt, "session-activity").label, Some(stopping.label));
    let state = &mut rt.state;
    state.live.as_mut().unwrap().app.sessions[0].disconnected = true;
    assert!(activity(state).is_none());
}

#[test]
fn peeking_loads_the_child_without_navigating_and_shows_its_own_question() {
    let mut rt = fixture((800.0, 620.0), "running");
    let header = "subagent-0-opencode-tool-explore";
    click(&mut rt, header);
    click(&mut rt, header);
    let child = live::live(&rt.state)
        .app
        .sessions
        .iter()
        .position(|session| session.remote_id.as_deref() == Some("ses_explore"))
        .unwrap();
    let delegation = "You are a subagent spawned by another session. Trace the request.";
    rt.update(|s, _| {
        live::live_mut(s).app.sessions[child].conversation.history(
            Provider::OpenCode,
            &[json!({"id":"delegation", "type":"user", "text":delegation})],
            false,
        );
    });
    advance(&mut rt, 0.1);
    let shows = |rt: &Runtime<Workspace>, value: &str| {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(value))
    };
    assert!(!shows(&rt, delegation));
    click(&mut rt, "subagents-composer-inspect");
    click(&mut rt, "subagent-drawer-row-0-opencode-tool-explore");
    assert!(!shows(&rt, delegation));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.3);
    let delta = || {
        Event::OpenCode(caelum_protocol::OpenCodeEvent {
            project_path: "/project".into(),
            event_type: "session.text.delta".into(),
            data: json!({"sessionID":"ses_explore","assistantMessageID":"progress","delta":"Checking retries. ","_created":1000}),
            id: None,
            created: Some(1000),
            location: None,
        })
    };
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        assert!(l.apply_events([delta()]));
        assert!(l.apply_events([delta()]), "visible child text changed");
    });
    advance(&mut rt, 0.1);
    let progress = "Checking retries. Checking retries.";
    assert!(shows(&rt, progress));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        let session = &l.app.sessions[child];
        l.apply(Event::Questions(vec![caelum_protocol::QuestionPrompt {
            provider: session.scope.provider.as_str().into(),
            project_path: session.scope.project.clone(),
            session_id: "ses_explore".into(),
            request_id: "child-question".into(),
            title: "Should a manual disconnect stop retries?".into(),
            fields: vec![],
        }]));
    });
    advance(&mut rt, 0.2);
    assert_eq!(live::live(&rt.state).app.selected, Some(0));
    assert!(shows(&rt, "Should a manual disconnect stop retries?"));
    assert!(!shows(&rt, progress));
    assert_eq!(element(&rt, header).description.as_deref(), Some("Waiting"));
    assert_eq!(sidebar_counts(&rt), "1 subagent waiting");
    assert!(rt.find("subagents-composer-toggle").is_none());
    let strip = composer_strip_text(&rt);
    assert!(strip.contains("Map request flow"), "{strip}");
    assert!(strip.contains("Waiting"), "{strip}");
    assert!(!strip.to_lowercase().contains("1 subagent"), "{strip}");
    assert!(rt.find("subagents-composer-stop").is_some());
    assert!(rt.find("subagents-composer-stop-all").is_none());
    assert!(rt.find("subagents-composer-inspect").is_some());
    assert!(rt.accessibility_action(header, rune::accesskit::Action::Focus, None));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.25);
    assert_eq!(element(&rt, header).expanded, Some(false));
    rt.update(|s, _| assert!(!s.live.as_mut().unwrap().apply_events([delta()])));
    let app = &live::live(&rt.state).app;
    assert_eq!(app.selected, Some(0));
    assert!(!app.sessions[0].stopping());
}

#[test]
fn finished_launch_only_surfaces_live_input_from_a_resumed_child() {
    let mut rt = fixture((800.0, 620.0), "completed");
    click(&mut rt, "subagent-open-0-opencode-tool-explore");
    let child = live::live(&rt.state).app.selected.unwrap();
    click(&mut rt, "subagent-parent");
    let question = caelum_protocol::QuestionPrompt {
        provider: "opencode".into(),
        project_path: "/project".into(),
        session_id: "ses_explore".into(),
        request_id: "followup-question".into(),
        title: "Retry this request?".into(),
        fields: vec![],
    };
    let approval = caelum_protocol::ApprovalPrompt {
        provider: question.provider.clone(),
        project_path: question.project_path.clone(),
        session_id: Some(question.session_id.clone()),
        request_id: "followup-approval".into(),
        summary: "Read the retry configuration".into(),
        description: String::new(),
        repeatable: None,
        attempt: String::new(),
    };
    rt.update(|s, _| {
        let l = live::live_mut(s);
        l.apply(Event::Questions(vec![caelum_protocol::QuestionPrompt {
            request_id: "old-question".into(),
            ..question.clone()
        }]));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("subagents-composer-strip").is_none());
    rt.update(|s, _| {
        let l = live::live_mut(s);
        l.apply(Event::Questions(vec![]));
        l.apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
            project_path: question.project_path.clone(),
            event_type: "session.execution.started".into(),
            id: Some("evt_followup".into()),
            created: Some(caelum_core::application::presentation::now()),
            location: None,
            data: json!({"sessionID": question.session_id}),
        }));
        assert!(l.app.sessions[child].working());
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("subagents-composer-strip").is_none());
    rt.update(|s, _| {
        let l = live::live_mut(s);
        let entries = &mut l.app.sessions[0].conversation.entries;
        let mut join = entries.last().unwrap().clone();
        join.id = "opencode-tool-join".into();
        entries.push(join);
        l.apply(Event::Questions(vec![question]));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("subagents-composer-toggle").is_none());
    let strip = composer_strip_text(&rt);
    assert_eq!(strip.matches("Map request flow").count(), 1, "{strip}");
    assert_eq!(sidebar_counts(&rt), "1 subagent waiting");
    assert!(strip.contains("Waiting"), "{strip}");
    assert!(!strip.to_lowercase().contains("1 subagent"), "{strip}");
    assert!(rt.find("subagents-composer-stop-all").is_none());
    assert!(rt.find("subagents-composer-inspect").is_some());
    click(&mut rt, "subagents-composer-inspect");
    assert_small_list(&rt, "1 waiting · 1 subagent");
    assert!(rt.find("subagent-drawer-stop-all").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    rt.update(|s, _| {
        let l = live::live_mut(s);
        l.apply(Event::Approvals(vec![approval]));
        l.apply(Event::Questions(vec![]));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("subagents-composer-toggle").is_none());
    let strip = composer_strip_text(&rt);
    assert!(strip.contains("Map request flow"), "{strip}");
    assert!(strip.contains("Waiting"), "{strip}");
    rt.update(|s, _| live::live_mut(s).apply(Event::Approvals(vec![])));
    advance(&mut rt, 0.2);
    assert!(rt.find("subagents-composer-strip").is_none());
}

#[test]
fn opening_and_returning_to_a_child_preserves_both_native_editors() {
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    let mut rt = fixture((800.0, 620.0), "completed");
    fill(&mut rt, "live-draft-0", "Parent café draft");
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.sessions[1].scope.provider = Provider::OpenCode;
        l.app.sessions[1].remote_id = Some("ses_explore".into());
        l.app.sessions[1].draft = "Child draft".into();
        l.drafts[1].replace_text("Child draft");
        l.app.commands();
    });
    click(&mut rt, "subagent-open-0-opencode-tool-explore");
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(1));
    let app = &live::live(&rt.state).app;
    assert_eq!(app.open_tabs, [FeedSession::Local(0)]);
    assert_eq!(app.snapshot().selected, Some(0));
    assert!(rt.find("t-local-1").is_none());
    click(&mut rt, "rail-back");
    assert_eq!(live::live(&rt.state).app.selected, Some(0));
    click(&mut rt, "rail-forward");
    assert_eq!(live::live(&rt.state).app.selected, Some(1));
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[1].text,
        "Child draft"
    );
    click(&mut rt, "subagent-parent");
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
    assert_eq!(live::live(&rt.state).app.open_tabs, [FeedSession::Local(0)]);
    assert_eq!(
        rt.state.live.as_ref().unwrap().drafts[0].text,
        "Parent café draft"
    );
    assert!(
        !rt.state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .iter()
            .any(|(_, command)| matches!(command, Command::Start(..) | Command::Send(..)))
    );
}

#[test]
fn failed_results_and_long_text_stay_readable_and_bounded_in_compact_layouts() {
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    let mut rt = fixture((800.0, 620.0), "error");
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("Failed"))
    );
    let output = "Long café result\n".repeat(2000);
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.sessions[0]
            .conversation
            .entries[1]
            .output
            .clone_from(&output);
    });
    advance(&mut rt, 0.3);
    assert!(element(&rt, "subagent-Result-0-opencode-tool-explore-scroll").rect[3] <= 220.1);
    assert!(element(&rt, "composer-editor").visible[3] >= 46.0);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    reveal(&mut rt, "subagent-Result-0-opencode-tool-explore-copy");
    click(&mut rt, "subagent-Result-0-opencode-tool-explore-copy");
    assert_eq!(clipboard.text().unwrap().as_str(), output);
}

#[test]
fn subagent_drawer_loads_only_on_selection_and_stops_from_the_footer() {
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    let mut rt = fixture((900.0, 680.0), "running");
    click(&mut rt, "subagents-composer-inspect");
    assert_small_list(&rt, "1 running · 1 subagent");
    assert!(
        live::live(&rt.state)
            .app
            .subagent_session(0, "ses_explore")
            .is_none()
    );
    click(&mut rt, "subagent-drawer-stop-all");
    let commands = rt.state.live.as_mut().unwrap().app.commands();
    assert!(commands.iter().any(|(_, cmd)| matches!(
        cmd,
        Command::Cancel(key) if key.id == "ses_explore"
    )));
    click(&mut rt, "subagent-drawer-row-0-opencode-tool-explore");
    click(&mut rt, "subagent-detail-open");
    assert!(live::live(&rt.state).panels.overlay().is_none());
    assert_ne!(live::live(&rt.state).app.selected, Some(0));
}

#[test]
fn inspecting_secondary_children_survives_focus_change_and_returns_in_the_same_pane() {
    use crate::split::{self, ActivePane, SecondaryPane, SplitOrientation};
    let mut rt = fixture((1440.0, 900.0), "running");
    rt.update(|s, _| {
        live::live_mut(s).app.select(1);
        split::open_session(s, 0, SplitOrientation::Horizontal);
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "live-draft-0", "Keep secondary draft");
    click(&mut rt, "subagents-composer-inspect");
    advance(&mut rt, 0.2);
    assert!(live::live(&rt.state).panels.modal().is_none());
    rt.update(|s, _| split::focus_pane(s, ActivePane::Primary));
    click(&mut rt, "subagent-drawer-row-0-opencode-tool-explore");
    let child = live::live(&rt.state)
        .app
        .subagent_session(0, "ses_explore")
        .unwrap();
    assert!(live::live(&rt.state).subagents.peeking(child));
    assert_eq!(live::live(&rt.state).app.selected, Some(1));
    provider_event(
        &mut rt,
        "ses_explore",
        "session.text.delta",
        1000,
        json!({"assistantMessageID":"progress","delta":"Reading the router."}),
    );
    let inspector = element(&rt, "workspace-route").path;
    assert!(rt.elements().iter().any(
        |e| e.path.starts_with(&inspector) && e.text.as_deref() == Some("Reading the router.")
    ));
    click(&mut rt, "subagent-detail-stop");
    assert!(
        live::live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, c)| { matches!(c, Command::Cancel(key) if key.id == "ses_explore") })
    );
    click(&mut rt, "subagent-detail-open");
    assert_eq!(
        live::live(&rt.state).split.visible_secondary(),
        Some(&SecondaryPane::Session(child))
    );
    assert!(
        !live::live(&rt.state)
            .app
            .open_tabs
            .contains(&FeedSession::Local(child))
    );
    click(&mut rt, "subagent-parent");
    let l = live::live(&rt.state);
    assert_eq!(l.app.selected, Some(1));
    assert_eq!(
        l.split.visible_secondary(),
        Some(&SecondaryPane::Session(0))
    );
    assert_eq!(l.drafts[0].text, "Keep secondary draft");
}

#[test]
fn nested_orchestrator_workers_appear_in_composer_strip_and_drawer() {
    let families = spec().families;
    let _fonts = rune::text::with_families(families.0, families.1);
    let mut rt = fixture((900.0, 680.0), "running");
    rt.update(|s, _| {
        let l = live::live_mut(s);
        let scope = l.app.sessions[0].scope.clone();
        l.app.sessions[0].conversation.entries.clear();
        l.app.sessions[0].conversation.history(
            Provider::OpenCode,
            &[json!({
                "id": "msg_orch",
                "type": "assistant",
                "time": {"created": 1000, "completed": 1100},
                "content": [{
                    "type": "tool",
                    "id": "orch",
                    "name": "subagent",
                    "time": {"created": 1000, "completed": 1100},
                    "state": {
                        "status": "completed",
                        "input": {
                            "agent": "orchestrator",
                            "description": "Coordinate calculator build",
                            "prompt": "Build calculator",
                            "background": true
                        },
                        "metadata": {"sessionID": "ses_orch", "status": "running"},
                        "content": [{"type": "text", "text": "Running"}]
                    }
                }]
            })],
            false,
        );
        let orch = l.app.peek_subagent(0, "opencode-tool-orch").unwrap();
        l.app.sessions[orch].scope = scope;
        l.app.sessions[orch].conversation.history(
            Provider::OpenCode,
            &[json!({
                "id": "msg_w1",
                "type": "assistant",
                "time": {"created": 1200, "completed": 1300},
                "content": [{
                    "type": "tool",
                    "id": "w1",
                    "name": "subagent",
                    "time": {"created": 1200, "completed": 1300},
                    "state": {
                        "status": "completed",
                        "input": {
                            "agent": "general",
                            "description": "Build engine.js",
                            "prompt": "Write engine.js",
                            "background": true
                        },
                        "metadata": {"sessionID": "ses_w1", "status": "running"},
                        "content": [{"type": "text", "text": "Running"}]
                    }
                }]
            })],
            false,
        );
        l.sync_editors();
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "subagents-composer-toggle");
    assert!(
        live::live(&rt.state)
            .subagents
            .composer_expanded
            .contains(&0)
    );
    assert!(rt.find("subagents-composer-stop-all").is_some());
    assert!(rt.find("subagents-composer-inspect").is_some());
    let strip = composer_strip_text(&rt);
    assert!(strip.contains("1 Orchestrator"), "{strip}");
    assert!(strip.contains("1 worker"), "{strip}");
    assert_eq!(sidebar_counts(&rt), "2 subagents running");
    assert!(strip.contains("Coordinate calculator build"), "{strip}");
    assert!(strip.contains("Build engine.js"), "{strip}");

    rt.update(|s, _| {
        live::live_mut(s).apply(Event::OpenCode(caelum_protocol::OpenCodeEvent {
            project_path: "/project".into(),
            event_type: "session.synthetic".into(),
            id: Some("evt_orch_done".into()),
            created: Some(1400),
            location: None,
            data: json!({
                "sessionID": "ses_parent",
                "metadata": {"source":"subagent", "childID":"ses_orch", "state":"completed"},
                "text": "Dispatched the worker."
            }),
        }));
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("subagents-composer-toggle").is_some());
    assert!(rt.find("subagents-composer-stop-all").is_some());
    let strip = composer_strip_text(&rt);
    assert!(!strip.contains("Coordinate calculator build"), "{strip}");
    assert!(strip.contains("Build engine.js"), "{strip}");
    assert!(strip.to_lowercase().contains("1 completed"), "{strip}");
    assert_eq!(sidebar_counts(&rt), "1 subagent running");
    click(&mut rt, "subagents-composer-inspect");
    assert_small_list(&rt, "1 running · 1 done · 2 subagents");
    assert!(
        rt.find("subagent-drawer-row-0-opencode-tool-orch")
            .is_some()
    );
    let orchestrator = live::live(&rt.state)
        .app
        .subagent_session(0, "ses_orch")
        .unwrap();
    let worker_row = format!("subagent-drawer-row-{orchestrator}-opencode-tool-w1");
    click(&mut rt, &worker_row);
    click(&mut rt, "subagent-detail-open");
    let selected = live::live(&rt.state).app.selected.unwrap();
    assert_eq!(
        live::live(&rt.state).app.sessions[selected]
            .remote_id
            .as_deref(),
        Some("ses_w1")
    );
    assert_eq!(live::live(&rt.state).app.open_tabs, [FeedSession::Local(0)]);
    assert_eq!(live::live(&rt.state).app.snapshot().selected, Some(0));
    click(&mut rt, "subagent-parent");
    assert_eq!(live::live(&rt.state).app.selected, Some(0));
}

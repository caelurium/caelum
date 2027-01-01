use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{Command, Event, Reply};
use caelum_protocol::{ApprovalDecision, ApprovalPrompt, ApprovalRule};

fn settle(rt: &mut Runtime<Workspace>) {
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let (id, _) = app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Approve(_, ApprovalDecision::AllowOnce)))
            .unwrap_or_else(|| panic!("missing decision for {:?}", app.approvals));
        app.apply(Event::Approvals(vec![]));
        app.apply(Event::Completed(id, Ok(Reply::Done)));
    });
    advance(rt, 0.2);
}

fn assert_always_decision(rt: &mut Runtime<Workspace>, prompt: &ApprovalPrompt) {
    let commands = live_mut(&mut rt.state).app.commands();
    let mut decisions = commands.iter().filter_map(|(_, command)| match command {
        Command::Approve(p, decision) => Some((p, *decision)),
        _ => None,
    });
    assert_eq!(
        decisions.next(),
        Some((prompt, ApprovalDecision::AllowAlways))
    );
    assert_eq!(decisions.next(), None);
}

#[test]
fn always_allow_is_per_request_in_the_transcript_and_narrow_sidebar() {
    let mut rt = design_runtime("approval-antigravity", (800., 620.));
    let mut prompts = live(&rt.state).app.approvals.clone();
    let inline = "allow-always-issues";
    let floating = "floating-approval-always";
    assert_eq!(
        element(&rt, floating).rect[1],
        element(&rt, "floating-approval-approve").rect[1]
    );
    prompts[0].supports_allow_always = false;
    rt.update(|s, _| {
        s.sidebar.set_width(200.);
        live_mut(s).app.apply(Event::Approvals(prompts.clone()));
    });
    advance(&mut rt, 0.3);
    assert!(rt.find(inline).is_none());
    assert!(element(&rt, floating).focusable);
    prompts[0].supports_allow_always = true;
    prompts[1].supports_allow_always = false;
    rt.update(|s, _| live_mut(s).app.apply(Event::Approvals(prompts.clone())));
    advance(&mut rt, 0.3);
    assert!(rt.find(floating).is_none());
    assert!(element(&rt, inline).focusable);
    assert!(rt.find("allow-similar-issues").is_none());

    prompts[1].supports_allow_always = true;
    rt.update(|s, _| live_mut(s).app.apply(Event::Approvals(prompts.clone())));
    advance(&mut rt, 0.3);
    reveal(&mut rt, inline);
    for key in [
        inline,
        floating,
        "floating-approval-approve",
        "floating-approval-deny",
    ] {
        let button = element(&rt, key);
        assert!(button.visible[2] >= button.rect[2] - 1., "{button:?}");
        assert!(button.visible[3] >= button.rect[3] - 1., "{button:?}");
    }
    for (key, prompt) in [(inline, &prompts[0]), (floating, &prompts[1])] {
        assert_eq!(element(&rt, key).label.as_deref(), Some("Always allow"));
        click(&mut rt, key);
        assert!(!element(&rt, key).focusable);
        assert_always_decision(&mut rt, prompt);
    }
}

#[test]
fn overview_always_allow_dispatches_the_exact_offer_in_rows_and_details() {
    for (expanded, size) in [(false, (800., 620.)), (true, (1280., 1000.))] {
        let mut rt = design_runtime("conversation-overview", size);
        let always = "overview-allow-always-4";
        if expanded {
            key(&mut rt, Key::Down, Mods::default());
            assert!(element(&rt, "overview-session-4").item_selected);
        }
        assert!(rt.find(always).is_none());
        rt.update(|s, _| {
            let app = &mut live_mut(s).app;
            app.sessions[4].scope.provider = caelum_core::application::Provider::Antigravity;
            let prompt = &mut app.approvals[0];
            prompt.provider = "antigravity".into();
            prompt.supports_allow_always = true;
            prompt.repeatable = None;
        });
        advance(&mut rt, 0.3);
        reveal(&mut rt, always);
        assert!(rt.find("overview-allow-similar-4").is_none());
        let button = element(&rt, always);
        assert_eq!(button.path.contains("overview-preview"), expanded);
        assert_eq!(button.label.as_deref(), Some("Always allow"));
        assert!(button.visible[2] >= button.rect[2] - 1., "{button:?}");
        let prompt = live(&rt.state).app.approvals[0].clone();
        click(&mut rt, always);
        assert!(!element(&rt, "overview-approve-4").focusable);
        assert!(!element(&rt, "overview-deny-4").focusable);
        assert_always_decision(&mut rt, &prompt);
    }
}

#[test]
fn approval_controls_show_matches_in_the_transcript_and_revoke_from_the_heading() {
    let mut rt = design_runtime("approval", (800., 620.));
    let mut p = live(&rt.state).app.approvals[0].clone();
    click(&mut rt, "allow-similar-fixture");
    settle(&mut rt);
    assert_eq!(
        element(&rt, "session-approval-rules").label.as_deref(),
        Some("1 auto-allow rule")
    );
    p.attempt = "automatic".into();
    rt.update(|s, _| live_mut(s).app.apply(Event::Approvals(vec![p.clone()])));
    settle(&mut rt);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Auto-approved · Session rule"))
    );
    p.repeatable = Some(ApprovalRule::ExactCommand("git status".into()));
    p.attempt = "inspect".into();
    rt.update(|s, _| live_mut(s).app.apply(Event::Approvals(vec![p.clone()])));
    advance(&mut rt, 0.2);
    reveal(&mut rt, "allow-similar-fixture");
    click(&mut rt, "allow-similar-fixture");
    settle(&mut rt);
    let mut pending = p.clone();
    pending.repeatable = None;
    pending.attempt = "still-pending".into();
    rt.update(|s, _| {
        live_mut(s)
            .app
            .apply(Event::Approvals(vec![pending.clone()]))
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "session-approval-rules");
    assert!(rt.elements().iter().any(|e| e.text.as_deref()
        == Some("Run git status in the checkout root")
        && e.visible[3] > 0.));
    assert!(rt.accessibility_action("revoke-rule-0", rune::accesskit::Action::Focus, None));
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    key(&mut rt, Key::Escape, Mods::default());
    // The trigger was hidden while the page was open. As soon as the page closes
    // it must land where it can be clicked, rather than gliding to its new
    // position after the rule count changed.
    let trigger = element(&rt, "session-approval-rules");
    let (x, y) = (
        trigger.rect[0] + trigger.rect[2] / 2.0,
        trigger.rect[1] + trigger.rect[3] / 2.0,
    );
    assert!(
        x >= trigger.target[0]
            && x <= trigger.target[0] + trigger.target[2]
            && y >= trigger.target[1]
            && y <= trigger.target[1] + trigger.target[3],
        "heading trigger should be hittable as soon as the rules page closes: {trigger:?}"
    );
    assert_eq!(live(&rt.state).app.approvals[0].attempt, "still-pending");
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, c)| !matches!(c, Command::Approve(..)))
    );
    assert_eq!(
        element(&rt, "session-approval-rules").label.as_deref(),
        Some("1 auto-allow rule")
    );
    click(&mut rt, "session-approval-rules");
    assert!(rt.accessibility_action("clear-approval-rules", rune::accesskit::Action::Focus, None));
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    assert!(rt.find("session-approval-rules").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.1);
    assert!(rt.find("approval-rules").is_none());
    p.repeatable = None;
    rt.update(|s, _| live_mut(s).app.apply(Event::Approvals(vec![p])));
    advance(&mut rt, 0.2);
    assert!(!element(&rt, "allow-similar-fixture").focusable);
    assert!(element(&rt, "allow-once-fixture").focusable);
}

#[test]
fn approval_description_wraps_long_unbroken_tokens_within_the_card() {
    let mut rt = design_runtime("approval", (800., 620.));
    let mut p = live(&rt.state).app.approvals[0].clone();
    p.description = "RecvTimeoutError};').replace('mpsc::channel::<Vec<String>>()','std::sync::mpsc::channel::<Vec<String>>()')".into();
    let id = p.attempt.clone();
    rt.update(|s, _| live_mut(s).app.apply(Event::Approvals(vec![p])));
    advance(&mut rt, 0.2);
    let container_key = format!("approval-description-{id}");
    let text_key = format!("approval-description-text-{id}");
    reveal(&mut rt, &container_key);
    let container = element(&rt, &container_key).rect;
    let body = element(&rt, &text_key).rect;
    assert!(
        body[0] >= container[0] && body[0] + body[2] <= container[0] + container[2] + 1.0,
        "approval description text should stay inside container: container={container:?} body={body:?}"
    );
    assert!(
        body[3] > 24.0,
        "long unbroken token should wrap onto multiple lines: body={body:?}"
    );
}

fn approval_prompt(
    scope: &caelum_core::application::Scope,
    session: &str,
    request: &str,
    summary: &str,
    command: &str,
    attempt: &str,
) -> ApprovalPrompt {
    ApprovalPrompt {
        provider: scope.provider.as_str().into(),
        project_path: scope.project.clone(),
        session_id: Some(session.into()),
        request_id: request.into(),
        summary: summary.into(),
        description: format!("Command: {command}"),
        attempt: attempt.into(),
        repeatable: None,
        supports_allow_always: false,
    }
}

fn background_session(l: &mut crate::live::Live, thread: &str) {
    l.app.select(0);
    l.app.sessions[0].remote_id = Some("thread-main".into());
    l.app.sessions[1].remote_id = Some(thread.into());
    l.app.sessions[1].title = "Background session".into();
}

fn background_prompt(state: &Workspace, request: &str, attempt: &str) -> ApprovalPrompt {
    approval_prompt(
        &live(state).app.sessions[1].scope,
        "thread-background",
        request,
        "Run the background checks?",
        "cargo test -p caelum-core",
        attempt,
    )
}

#[test]
fn floating_approval_queues_same_thread_requests_and_moves_past_a_blocked_one() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    let (first, second, release) = {
        let l = live(&rt.state);
        (
            approval_prompt(
                &l.app.sessions[1].scope,
                "thread-build",
                "float-build-first",
                "Run the workspace checks?",
                "cargo test --workspace --locked",
                "attempt-build-first",
            ),
            approval_prompt(
                &l.app.sessions[1].scope,
                "thread-build",
                "float-build-second",
                "Rerun the focused checks?",
                "cargo test -p caelum-core",
                "attempt-build-second",
            ),
            approval_prompt(
                &l.app.sessions[2].scope,
                "thread-release",
                "float-release",
                "Package the release build?",
                "cargo build --release -p caelum-desktop",
                "attempt-release",
            ),
        )
    };
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.select(0);
        l.app.sessions[0].remote_id = Some("thread-main".into());
        for (index, session) in [(1, "thread-build"), (2, "thread-release")] {
            l.app.sessions[index].remote_id = Some(session.into());
            l.app.sessions[index].title = format!("Background session {index}");
        }
        l.app.apply(Event::Approvals(vec![
            first.clone(),
            second.clone(),
            release.clone(),
        ]));
    });
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "floating-approval-count").text.as_deref(),
        Some("1 of 3")
    );
    assert_eq!(
        element(&rt, "floating-approval-command").text.as_deref(),
        Some("cargo test --workspace --locked")
    );

    click(&mut rt, "floating-approval-approve");
    let issued: Vec<_> = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .filter(|(_, command)| {
            matches!(
                command,
                Command::Approve(prompt, ApprovalDecision::AllowOnce)
                    if prompt.request_id == "float-build-first"
            )
        })
        .collect();
    assert_eq!(issued.len(), 1);
    let first_id = issued[0].0;
    assert_eq!(
        element(&rt, "floating-approval-count").text.as_deref(),
        Some("2 of 3"),
        "the waiting request must not mask the next same-thread request"
    );
    assert_eq!(
        element(&rt, "floating-approval-command").text.as_deref(),
        Some("cargo test -p caelum-core")
    );

    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.apply(Event::Approvals(vec![second.clone(), release.clone()]));
        app.apply(Event::Completed(first_id, Ok(Reply::Done)));
    });
    advance(&mut rt, 0.6); // A new click, outside the double-click interval.
    assert_eq!(
        element(&rt, "floating-approval-count").text.as_deref(),
        Some("1 of 2")
    );
    assert_eq!(
        element(&rt, "floating-approval-command").text.as_deref(),
        Some("cargo test -p caelum-core")
    );
    click(&mut rt, "floating-approval-approve");
    let issued: Vec<_> = live_mut(&mut rt.state).app.commands();
    assert_eq!(issued.len(), 1);
    assert!(matches!(
        &issued[0].1,
        Command::Approve(prompt, ApprovalDecision::AllowOnce)
            if prompt.request_id == "float-build-second"
    ));
    let second_id = issued[0].0;
    assert_eq!(
        element(&rt, "floating-approval-command").text.as_deref(),
        Some("cargo build --release -p caelum-desktop"),
        "an actionable request behind a waiting one stays reachable"
    );

    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.apply(Event::Approvals(vec![release.clone()]));
        app.apply(Event::Completed(second_id, Ok(Reply::Done)));
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("floating-approval-count").is_none());
    click(&mut rt, "floating-approval-deny");
    let deny: Vec<_> = live_mut(&mut rt.state).app.commands();
    assert_eq!(deny.len(), 1);
    assert!(matches!(
        &deny[0].1,
        Command::Approve(prompt, ApprovalDecision::Deny)
            if prompt.request_id == "float-release"
    ));
    let deny_id = deny[0].0;
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.apply(Event::Approvals(vec![]));
        app.apply(Event::Completed(deny_id, Ok(Reply::Done)));
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("floating-approval-overlay").is_none());
}

#[test]
fn compact_requests_leave_both_projects_in_view_and_keep_decision_targets_still() {
    let mut rt = design_runtime("approval-floating", (800., 620.));
    for key in ["live-session-1", "live-session-0"] {
        let row = element(&rt, key);
        assert!(row.visible[3] >= row.rect[3] - 1., "{row:?}");
    }
    assert_eq!(status_dot(&rt, "nav-settings"), None);
    rt.update(|s, _| {
        s.sidebar.set_width(200.);
        let app = &mut live_mut(s).app;
        let scope = app.sessions[app.selected.unwrap()].scope.clone();
        app.notices.insert(scope, "Unavailable".into());
    });
    advance(&mut rt, 0.4);
    click(&mut rt, "search-sessions");
    advance(&mut rt, 0.4);
    let actions = |rt: &Runtime<Workspace>| {
        ["floating-approval-deny", "floating-approval-approve"].map(|key| element(rt, key).rect)
    };
    let initial = actions(&rt);
    for decision in ["floating-approval-approve", "floating-approval-deny"] {
        click(&mut rt, decision);
        advance(&mut rt, 0.4);
        assert_eq!(actions(&rt), initial);
        assert!(status_dot(&rt, "nav-settings").is_some());
        for key in ["nav-settings", "nav-chats"] {
            let button = element(&rt, key);
            assert!(button.rect[1] + button.rect[3] <= 620., "{button:?}");
        }
    }
    let reason = element(&rt, "floating-approval-blocked");
    assert!(reason.visible[3] >= reason.rect[3] - 1.);
    let command = element(&rt, "floating-approval-command");
    assert!(command.visible[1] + command.visible[3] <= initial[0][1]);
}

#[test]
fn a_double_click_cannot_decide_the_next_background_request() {
    for (button, decision) in [
        ("floating-approval-approve", ApprovalDecision::AllowOnce),
        ("floating-approval-deny", ApprovalDecision::Deny),
    ] {
        let mut rt = design_runtime("approval-floating", (800., 620.));
        let draft = live(&rt.state).drafts[0].text.clone();
        let decisions = |rt: &mut Runtime<Workspace>| {
            live_mut(&mut rt.state)
                .app
                .commands()
                .into_iter()
                .filter_map(|(_, command)| match command {
                    Command::Approve(prompt, decision) => Some((prompt.request_id, decision)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let (x, y) = rt.find(button).unwrap();
        rt.pointer_move(x, y);
        for _ in 0..2 {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            advance(&mut rt, 0.11);
        }
        assert_eq!(decisions(&mut rt), [("floating-rune".into(), decision)]);
        assert_eq!(
            element(&rt, "floating-approval-count").text.as_deref(),
            Some("2 of 2")
        );
        assert!(element(&rt, button).focusable);
        advance(&mut rt, 0.6);
        click(&mut rt, button);
        assert_eq!(
            decisions(&mut rt),
            [("floating-rune-clippy".into(), decision)]
        );
        assert_eq!(live(&rt.state).drafts[0].text, draft);
    }
}

#[test]
fn keyboard_approval_advances_once_per_space_press() {
    let mut rt = design_runtime("approval-floating", (800., 620.));
    rt.update(|_, tx| tx.focus("floating-approval-approve", true));
    advance(&mut rt, 0.1);
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    advance(&mut rt, 0.2);
    rt.repeat_key(KeyEvent {
        key: Key::Text(" ".into()),
        mods: Mods::default(),
    });
    advance(&mut rt, 0.1);
    let app = &live(&rt.state).app;
    assert!(app.scoped_approval_pending(&app.approvals[0]));
    assert!(!app.scoped_approval_pending(&app.approvals[1]));
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    advance(&mut rt, 0.1);
    let app = &live(&rt.state).app;
    assert!(app.scoped_approval_pending(&app.approvals[1]));
}

#[test]
fn inline_nonrepeatable_approval_accepts_only_one_decision_until_the_provider_updates() {
    let mut rt = design_runtime("approval", (800., 620.));
    let mut prompt = live(&rt.state).app.approvals[0].clone();
    prompt.repeatable = None;
    rt.update(|s, _| {
        live_mut(s)
            .app
            .apply(Event::Approvals(vec![prompt.clone()]))
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "allow-once-fixture");
    assert!(!element(&rt, "allow-once-fixture").focusable);
    assert!(!element(&rt, "deny-fixture").focusable);
    click(&mut rt, "deny-fixture");
    let decisions: Vec<_> = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .filter_map(|(_, command)| match command {
            Command::Approve(p, decision) if p == prompt => Some(decision),
            _ => None,
        })
        .collect();
    assert_eq!(decisions, [ApprovalDecision::AllowOnce]);
}

#[test]
fn floating_approval_shows_pending_state_and_rejects_a_repeated_click() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    let prompt = {
        let l = live(&rt.state);
        approval_prompt(
            &l.app.sessions[1].scope,
            "thread-build",
            "float-build",
            "Run the workspace checks?",
            "cargo test --workspace --locked",
            "attempt-build",
        )
    };
    rt.update(|s, _| {
        let l = live_mut(s);
        background_session(l, "thread-build");
        l.app.apply(Event::Approvals(vec![prompt.clone()]));
    });
    advance(&mut rt, 0.3);
    live_mut(&mut rt.state).app.commands();
    click(&mut rt, "floating-approval-approve");
    assert_eq!(live_mut(&mut rt.state).app.commands().len(), 1);
    assert_eq!(
        element(&rt, "floating-approval-blocked").text.as_deref(),
        Some("Waiting for the current decision.")
    );
    assert!(!element(&rt, "floating-approval-approve").focusable);
    click(&mut rt, "floating-approval-approve");
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, command)| !matches!(command, Command::Approve(..))),
        "a repeated click must not send another decision"
    );
}

#[test]
fn project_wide_approval_does_not_float_an_inline_or_unrelated_thread() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    let prompt = {
        let l = live(&rt.state);
        let mut prompt = approval_prompt(
            &l.app.sessions[0].scope,
            "unused",
            "project-wide",
            "Allow the project build?",
            "cargo build --workspace",
            "project-wide-attempt",
        );
        prompt.session_id = None;
        prompt.description.clear();
        prompt.summary = "cargo build --workspace".into();
        prompt
    };
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.select(0);
        l.app.sessions[0].remote_id = Some("thread-main".into());
        l.app.sessions[0].title = "Primary thread".into();
        l.app.sessions[0].conversation.set_working(true);
        l.app.sessions[1].remote_id = Some("thread-background".into());
        l.app.sessions[1].title = "Unrelated background thread".into();
        l.app.sessions[1].conversation.set_working(true);
        l.app.apply(Event::Approvals(vec![prompt.clone()]));
    });
    advance(&mut rt, 0.3);
    assert!(
        rt.find("floating-approval-overlay").is_none(),
        "the active selected session already shows the project-wide prompt inline"
    );
    assert!(rt.find("allow-once-project-wide").is_some());

    rt.update(|s, _| live_mut(s).app.select(2));
    advance(&mut rt, 0.3);
    let owner = element(&rt, "floating-approval-owner");
    assert!(
        owner
            .text
            .as_deref()
            .is_some_and(|text| text.ends_with("Project-wide")),
        "project-wide approvals must not borrow an unrelated thread label: {owner:?}"
    );
    assert!(
        !owner
            .text
            .as_deref()
            .is_some_and(|text| text.contains("Unrelated background thread"))
    );
    assert_eq!(
        element(&rt, "floating-approval-command").text.as_deref(),
        Some("cargo build --workspace")
    );
    click(&mut rt, "floating-approval-approve");
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, command)| matches!(
                command,
                Command::Approve(prompt, ApprovalDecision::AllowOnce)
                    if prompt.request_id == "project-wide"
            ))
    );
}

#[test]
fn floating_approval_yields_to_inline_split_and_overview_prompts() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    let (selected, background) = {
        let l = live(&rt.state);
        (
            approval_prompt(
                &l.app.sessions[0].scope,
                "thread-main",
                "inline-selected",
                "Run the selected checks?",
                "cargo test -p caelum-desktop",
                "attempt-selected",
            ),
            background_prompt(&rt.state, "inline-background", "attempt-background"),
        )
    };
    rt.update(|s, _| background_session(live_mut(s), "thread-background"));
    advance(&mut rt, 0.2);
    click(&mut rt, "live-draft-0");
    rt.update(|s, _| {
        live_mut(s)
            .app
            .apply(Event::Approvals(vec![selected.clone(), background.clone()]));
    });
    advance(&mut rt, 0.3);
    assert!(
        element(&rt, "live-draft-0").focused,
        "a background approval must not steal the editor's focus"
    );
    assert_eq!(
        element(&rt, "floating-approval-command").text.as_deref(),
        Some("cargo test -p caelum-core"),
        "the selected session already shows its prompt inline"
    );
    assert!(element(&rt, "allow-once-inline-selected").focusable);

    rt.update(|s, _| crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical));
    advance(&mut rt, 0.3);
    assert!(
        rt.find("floating-approval-overlay").is_none(),
        "the split pane shows its prompt inline"
    );

    rt.update(crate::split::close);
    advance(&mut rt, 0.3);
    assert!(rt.find("floating-approval-overlay").is_some());
    overview_shortcut(&mut rt);
    advance(&mut rt, 0.3);
    assert!(
        rt.find("floating-approval-overlay").is_none(),
        "overview shows every pending request inline"
    );
    assert!(rt.find("overview-approve-0").is_some() || rt.find("overview-approve-1").is_some());
    rt.update(|s, _| crate::overview::close(s, &mut rune::Tx::default()));
    advance(&mut rt, 0.3);
    assert!(rt.find("floating-approval-overlay").is_some());
    rt.update(|s, _| crate::panels::show(s, crate::panels::Screen::Files));
    advance(&mut rt, 0.3);
    assert!(
        rt.find("floating-approval-overlay").is_some(),
        "the approval stays reachable while browsing files"
    );
    rt.update(|s, _| crate::panels::show(s, crate::panels::Screen::Fork));
    advance(&mut rt, 0.3);
    assert!(
        rt.find("floating-approval-overlay").is_none(),
        "a modal dialog owns the surface above the floating approval"
    );
}

#[test]
fn floating_approval_tracks_the_visible_overview_session_list() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    let prompt = background_prompt(&rt.state, "overview-filtered", "overview-filtered-attempt");
    rt.update(|s, _| {
        let l = live_mut(s);
        background_session(l, "thread-background");
        l.app.apply(Event::Approvals(vec![prompt.clone()]));
    });
    advance(&mut rt, 0.3);
    overview_shortcut(&mut rt);
    advance(&mut rt, 0.4);
    assert!(
        rt.find("floating-approval-overlay").is_none(),
        "the visible session row already represents the approval"
    );
    assert!(rt.find("overview-approve-1").is_some());

    click(&mut rt, "nav-pull-requests");
    advance(&mut rt, 0.3);
    assert!(
        rt.find("floating-approval-overlay").is_some(),
        "pull requests do not represent the pending approval"
    );
    overview_shortcut(&mut rt);
    click(&mut rt, "overview-tab-worktrees");
    advance(&mut rt, 0.3);
    assert!(
        rt.find("floating-approval-overlay").is_some(),
        "worktrees do not represent the pending approval"
    );
    click(&mut rt, "overview-tab-sessions");
    advance(&mut rt, 0.3);
    assert!(rt.find("floating-approval-overlay").is_none());

    fill(&mut rt, "overview-search", "absent");
    advance(&mut rt, 0.3);
    assert!(
        rt.find("floating-approval-overlay").is_some(),
        "a filtered-out session cannot represent its approval inline"
    );
    rt.update(|s, _| live_mut(s).overview.search.clear());
    advance(&mut rt, 0.3);
    assert!(rt.find("floating-approval-overlay").is_none());

    click(&mut rt, "overview-group-Waiting");
    advance(&mut rt, 0.3);
    assert!(
        rt.find("floating-approval-overlay").is_some(),
        "a collapsed Waiting group cannot represent its approval inline"
    );
    click(&mut rt, "overview-group-Waiting");
    advance(&mut rt, 0.3);
    click(&mut rt, "overview-filter-settled");
    advance(&mut rt, 0.3);
    assert!(
        rt.find("floating-approval-overlay").is_some(),
        "a bucket filter that hides Waiting cannot represent its approval inline"
    );
    click(&mut rt, "overview-filter-settled");
    advance(&mut rt, 0.3);
    assert!(rt.find("floating-approval-overlay").is_none());
}

#[test]
fn overview_question_keeps_the_approval_reachable_without_duplicate_controls() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    let prompt = background_prompt(&rt.state, "overview-question", "overview-question-attempt");
    rt.update(|s, _| {
        let l = live_mut(s);
        background_session(l, "thread-background");
        let scope = l.app.sessions[1].scope.clone();
        l.app.apply(Event::Approvals(vec![prompt.clone()]));
        l.app
            .apply(Event::Questions(vec![caelum_protocol::QuestionPrompt {
                provider: scope.provider.as_str().into(),
                project_path: scope.project.clone(),
                session_id: "thread-background".into(),
                request_id: "question-background".into(),
                title: "Choose the next step".into(),
                fields: vec![serde_json::json!({
                    "key": "target",
                    "type": "select",
                    "title": "Target",
                    "required": true,
                    "options": [{"value": "one", "label": "One"}],
                    "custom": false
                })],
            }]));
    });
    advance(&mut rt, 0.3);
    overview_shortcut(&mut rt);
    advance(&mut rt, 0.4);
    assert!(
        rt.find("overview-preview-open").is_some()
            && rt
                .elements()
                .iter()
                .any(|e| e.path.contains("overview-preview")
                    && e.text.as_deref() == Some("Choose the next step")),
        "the preview prioritizes the provider question"
    );
    assert!(
        rt.find("overview-approve-1").is_none(),
        "the question row must not duplicate the floating approval controls"
    );
    assert!(
        rt.find("floating-approval-overlay").is_some(),
        "the approval stays reachable while the question is shown inline"
    );
}

#[test]
fn overview_approval_rechecks_checkout_readiness_before_answering() {
    let mut rt = design_runtime("", (1280.0, 1000.0));
    rt.update(|s, _| crate::remote::scene(s, "native-connected"));
    advance(&mut rt, 0.3);
    let (index, prompt) = {
        let l = live(&rt.state);
        let index = l.app.selected.expect("native session");
        let session = &l.app.sessions[index];
        (
            index,
            approval_prompt(
                &session.scope,
                session.remote_id.as_deref().expect("native thread"),
                "overview-readiness",
                "Run the VM checks?",
                "cargo test --workspace",
                "overview-readiness-attempt",
            ),
        )
    };
    rt.update(|s, tx| {
        live_mut(s)
            .app
            .apply(Event::Approvals(vec![prompt.clone()]));
        crate::overview::open(s, tx);
    });
    advance(&mut rt, 0.4);
    let approve = format!("overview-approve-{index}");
    assert!(element(&rt, &approve).focusable);
    let project = prompt.project_path.clone();
    let checkout = caelum_core::remote::native::checkout_id(&project)
        .expect("native checkout")
        .to_owned();
    rt.update(|s, _| {
        live_mut(s)
            .app
            .remote
            .jobs
            .insert(checkout, caelum_core::remote::Job::Deleting(1));
    });
    click(&mut rt, &approve);
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, command)| !matches!(
                command,
                Command::Approve(prompt, _) if prompt.request_id == "overview-readiness"
            )),
        "an unavailable checkout must not receive the overview decision"
    );
}

#[test]
fn routed_narrow_page_keeps_a_background_approval_reachable() {
    let mut rt = live_runtime_size((800.0, 620.0));
    let prompt = background_prompt(&rt.state, "page-background", "page-background-attempt");
    rt.update(|s, _| {
        let l = live_mut(s);
        background_session(l, "thread-background");
        l.app.apply(Event::Approvals(vec![prompt.clone()]));
        let owner = l.app.sessions[1].key().unwrap();
        crate::live::open_rules(l, owner);
    });
    advance(&mut rt, 0.4);
    let l = live(&rt.state);
    assert!(matches!(
        l.panels.placement(l.window_width.get()),
        Some(crate::panels::Placement::Page)
    ));
    assert!(
        rt.find("floating-approval-overlay").is_some(),
        "a page that hides the foreground transcript must not hide a background approval"
    );
    assert_eq!(
        element(&rt, "floating-approval-command").text.as_deref(),
        Some("cargo test -p caelum-core")
    );
}

#[test]
fn secondary_split_only_suppresses_its_own_visible_approval() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    let (visible, background) = {
        let l = live(&rt.state);
        (
            approval_prompt(
                &l.app.sessions[1].scope,
                "thread-split",
                "split-visible",
                "Run the split checks?",
                "cargo test -p caelum-desktop",
                "split-visible-attempt",
            ),
            approval_prompt(
                &l.app.sessions[2].scope,
                "thread-background",
                "split-background",
                "Run the background checks?",
                "cargo test -p caelum-core",
                "split-background-attempt",
            ),
        )
    };
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.select(0);
        l.app.sessions[0].remote_id = Some("thread-main".into());
        l.app.sessions[1].remote_id = Some("thread-split".into());
        l.app.sessions[1].title = "Split session".into();
        l.app.sessions[2].remote_id = Some("thread-background".into());
        l.app.sessions[2].title = "Background session".into();
        l.app
            .apply(Event::Approvals(vec![visible.clone(), background.clone()]));
    });
    rt.update(|s, _| crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical));
    advance(&mut rt, 0.4);
    assert_eq!(
        element(&rt, "floating-approval-command").text.as_deref(),
        Some("cargo test -p caelum-core"),
        "the split shows its own approval inline but must not hide another thread's"
    );
}

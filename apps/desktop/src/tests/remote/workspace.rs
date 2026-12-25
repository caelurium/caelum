use super::*;
use crate::{
    live::{live, live_mut},
    panels::Screen,
};
use caelum_core::remote::{Line, Page, RunStatus, Speaker, ToolState, TurnEnd};

#[test]
fn new_vm_draft_stays_in_its_tab_until_send() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    let id = "checkout-example";
    let original = format!("vm-session-{id}/{id}");
    let count = |rt: &Runtime<Workspace>| live(&rt.state).app.sessions.len();
    key(&mut rt, Key::Escape, Mods::default());
    rt.update(|s, _| {
        live_mut(s)
            .app
            .remote
            .saved
            .checkouts
            .get_mut(id)
            .unwrap()
            .thread
            .provider = caelum_core::remote::VmProvider::Codex;
    });
    let before = count(&rt);
    assert!(element(&rt, &original).item_selected);
    assert_eq!(
        element(&rt, "sidebar-project-name").text.as_deref(),
        Some("caelum")
    );
    rt.update(|s, _| s.sidebar.set_width(200.));
    advance(&mut rt, 0.3);
    let row = element(&rt, &original);
    let host = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&row.path) && e.text.as_deref() == Some("dev-01"))
        .unwrap();
    assert!(!host.text_cut);
    rt.pointer_move(host.rect[0] + 4., host.rect[1] + 4.);
    advance(&mut rt, 1.);
    let (help, _) = rt.help_tooltip().unwrap();
    assert!(help.contains("caelum · VM dev-01 · feat/remote-checkout"));
    fill(
        &mut rt,
        &format!("remote-draft-{id}"),
        "Keep the earlier draft",
    );
    click(&mut rt, "toggle-archived");
    click(&mut rt, "search-sessions");
    assert_eq!(
        element(&rt, "session-search").label.as_deref(),
        Some("Search archived sessions")
    );
    fill(&mut rt, "session-search", "No such session");
    click(&mut rt, "thread-tabs-new");

    let c = &live(&rt.state).app.remote.saved.checkouts[id];
    assert_eq!(c.thread.conversation(), Some("thread-example"));
    let editor = live(&rt.state).app.selected.unwrap();
    let fresh = format!("live-session-{editor}");
    assert_eq!(count(&rt), before + 1);
    assert!(rt.find(&fresh).is_none());
    assert_eq!(
        element(&rt, "sidebar-project-name").text.as_deref(),
        Some("caelum")
    );
    assert!(!element(&rt, &original).item_selected);
    assert!(
        element(&rt, &original)
            .description
            .unwrap()
            .contains("Draft")
    );

    click(&mut rt, "new-session");
    assert_eq!(count(&rt), before + 1);
    assert_eq!(live(&rt.state).app.selected, Some(editor));
    fill(&mut rt, &format!("live-draft-{editor}"), "A separate task");
    assert_eq!(
        live(&rt.state).app.sessions[editor].draft,
        "A separate task"
    );
    reveal(&mut rt, &original);
    click(&mut rt, &original);
    assert!(element(&rt, &original).focused);
    let c = &live(&rt.state).app.remote.saved.checkouts[id];
    assert_eq!(c.thread.draft, "Keep the earlier draft");
    assert_eq!(c.thread.conversation(), Some("thread-example"));
    assert!(element(&rt, &original).item_selected);
    assert!(
        !element(&rt, &original)
            .description
            .unwrap()
            .contains("Draft")
    );
    assert!(rt.find(&fresh).is_none());

    click(&mut rt, &format!("t-local-{editor}"));
    advance(&mut rt, 0.2);
    assert!(rt.find(&fresh).is_none());
    let app = &mut live_mut(&mut rt.state).app;
    assert_eq!(app.selected, Some(editor));
    assert_eq!(app.sessions[editor].draft, "A separate task");
    assert!(app.sessions[editor].remote_id.is_none());
    assert!(
        app.commands()
            .iter()
            .all(|(_, op)| !matches!(op, Command::Remote(Operation::Prompt(..))))
    );
}

#[test]
fn launcher_scrolls_through_all_vm_actions_in_the_project_list() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| {
        crate::remote::scene(s, "remote-machine");
        let saved = &mut live_mut(s).app.remote.saved;
        let template = saved.checkouts["checkout-example"].clone();
        for i in 0..12 {
            saved
                .checkouts
                .insert(format!("vm-{i:02}"), template.clone());
        }
        crate::panels::open_launcher(s);
    });
    advance(&mut rt, 0.2);
    let viewport = element(&rt, "launcher-projects-scroll");
    assert!(viewport.scroll_axes[1]);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.path.starts_with(&viewport.path)
                && e.path != viewport.path
                && e.scroll_axes[1])
    );
    reveal(&mut rt, "launch-vm-row-vm-11");
    for key in ["launch-vm-vm-11", "launch-pi-vm-11"] {
        let action = element(&rt, key);
        assert!(action.focusable && action.visible[3] >= action.rect[3] - 1.);
    }
}

#[test]
fn vm_launcher_opens_pi_without_submitting_or_replacing_the_previous_chat() {
    let mut rt = design_runtime("", (800., 620.));
    let id = "checkout-example";
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    fill(
        &mut rt,
        "remote-draft-checkout-example",
        "Keep my old draft",
    );
    show_launcher(&mut rt);
    click(&mut rt, "launch-pi-checkout-example");
    let l = live_mut(&mut rt.state);
    assert!(l.managed_thread());
    let checkout = &l.app.remote.saved.checkouts[id];
    assert_eq!(checkout.thread.provider, VmProvider::Pi);
    assert!(checkout.thread.conversation().is_none());
    assert_eq!(checkout.other_threads[0].draft, "Keep my old draft");
    assert!(l.app.commands().iter().all(|(_, c)| !matches!(
        c,
        Command::Start(..) | Command::Send(..) | Command::Remote(Operation::Prompt(..))
    )));
}

#[test]
fn new_session_shortcuts_use_codex_on_the_vm_even_with_opencode_selected_for_local_sessions() {
    let mut rt = design_runtime("", (800., 620.));
    let id = "checkout-example";
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    fill(&mut rt, "remote-draft-checkout-example", "Park this draft");
    let shortcut = |rt: &mut Runtime<Workspace>, shift| {
        key(
            rt,
            Key::Command('n'),
            Mods {
                cmd: true,
                shift,
                ..Default::default()
            },
        );
        advance(rt, 0.2);
    };
    shortcut(&mut rt, true);
    fill(&mut rt, "launch-search", "no-such-machine");
    assert!(rt.find("launch-vm-checkout-example").is_none());
    fill(&mut rt, "launch-search", "feat/remote-checkout");
    click(&mut rt, "launch-provider-opencode");
    click(&mut rt, "launch-vm-checkout-example");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    let first = l.app.selected.unwrap();
    assert_eq!(
        l.app.sessions[first].scope.project,
        "boat://checkout/checkout-example"
    );
    assert_eq!(l.app.sessions[first].scope.provider, Provider::Codex);
    let c = &l.app.remote.saved.checkouts[id];
    assert_eq!(
        (c.thread.provider, c.thread.draft.as_str()),
        (VmProvider::OpenCode, "Park this draft")
    );
    fill(&mut rt, &format!("live-draft-{first}"), "Second draft");
    let before = live(&rt.state).app.sessions.len();
    shortcut(&mut rt, false);
    let app = &mut live_mut(&mut rt.state).app;
    let second = app.selected.unwrap();
    assert_ne!(second, first);
    assert!(app.sessions[second].draft.is_empty());
    assert_eq!(app.sessions.len(), before + 1);
    assert_eq!(app.sessions[second].scope, app.sessions[first].scope);
    assert_eq!(app.sessions[second].scope.provider, Provider::Codex);
    assert_eq!(app.sessions[first].draft, "Second draft");
    assert!(
        app.commands()
            .iter()
            .all(|(_, op)| !matches!(op, Command::Remote(_)))
    );
}

#[test]
fn a_vm_launch_from_home_is_an_explicit_handoff_of_the_chosen_worktree() {
    let mut rt = design_runtime("sidebar-worktrees", (800., 620.));
    let id = "checkout-example";
    let tree = "/projects/caelum-native";
    rt.update(|s, _| crate::remote::scene(s, "native-connected"));
    advance(&mut rt, 0.2);
    click(&mut rt, "nav-home");
    show_launcher(&mut rt);
    fill(&mut rt, "launch-search", tree);
    click(&mut rt, &crate::code_view::source_key(tree, "launch"));
    assert_eq!(
        live(&rt.state).app.home.draft.project.as_deref(),
        Some(tree)
    );
    let sessions = live(&rt.state).app.sessions.len();
    show_launcher(&mut rt);
    fill(&mut rt, "launch-search", "feat/remote-checkout");
    let row = element(&rt, "launch-vm-checkout-example");
    assert!(
        row.label
            .as_deref()
            .is_some_and(|label| label.contains("Continue draft on VM")),
        "Home VM row must name the handoff: {row:?}"
    );
    click(&mut rt, "launch-vm-checkout-example");
    assert_eq!(
        live(&rt.state).panels.overlay(),
        Some(Screen::VmSetup),
        "Home VM is an explicit handoff, not a silent new thread"
    );
    if live(&rt.state).app.vm_handoff().is_none() {
        click(&mut rt, "vm-home-draft");
        advance(&mut rt, 0.2);
    }
    let l = live(&rt.state);
    let handoff = l.app.vm_handoff().expect("Home draft handoff");
    assert_eq!(handoff.project, tree);
    assert_eq!(l.app.selected, None);
    assert_eq!(l.app.sessions.len(), sessions);
    assert_eq!(l.app.home.draft.project.as_deref(), Some(tree));
    assert_eq!(
        l.app.remote.saved.checkouts[id].thread.conversation(),
        Some("thread-example")
    );
    let commands = live_mut(&mut rt.state).app.commands();
    assert!(commands.iter().all(|(_, c)| !matches!(
        c,
        Command::Start(..) | Command::Send(..) | Command::Remote(Operation::Prompt(..))
    )));
}

#[test]
fn a_fresh_vm_session_parks_the_draft_and_only_starts_on_send() {
    let mut rt = design_runtime("", (800., 620.));
    let id = "checkout-example";
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    fill(&mut rt, "remote-draft-checkout-example", "Keep my draft");
    click(&mut rt, "vm-threads");
    click(&mut rt, "new-vm-session");
    let app = &mut live_mut(&mut rt.state).app;
    let c = &app.remote.saved.checkouts[id];
    let fresh = c.thread.editor_key(id).to_owned();
    assert_ne!(fresh, id);
    assert!(
        c.thread.conversation().is_none() && c.thread.lines.is_empty() && c.thread.draft.is_empty()
    );
    assert_eq!(c.other_threads[0].draft, "Keep my draft");
    assert!(
        app.commands()
            .iter()
            .all(|(_, op)| !matches!(op, Command::Remote(_)))
    );

    // Starting again on an untouched draft reuses the fresh editor.
    click(&mut rt, "vm-threads");
    click(&mut rt, "new-vm-session");
    let field = format!("remote-draft-{fresh}");
    fill(&mut rt, &field, "Independent task");
    click(&mut rt, "vm-model-trigger");
    click(&mut rt, "model-tab-codex");
    click(&mut rt, "vm-model-default");
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, c)| matches!(c, Command::Remote(Operation::Models)))
    );
    click(&mut rt, "vm-threads");
    click(&mut rt, "vm-thread-checkout-example");
    let c = &live(&rt.state).app.remote.saved.checkouts[id];
    assert_eq!(c.thread.conversation(), Some("thread-example"));
    assert_eq!(c.thread.draft, "Keep my draft");
    assert_eq!(c.thread.provider, VmProvider::OpenCode);
    assert_eq!(c.other_threads[0].provider, VmProvider::Codex);
    assert_eq!(c.other_threads.len(), 1);
    click(&mut rt, "vm-threads");
    click(&mut rt, &format!("vm-thread-{fresh}"));
    click(&mut rt, "remote-send");
    let app = &mut live_mut(&mut rt.state).app;
    let commands = app.commands();
    assert!(
        matches!(commands.as_slice(), [(_, Command::Remote(Operation::Prompt(t, p)))] if t.machine.id == "vm-example" && p.provider == VmProvider::Codex && p.conversation.is_none() && p.model.is_none() && p.text == "Independent task")
    );
    assert!(!app.new_vm_session(id, VmProvider::Codex));
    assert!(!app.switch_vm_thread(id, id));
}

#[test]
fn composer_tracks_the_exact_run_through_queue_tool_stream_stop_and_completion() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-working"));
    advance(&mut rt, 0.2);
    let id = "checkout-example";
    let status = |rt: &Runtime<Workspace>| element(rt, "remote-turn-status").label.unwrap();
    assert_eq!(status(&rt), "Running cargo…");
    let target = element(&rt, "composer-target");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.path.starts_with(&target.path)
                && e.text.as_deref() == Some("VM · dev-01")
                && !e.text_cut)
    );
    let tab = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref().is_some_and(|key| key.starts_with("t-vm-")))
        .unwrap();
    rt.pointer_move(tab.rect[0] + 40., tab.rect[1] + 14.);
    advance(&mut rt, 1.);
    let preview = tabs::preview_text(&rt);
    for field in [
        "caelum",
        "dev-01",
        "feat/remote-checkout",
        "OpenCode",
        "Running cargo…",
    ] {
        assert!(preview.contains(field), "{field}: {preview}");
    }
    rt.pointer_move(0., 0.);
    assert!(
        element(&rt, "composer-target")
            .help
            .as_deref()
            .unwrap()
            .contains("dev-01")
    );
    for (phase, lines, expected) in [
        (RunStatus::Queued, vec![], "Queued on Boat…"),
        (
            RunStatus::Running,
            vec![Line {
                partial: true,
                ..Line::new(Speaker::OpenCode, "Here is the response")
            }],
            "Responding…",
        ),
    ] {
        rt.update(|s, _| {
            let l = live_mut(s);
            l.app.follow_remote(id);
            let (r, _) = l
                .app
                .commands()
                .into_iter()
                .find(|(_, op)| matches!(op, Command::Remote(Operation::Follow(..))))
                .unwrap();
            l.apply(Event::Completed(
                r,
                Ok(Reply::Remote(Outcome::Page(Page {
                    cursor: Some("next".into()),
                    lines,
                    more: false,
                    model: None,
                    status: phase,
                }))),
            ));
        });
        advance(&mut rt, 0.1);
        assert_eq!(status(&rt), expected);
    }
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.follow_remote(id);
        let (r, _) = l.app.commands().pop().unwrap();
        l.apply(Event::Completed(r, Err("Connection lost".into())));
    });
    advance(&mut rt, 0.1);
    assert_eq!(status(&rt), "Live updates paused");
    click(&mut rt, "remote-reconnect");
    rt.update(|s, _| {
        let l = live_mut(s);
        let commands = l.app.commands();
        let [(r, Command::Remote(Operation::Follow(_, run, cursor)))] = commands.as_slice() else {
            panic!("{commands:?}")
        };
        assert_eq!(
            (run.prompt.as_str(), cursor.as_deref()),
            ("prompt-example", Some("next"))
        );
        l.apply(Event::Completed(
            *r,
            Ok(Reply::Remote(Outcome::Page(Page {
                lines: vec![],
                cursor: cursor.clone(),
                more: false,
                model: None,
                status: RunStatus::Running,
            }))),
        ));
    });
    click(&mut rt, "remote-draft-checkout-example");
    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(status(&rt), "Stopping turn…");
    rt.update(|s, _| {
        let l = live_mut(s);
        let (r, Command::Remote(Operation::Interrupt(_, run))) = l.app.commands().pop().unwrap()
        else {
            panic!()
        };
        assert_eq!(run.conversation, "thread-example");
        l.apply(Event::Completed(r, Ok(Reply::Remote(Outcome::Interrupted))));
    });
    advance(&mut rt, 0.1);
    assert!(!element(&rt, "remote-stop").focusable && status(&rt) == "Stopping turn…");
    rt.update(|s, _| {
        let l = live_mut(s);
        let (r, _) = l.app.commands().pop().unwrap();
        l.apply(Event::Completed(
            r,
            Ok(Reply::Remote(Outcome::Page(Page {
                lines: vec![],
                cursor: None,
                more: false,
                model: None,
                status: RunStatus::Ended(TurnEnd::Interrupted),
            }))),
        ));
    });
    advance(&mut rt, 0.2);
    assert_eq!(status(&rt), "Ready");
    assert!(rt.find("remote-stop").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Turn stopped"))
    );
    assert!(
        live(&rt.state).app.remote.saved.checkouts[id]
            .thread
            .lines
            .iter()
            .all(|l| !l.partial && l.speaker != Speaker::Tool(ToolState::Running))
    );
    assert!(live_mut(&mut rt.state).app.send_remote(id, "Continue"));
}

#[test]
fn launcher_removes_a_ready_vm_from_its_project() {
    let mut rt = design_runtime("", (1024., 800.));
    let id = "checkout-example";
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    show_launcher(&mut rt);
    let row = format!("launch-vm-{id}");
    reveal(&mut rt, &row);
    secondary(&mut rt, &row);
    let label = ["Delete VM on Boat…", "Remove from project…"]
        .into_iter()
        .find(|label| {
            rt.elements()
                .iter()
                .any(|e| e.role == "menuitem" && e.label.as_deref() == Some(label))
        })
        .expect("VM removal action");
    choose_context(&mut rt, label);
    let target = live(&rt.state).app.remote.saved.checkouts[id]
        .machine()
        .map(|machine| machine.key.clone());
    click(&mut rt, "confirm-remove-vm");
    assert!(live(&rt.state).app.remote.saved.checkouts.contains_key(id));
    let request =
        live_mut(&mut rt.state)
            .app
            .commands()
            .into_iter()
            .find_map(|(request, command)| match command {
                Command::Remote(Operation::Delete(_)) => Some(request),
                _ => None,
            });
    if let (Some(request), Some(target)) = (request, target) {
        rt.update(|s, _| {
            live_mut(s).apply(Event::Completed(
                request,
                Ok(Reply::Remote(Outcome::Deleted(target))),
            ))
        });
        advance(&mut rt, 0.2);
    }
    assert!(!live(&rt.state).app.remote.saved.checkouts.contains_key(id));
}

#[test]
fn denied_boat_deletion_keeps_the_draft_and_background_success_stays_on_home() {
    let mut rt = design_runtime("", (800., 620.));
    let id = "checkout-example";
    rt.update(|s, _| crate::remote::scene(s, "remote-working"));
    advance(&mut rt, 0.2);
    fill(&mut rt, "remote-draft-checkout-example", "Unsent VM work");
    rt.update(|s, _| crate::remote::request_removal(s, id));
    advance(&mut rt, 0.2);
    click(&mut rt, "confirm-remove-vm");
    let request = |rt: &mut Runtime<Workspace>| {
        live_mut(&mut rt.state)
            .app
            .commands()
            .into_iter()
            .find_map(|(r, c)| match c {
                Command::Remote(Operation::Delete(key)) => Some((r, key)),
                _ => None,
            })
            .unwrap()
    };
    let (r, target) = request(&mut rt);
    assert!(!element(&rt, "confirm-remove-vm").focusable);
    rt.update(|s, _| live_mut(s).apply(Event::Completed(r, Err("Boat refused deletion".into()))));
    advance(&mut rt, 0.2);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Boat refused deletion") && e.visible[3] > 0.)
    );
    assert_eq!(
        live(&rt.state).app.remote.saved.checkouts[id].thread.draft,
        "Unsent VM work"
    );
    click(&mut rt, "confirm-remove-vm");
    let (r, retry) = request(&mut rt);
    assert_eq!(retry, target);
    click(&mut rt, "cancel-remove-vm");
    click(&mut rt, "nav-home");
    rt.update(|s, _| {
        live_mut(s).apply(Event::Completed(
            r,
            Ok(Reply::Remote(Outcome::Deleted(target))),
        ))
    });
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).panels.screen, Screen::Home);
    assert!(!live(&rt.state).app.remote.saved.checkouts.contains_key(id));
}

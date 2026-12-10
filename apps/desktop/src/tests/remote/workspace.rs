use super::*;
use crate::{
    live::{live, live_mut},
    panels::Screen,
};
use caelum_core::remote::{Job, Line, Page, RunStatus, Speaker, ToolState, TurnEnd};

#[test]
fn sessions_sidebar_shows_and_selects_a_new_vm_draft_before_send() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    let id = "checkout-example";
    let original = format!("vm-session-{id}/{id}");
    let count = |rt: &Runtime<Workspace>| -> usize {
        rt.elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.path.contains("sessions-heading")
                    && e.key.as_deref() == Some("count")
            })
            .unwrap()
            .text
            .unwrap()
            .parse()
            .unwrap()
    };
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
    fill(
        &mut rt,
        &format!("remote-draft-{id}"),
        "Keep the earlier draft",
    );
    fill(&mut rt, "session-search", "No such session");
    click(&mut rt, "toggle-archived");
    click(&mut rt, "new-session");

    let c = &live(&rt.state).app.remote.saved.checkouts[id];
    assert_eq!(c.thread.conversation(), Some("thread-example"));
    let editor = live(&rt.state).app.selected.unwrap();
    let fresh = format!("live-session-{editor}");
    assert_eq!(count(&rt), before + 1);
    let new_row = element(&rt, &fresh);
    assert_eq!(new_row.label.as_deref(), Some("New session"));
    assert!(new_row.item_selected && new_row.visible[3] > 0.);
    assert!(!element(&rt, &original).item_selected);

    click(&mut rt, "new-session");
    assert_eq!(count(&rt), before + 1);
    assert!(element(&rt, &fresh).item_selected);
    fill(&mut rt, &format!("live-draft-{editor}"), "A separate task");
    assert_eq!(
        live(&rt.state).app.sessions[editor].draft,
        "A separate task"
    );
    reveal(&mut rt, &original);
    click(&mut rt, &original);
    let c = &live(&rt.state).app.remote.saved.checkouts[id];
    assert_eq!(c.thread.draft, "Keep the earlier draft");
    assert_eq!(c.thread.conversation(), Some("thread-example"));
    assert!(element(&rt, &original).item_selected);
    assert!(!element(&rt, &fresh).item_selected);

    key(&mut rt, Key::Up, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, &fresh).item_selected);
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
    click(&mut rt, "nav-worktrees");
    click(&mut rt, "launch-pi-checkout-example");
    let l = live_mut(&mut rt.state);
    assert_eq!(l.panels.screen, Screen::Remote);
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
    shortcut(&mut rt, false);
    let app = &mut live_mut(&mut rt.state).app;
    let second = app.selected.unwrap();
    assert_ne!(second, first);
    assert_eq!(app.sessions[second].scope, app.sessions[first].scope);
    assert!(app.sessions[second].remote_id.is_none() && app.sessions[second].draft.is_empty());
    assert_eq!(app.sessions[first].draft, "Second draft");
    assert!(
        app.commands()
            .iter()
            .all(|(_, op)| !matches!(op, Command::Remote(_)))
    );
}

#[test]
fn a_vm_launch_from_home_checks_its_chosen_worktree_and_keeps_the_boat_chat_parked_on_mismatch() {
    let mut rt = design_runtime("sidebar-worktrees", (800., 620.));
    let id = "checkout-example";
    let tree = "/projects/caelum-native";
    rt.update(|s, _| crate::remote::scene(s, "native-connected"));
    advance(&mut rt, 0.2);
    click(&mut rt, "nav-home");
    click(&mut rt, "nav-worktrees");
    fill(&mut rt, "launch-search", tree);
    click(&mut rt, &crate::code_view::source_key(tree, "launch"));
    assert_eq!(
        live(&rt.state).app.home.draft.project.as_deref(),
        Some(tree)
    );
    click(&mut rt, "nav-worktrees");
    fill(&mut rt, "launch-search", "feat/remote-checkout");
    click(&mut rt, "launch-vm-checkout-example");
    assert!(rt.find("remote-setup-composer").is_some());
    let commands = live_mut(&mut rt.state).app.commands();
    let check = commands.iter().find_map(|(r,c)| matches!(c, Command::Remote(Operation::MatchCheckout(p,t,None)) if p == tree && t.machine.id == "vm-example").then_some(*r)).unwrap();
    rt.update(|s, _| {
        live_mut(s).apply(Event::Completed(
            check,
            Err("The VM is on a different branch.".into()),
        ))
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("refresh-remote-checkout").is_some());
    assert!(rt.find("vm-provider-trigger").is_none());
    assert!(rt.find("remote-draft-checkout-example").is_none());
    let l = live_mut(&mut rt.state);
    assert!(l.app.selected.is_none());
    assert_eq!(
        l.app.remote.saved.checkouts[id].thread.conversation(),
        Some("thread-example")
    );
    assert!(l.app.commands().iter().all(|(_, c)| !matches!(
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
}

#[test]
fn expanding_remote_vms_reveals_cached_rows_at_full_opacity_on_the_first_frame() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-stopped"));
    advance(&mut rt, 0.2);
    let path = live(&rt.state).app.remote.saved.checkouts["checkout-example"]
        .source
        .project
        .clone();
    let toggle = crate::code_view::source_key(&path, "remote-toggle");
    rt.update(|s, tx| {
        s.live
            .as_mut()
            .unwrap()
            .app
            .remote
            .saved
            .expanded
            .insert(path.clone(), false);
        tx.instant();
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("remote-checkout-checkout-example").is_none());

    let (x, y) = rt.find(&toggle).expect("remote VMs toggle");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);

    let row = element(&rt, "remote-checkout-checkout-example");
    assert!(
        row.opacity >= 0.99,
        "cached remote row mounted at {} opacity",
        row.opacity
    );
    let label = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting && e.path.starts_with(&row.path) && e.text.as_deref() == Some("dev-01")
        })
        .expect("remote row label");
    assert!(
        label.opacity >= 0.99,
        "remote label presented at {} opacity",
        label.opacity
    );
}

#[test]
fn project_vm_group_owns_its_worktree_rows_and_removal_preserves_other_checkouts() {
    let mut rt = design_runtime("", (1024., 800.));
    let id = "checkout-example";
    rt.update(|s, _| {
        crate::remote::scene(s, "remote-setup-failed");
        let l = live_mut(s);
        let mut other = l.app.remote.saved.checkouts[id].clone();
        let root = other.source.project.clone();
        other.source.project = "/synthetic/worktrees/topic".into();
        l.app
            .project_roots
            .insert(other.source.project.clone(), root);
        l.app.remote.saved.checkouts.insert("parked".into(), other);
        l.app
            .remote
            .jobs
            .insert("parked".into(), Job::Failed("Old error".into()));
    });
    advance(&mut rt, 0.2);
    let path = live(&rt.state).app.remote.saved.checkouts[id]
        .source
        .project
        .clone();
    let toggle = crate::code_view::source_key(&path, "remote-toggle");
    assert!(
        element(&rt, "remote-checkout-parked")
            .help
            .unwrap()
            .contains("Setup needs attention")
    );
    click(&mut rt, &toggle);
    assert!(rt.find("remote-checkout-parked").is_none());
    click(&mut rt, &toggle);
    reveal(&mut rt, "remote-checkout-parked");
    let (x, y) = rt.find("remote-checkout-parked").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.1);
    click(&mut rt, "remove-remote-parked");
    assert_eq!(
        live(&rt.state).panels.overlay(),
        Some(Screen::RemoveVm),
        "{:?}",
        element(&rt, "remove-remote-parked")
    );
    click(&mut rt, "cancel-remove-vm");
    assert!(rt.find("remote-checkout-parked").is_some());
    secondary(&mut rt, "remote-checkout-parked");
    assert!(
        rt.elements()
            .iter()
            .all(|e| e.text.as_deref() != Some("Manage VM and Boat conversations…"))
    );
    choose_context(&mut rt, "Remove from project…");
    click(&mut rt, "confirm-remove-vm");
    assert!(rt.find("remote-checkout-parked").is_none());
    assert_eq!(
        live(&rt.state).app.remote.saved.selected.as_deref(),
        Some(id)
    );
    click(&mut rt, "remove-failed-checkout");
    click(&mut rt, "confirm-remove-vm");
    assert!(rt.find(&toggle).is_none());
    assert_eq!(live(&rt.state).panels.screen, Screen::Home);
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, op)| !matches!(
                op,
                Command::Remote(Operation::Power(..) | Operation::Create(..))
            ))
    );
}

#[test]
fn denied_boat_deletion_keeps_the_draft_and_background_success_stays_on_home() {
    let mut rt = design_runtime("", (800., 620.));
    let id = "checkout-example";
    rt.update(|s, _| crate::remote::scene(s, "remote-working"));
    advance(&mut rt, 0.2);
    fill(&mut rt, "remote-draft-checkout-example", "Unsent VM work");
    click(&mut rt, "remove-remote-checkout-example");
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

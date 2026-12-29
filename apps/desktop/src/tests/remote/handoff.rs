use super::*;
use crate::{
    live::{live, live_mut},
    panels::Screen,
};
use caelum_core::remote::{Chat, Host, Machine, MachineId, Message};

fn machine() -> Machine {
    Machine {
        key: MachineId {
            host: Host::Boat,
            account: "example".into(),
            id: "vm-fixture".into(),
        },
        name: "test-vm".into(),
        state: "idle".into(),
        auto_stop_unix: None,
    }
}

fn inventory() -> Inventory {
    Inventory {
        account_label: None,
        account: "example".into(),
        machines: vec![machine()],
    }
}

fn prepared_vm(branch: &str) -> Outcome {
    Outcome::Prepared {
        machine: machine(),
        branch: branch.into(),
        root: "/workspace/checkout".into(),
    }
}

fn prepare(rt: &mut Runtime<Workspace>, expected_project: &str, read_chat: bool) {
    rt.update(|s, _| {
        let l = live_mut(s);
        let mut did_read = false;
        let mut discovered = false;
        for (request, cmd) in l.app.commands() {
            let reply = match cmd {
                Command::HandoffChat(key) => {
                    assert_eq!(
                        (key.scope.project.as_str(), key.id.as_str()),
                        (expected_project, "session-a")
                    );
                    did_read = true;
                    Reply::HandoffChat(Chat {
                        messages: vec![
                            Message::User("Prior question".into()),
                            Message::Assistant("Prior answer".into()),
                        ],
                        clipped: false,
                    })
                }
                Command::Remote(Operation::DiscoverHandoff(project)) => {
                    assert_eq!(project, expected_project);
                    discovered = true;
                    Reply::Remote(Outcome::Source(Source {
                        publish: None,
                        published_tip: Some("b".repeat(40)),
                        project,
                        account: "example".into(),
                        repository: "example/repo".into(),
                        base: "feature/session".into(),
                        environment: None,
                    }))
                }
                Command::Remote(Operation::Inventory) => {
                    Reply::Remote(Outcome::Inventory(inventory()))
                }
                Command::Remote(Operation::Create(..) | Operation::Prompt(..)) => {
                    panic!("unexpected VM or prompt")
                }
                _ => continue,
            };
            l.apply(Event::Completed(request, Ok(reply)));
        }
        assert!(discovered);
        assert_eq!(did_read, read_chat);
    });
    advance(rt, 0.2);
}

fn confirm(rt: &mut Runtime<Workspace>) {
    rt.update(|s, _| {
        let l = live_mut(s);
        let Some(caelum_core::remote::Picker::Ready(source)) = l.app.remote.picker.clone() else {
            panic!()
        };
        let cmds = l.app.commands();
        let [(req, Command::Remote(Operation::DiscoverHandoff(path)))] = cmds.as_slice() else {
            panic!("{cmds:?}")
        };
        assert_eq!(path, &source.project);
        l.apply(Event::Completed(
            *req,
            Ok(Reply::Remote(Outcome::Source(source))),
        ));
    });
    advance(rt, 0.2);
}

fn handoff(rt: &mut Runtime<Workspace>) {
    click(rt, "composer-target");
    click(rt, "continue-on-vm");
}

#[test]
fn new_draft_round_trips_through_a_prepared_vm_in_the_same_editor() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| live_mut(s).app.remote.inventory = Some(inventory()));
    click(&mut rt, "thread-tabs-new");
    let index = live(&rt.state).app.selected.unwrap();
    let count = live(&rt.state).app.sessions.len();
    let field = format!("live-draft-{index}");
    fill(&mut rt, &field, "Still writing");
    handoff(&mut rt);
    prepare(&mut rt, "/project", false);
    click(&mut rt, "attach-vm-vm-fixture");
    confirm(&mut rt);
    rt.update(|s, _| {
        let l = live_mut(s);
        let cmds = l.app.commands();
        let [(req, Command::Remote(Operation::Prepare(_, _, None)))] = cmds.as_slice() else {
            panic!("{cmds:?}")
        };
        l.apply(Event::Completed(
            *req,
            Ok(Reply::Remote(prepared_vm("feat/existing"))),
        ));
    });
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(index));
    assert!(
        l.app
            .native_checkout(&l.app.sessions[index].scope.project)
            .is_some()
    );
    assert!(l.app.sessions[index].composer_draft());
    click(&mut rt, "composer-target");
    click(&mut rt, "target-local");
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(index));
    assert_eq!(l.app.sessions.len(), count);
    assert_eq!(l.app.sessions[index].scope.project, "/project");
    assert_eq!(l.drafts[index].text, "Still writing");
}

#[test]
fn composer_handoff_can_be_cancelled_then_continued_on_a_vm_without_sending() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[0].remote_id = Some("session-a".into());
        l.app.remote.inventory = Some(inventory());
    });
    fill(&mut rt, "live-draft-0", "Edit this on the VM");
    let button = element(&rt, "composer-target");
    assert_eq!(button.label.as_deref(), Some("Execution target"));
    assert!(button.visible[3] >= 28. && button.path.contains("composer-controls"));
    handoff(&mut rt);
    click(&mut rt, "workspace-back");
    assert!(live(&rt.state).panels.overlay().is_none());
    assert!(live(&rt.state).app.vm_handoff().is_none());
    assert!(element(&rt, "live-draft-0").focused);
    handoff(&mut rt);
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::VmSetup));
    assert!(live(&rt.state).panels.modal().is_none());
    let old = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::HandoffChat(_)))
        .unwrap()
        .0;
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(live(&rt.state).app.vm_handoff().is_none());
    handoff(&mut rt);
    rt.update(|s, _| live_mut(s).apply(Event::Completed(old, Err("Old read failed".into()))));
    prepare(&mut rt, "/project", true);
    let attach = element(&rt, "attach-vm-vm-fixture");
    assert!(attach.visible[3] >= attach.rect[3] - 1., "{attach:?}");
    click(&mut rt, "attach-vm-vm-fixture");
    confirm(&mut rt);
    rt.update(|s, _| {
        let l = live_mut(s);
        assert!(l.managed_thread());
        let cmds = l.app.commands();
        let [(req, Command::Remote(Operation::Prepare(_, _, None)))] = cmds.as_slice() else {
            panic!("{cmds:?}")
        };
        l.apply(Event::Completed(
            *req,
            Ok(Reply::Remote(prepared_vm("feat/existing"))),
        ));
    });
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    let i = l.app.selected.unwrap();
    let id = caelum_core::remote::native::checkout_id(&l.app.sessions[i].scope.project)
        .unwrap()
        .to_owned();
    let checkout = &l.app.remote.saved.checkouts[&id];
    assert!(checkout.other_threads.is_empty());
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.sessions[i].draft, "Edit this on the VM");
    assert_eq!(l.drafts[0].text, l.drafts[i].text);
    let handoff_row = format!("live-session-{i}");
    assert!(element(&rt, &handoff_row).item_selected);
    assert!(!element(&rt, "live-session-0").item_selected);
    assert!(rt.find(&format!("live-draft-{i}")).is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("Prior answer"))
    );
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, c)| !matches!(c, Command::Remote(Operation::Prompt(..))))
    );
    reveal(&mut rt, "live-session-0");
    click(&mut rt, "live-session-0");
    rt.update(|s, _| live_mut(s).app.sessions[0].disconnected = true);
    handoff(&mut rt);
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::VmStats));
    assert_eq!(
        element(&rt, "workspace-route").label.as_deref(),
        Some("Machine stats")
    );
    let l = live_mut(&mut rt.state);
    assert_eq!(l.app.selected, Some(0));
    assert!(l.app.remote.saved.selected.is_none());
    let cmds = l.app.commands();
    assert!(
        cmds.iter().any(
            |(_, c)| matches!(c, Command::Remote(Operation::Stats(m)) if m.id == "vm-fixture")
        )
    );
    assert!(!cmds.iter().any(|(_, c)| matches!(
        c,
        Command::Remote(Operation::DiscoverHandoff(_) | Operation::Create(..))
    )));
    click(&mut rt, "open-linked-vm");
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    assert_eq!(live(&rt.state).app.selected, Some(i));
    assert_eq!(live(&rt.state).drafts[0].text, "Edit this on the VM");
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, c)| !matches!(
                c,
                Command::Start(..) | Command::Send(..) | Command::Remote(Operation::Prompt(..))
            ))
    );
    advance(&mut rt, 0.2);
    rt.update(|s, _| crate::remote::request_removal(s, &id));
    advance(&mut rt, 0.2);
    click(&mut rt, "confirm-remove-vm");
    rt.update(|s, _| {
        let l = live_mut(s);
        let (r, Command::Remote(Operation::Delete(key))) = l.app.commands().pop().unwrap() else {
            panic!()
        };
        assert_eq!(key, machine().key);
        assert!(l.app.remote.saved.checkouts.contains_key(&id));
        l.apply(Event::Completed(
            r,
            Ok(Reply::Remote(Outcome::Deleted(key))),
        ));
    });
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.drafts[0].text, "Edit this on the VM");
    assert!(l.app.linked_vm(0).is_none());
    assert!(rt.find("composer-target").is_some());
}

#[test]
fn vm_setup_occupies_the_composer_until_the_prepared_checkout_restores_the_draft() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[0].remote_id = Some("session-a".into());
        l.app.remote.inventory = Some(inventory());
    });
    fill(&mut rt, "live-draft-0", "Keep this draft");
    let dock = element(&rt, "message-composer").rect;
    let same_dock = |rect: [f32; 4]| {
        for (a, b) in [(rect[0], dock[0]), (rect[2], dock[2])] {
            assert!((a - b).abs() < 1., "dock {rect:?} vs {dock:?}");
        }
        assert!(rect[1] + rect[3] <= 620. && rect[1] + rect[3] >= dock[1] + dock[3] - 5.);
    };
    handoff(&mut rt);
    prepare(&mut rt, "/project", true);
    click(&mut rt, "handoff-new-vm");
    super::picker::assert_footer_fits(&rt, "workspace-route");
    reveal(&mut rt, "create-remote");
    click(&mut rt, "create-remote");
    confirm(&mut rt);
    let l = live(&rt.state);
    let id = l.app.remote.saved.selected.as_ref().unwrap();
    let owner = l.app.remote.saved.checkouts[id]
        .thread
        .editor_key(id)
        .to_owned();
    let editor = format!("remote-draft-{owner}");
    let transcript = format!("remote-transcript-{owner}");
    same_dock(element(&rt, "remote-setup-composer").rect);
    assert_eq!(
        element(&rt, "remote-setup-status").label.as_deref(),
        Some("Creating VM…")
    );
    assert!(rt.find(&editor).is_none() && rt.find("remote-send").is_none());
    assert!(rt.elements().iter().any(|e| e.path.contains(&transcript)
        && e.text.as_deref() == Some("Prior answer")
        && e.visible[3] > 0.));

    rt.update(|s, _| {
        let l = live_mut(s);
        let commands = l.app.commands();
        let [(req, Command::Remote(Operation::Create(..)))] = commands.as_slice() else {
            panic!("{commands:?}")
        };
        l.apply(Event::Completed(
            *req,
            Ok(Reply::Remote(Outcome::Machine(machine()))),
        ));
    });
    advance(&mut rt, 0.1);
    assert_eq!(
        element(&rt, "remote-setup-status").label.as_deref(),
        Some("Preparing checkout…")
    );
    assert!(rt.find(&editor).is_none());
    rt.update(|s, _| {
        let l = live_mut(s);
        let commands = l.app.commands();
        let [(req, Command::Remote(Operation::Prepare(..)))] = commands.as_slice() else {
            panic!("{commands:?}")
        };
        l.apply(Event::Completed(
            *req,
            Ok(Reply::Remote(prepared_vm("feature/session"))),
        ));
    });
    advance(&mut rt, 0.5);
    same_dock(element(&rt, "message-composer").rect);
    assert!(rt.find("remote-setup-composer").is_none());
    let i = live(&rt.state).app.selected.unwrap();
    let input = element(&rt, &format!("live-draft-{i}"));
    assert!(input.focused);
    assert_eq!(input.text.as_deref(), Some("Keep this draft"));
    assert!(rt.find(&format!("live-transcript-{i}")).is_some() && rt.find("send").is_some());
    assert_eq!(live(&rt.state).drafts[0].text, "Keep this draft");
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, c)| !matches!(c, Command::Remote(Operation::Prompt(..))))
    );
}

#[test]
fn general_drafts_and_sessions_show_the_local_target_without_a_checkout() {
    let mut rt = live_runtime();
    click(&mut rt, "nav-home");
    click(&mut rt, "composer-target");
    assert_eq!(
        element(&rt, "target-local").description.as_deref(),
        Some("No project")
    );
    assert!(!element(&rt, "continue-on-vm").focusable);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    fill(&mut rt, "home-draft", "General question");
    click(&mut rt, "home-send");
    let app = &live(&rt.state).app;
    assert!(app.sessions[app.selected.unwrap()].unbound);
    click(&mut rt, "composer-target");
    assert_eq!(
        element(&rt, "target-local").description.as_deref(),
        Some("No project")
    );
}

#[test]
fn an_opening_or_unavailable_home_project_disables_remote_handoff() {
    let mut rt = live_runtime();
    click(&mut rt, "nav-home");
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.home_select_project("/project".into());
        app.home_open_project("/other".into());
    });
    click(&mut rt, "composer-target");
    assert!(!element(&rt, "continue-on-vm").focusable);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    rt.update(|s, _| live_mut(s).app.home_select_project("/missing".into()));
    click(&mut rt, "composer-target");
    assert!(!element(&rt, "continue-on-vm").focusable);
}

#[test]
fn a_home_handoff_source_picker_never_shows_project_sessions_for_general() {
    use caelum_core::application::SessionScope;

    for scope in [SessionScope::CurrentProject, SessionScope::AllProjects] {
        let mut rt = live_runtime();
        click(&mut rt, "nav-home");
        rt.update(|s, _| {
            let app = &mut live_mut(s).app;
            app.preferences.session_scope = scope;
            app.sessions[0].remote_id = Some("session-a".into());
            app.home_select_project("/project".into());
        });
        handoff(&mut rt);
        assert!(rt.find("vm-session-0").is_some());
        rt.update(|s, _| live_mut(s).app.home_select_general());
        advance(&mut rt, 0.2);
        assert_eq!(
            live(&rt.state).app.active_project.as_deref(),
            Some("/project")
        );
        assert!(live(&rt.state).panels.overlay().is_none());
        assert!(rt.find("vm-home-draft").is_none());
        assert!(rt.find("vm-session-0").is_none());
    }
}

#[test]
fn home_handoff_uses_the_selected_drafts_project_after_connecting_and_creates_only_on_confirm() {
    let mut rt = live_runtime();
    click(&mut rt, "nav-home");
    rt.update(|s, _| {
        let l = live_mut(s);
        // A fresh launch can restore a background selection while Home stays open.
        l.app.select(1);
        l.app.projects.push(caelum_protocol::ProjectInfo {
            name: "Other".into(),
            path: "/other".into(),
        });
    });
    show_launcher(&mut rt);
    click(&mut rt, &crate::code_view::source_key("/other", "launch"));
    assert_eq!(
        live(&rt.state).app.active_project.as_deref(),
        Some("/project")
    );
    assert_eq!(
        live(&rt.state).app.home.draft.project.as_deref(),
        Some("/other")
    );
    fill(&mut rt, "home-draft", "My Home idea");
    handoff(&mut rt);
    click(&mut rt, "vm-home-draft");
    rt.update(|s, _| {
        let l = live_mut(s);
        let req = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Remote(Operation::Inventory)))
            .unwrap()
            .0;
        l.apply(Event::Completed(req, Err("No saved account".into())));
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "boat-api-key", "fixture");
    click(&mut rt, "connect-boat");
    rt.update(|s, _| {
        let l = live_mut(s);
        let req = l
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Remote(Operation::Connect(_))))
            .unwrap()
            .0;
        l.apply(Event::Completed(
            req,
            Ok(Reply::Remote(Outcome::Inventory(inventory()))),
        ));
    });
    prepare(&mut rt, "/other", false);
    assert!(live(&rt.state).app.remote.saved.checkouts.is_empty());
    click(&mut rt, "handoff-new-vm");
    assert_eq!(
        element(&rt, "handoff-base").text.as_deref(),
        Some("feature/session")
    );
    assert!(element(&rt, "create-remote").focusable);
    click(&mut rt, "vm-harness-pi");
    reveal(&mut rt, "vm-lifetime-24 h");
    click(&mut rt, "vm-lifetime-24 h");
    reveal(&mut rt, "create-remote");
    click(&mut rt, "create-remote");
    confirm(&mut rt);
    let l = live(&rt.state);
    let c = &l.app.remote.saved.checkouts[l.app.remote.saved.selected.as_ref().unwrap()];
    assert_eq!(c.source.project, "/other");
    assert_eq!(c.source.base, "feature/session");
    assert!(matches!(&c.phase, caelum_core::remote::Phase::Create(p)
            if p.branch == "feature/session" && p.lifetime == caelum_core::remote::Lifetime::Day));
    assert_eq!(c.thread.draft, "My Home idea");
    assert_eq!(c.thread.provider, VmProvider::Pi);
    assert!(!c.thread.awaiting_native());
    assert!(c.thread.continuation().unwrap().chat.messages.is_empty());
    assert_eq!(l.home.editor.text, c.thread.draft);
    assert_eq!(
        l.app.sessions.len(),
        caelum_core::application::Provider::ALL.len()
    );
}

#[test]
fn choosing_a_recent_session_on_home_loads_its_chat_and_its_own_editor() {
    let mut rt = live_runtime();
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[0].remote_id = Some("session-a".into());
        l.app.remote.inventory = Some(inventory());
    });
    fill(&mut rt, "live-draft-0", "Session draft");
    click(&mut rt, "nav-home");
    show_launcher(&mut rt);
    click(&mut rt, &launch_key("/project"));
    rt.update(|s, _| live_mut(s).app.select(1));
    fill(&mut rt, "home-draft", "Home draft");
    handoff(&mut rt);
    click(&mut rt, "vm-session-0");
    prepare(&mut rt, "/project", true);
    assert_eq!(live(&rt.state).app.selected, Some(1));
    click(&mut rt, "attach-vm-vm-fixture");
    confirm(&mut rt);
    let l = live(&rt.state);
    let thread =
        &l.app.remote.saved.checkouts[l.app.remote.saved.selected.as_ref().unwrap()].thread;
    assert_eq!(thread.draft, "Session draft");
    assert_eq!(thread.continuation().unwrap().chat.messages.len(), 2);
    assert_eq!(l.home.editor.text, "Home draft");
}

#[test]
fn switching_threads_on_the_same_vm_restores_the_native_draft_and_undo_owner() {
    use caelum_core::remote::{Continuation, Thread, VmProvider};
    let mut rt = design_runtime("", (1280., 900.));
    rt.update(|s, _| {
        crate::remote::scene(s, "remote-machine");
        let c = live_mut(s)
            .app
            .remote
            .saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap();
        c.other_threads.push(Thread::with_continuation(
            VmProvider::Codex,
            Continuation {
                base: None,
                id: "other-editor".into(),
                title: "Local session".into(),
                chat: Chat::default(),
            },
            "Local draft".into(),
        ));
    });
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    fill(&mut rt, "remote-draft-checkout-example", "Original edit");
    click(&mut rt, "vm-threads");
    click(&mut rt, "vm-thread-other-editor");
    fill(&mut rt, "remote-draft-other-editor", "New edit");
    click(&mut rt, "vm-threads");
    click(&mut rt, "vm-thread-checkout-example");
    click(&mut rt, "remote-draft-checkout-example");
    key(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    let c = &live(&rt.state).app.remote.saved.checkouts["checkout-example"];
    assert_eq!(c.thread.conversation(), Some("thread-example"));
    assert!(c.thread.draft.is_empty());
    assert_eq!(c.other_threads[0].draft, "New edit");
}

#[test]
fn back_to_a_remembered_boat_link_opens_the_inline_native_conversation() {
    use caelum_core::application::FeedSession;

    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[0].remote_id = Some("session-a".into());
        l.app.remote.inventory = Some(inventory());
    });
    fill(&mut rt, "live-draft-0", "Edit this on the VM");
    handoff(&mut rt);
    prepare(&mut rt, "/project", true);
    click(&mut rt, "attach-vm-vm-fixture");
    confirm(&mut rt);
    rt.update(|s, _| {
        let l = live_mut(s);
        let cmds = l.app.commands();
        let [(req, Command::Remote(Operation::Prepare(_, _, None)))] = cmds.as_slice() else {
            panic!("{cmds:?}")
        };
        l.apply(Event::Completed(
            *req,
            Ok(Reply::Remote(prepared_vm("feat/existing"))),
        ));
    });
    advance(&mut rt, 0.5);

    let l = live(&rt.state);
    let slot = l.app.selected.unwrap();
    let link = l.app.linked_vm(0).unwrap().clone();
    assert_eq!(l.app.local_for_vm_thread(&link), Some(slot));
    assert!(
        !l.app.remote.saved.checkouts[&link.checkout]
            .thread
            .awaiting_native(),
        "the native conversation already owns the remembered link"
    );
    assert_eq!(l.panels.screen, Screen::Conversation);

    // Remember the Boat link, then leave it for the source conversation.
    rt.update(|s, _| {
        let l = live_mut(s);
        l.panels.history.record(FeedSession::Vm(link.clone()));
        l.app.select(0);
    });
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).app.selected, Some(0));

    click(&mut rt, "rail-back");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.selected, Some(slot));
    assert_eq!(l.drafts[slot].text, "Edit this on the VM");
    assert!(
        l.panels.history.can_go_forward(),
        "the inline slot replaces the remembered link in place"
    );

    click(&mut rt, "rail-forward");
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert_eq!(live(&rt.state).panels.screen, Screen::Conversation);
    click(&mut rt, "rail-back");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.selected, Some(slot));
}

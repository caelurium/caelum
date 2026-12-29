use super::*;

#[test]
fn home_local_and_general_only_retarget_the_unsent_draft() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/one", "One");
    project(&mut l.app, "/two", "Two");
    l.panels.screen = Screen::Home;
    l.app.home.draft.project = Some("/one".into());
    l.app.home.draft.text = "Keep this draft".into();
    l.app.home.draft.attachments.push(Attachment::new(
        "/one/notes.txt".into(),
        "notes".into(),
        None,
        false,
    ));
    l.home.editor.replace_text("Keep this draft");
    let sessions = l.app.sessions.len();

    local(&mut s, "/two");
    {
        let l = live(&s);
        assert_eq!(l.app.home.draft.project.as_deref(), Some("/two"));
        assert_eq!(l.app.home.draft.text, "Keep this draft");
        assert_eq!(l.app.home.draft.attachments.len(), 1);
        assert_eq!(l.app.sessions.len(), sessions);
        assert_eq!(l.panels.screen, Screen::Home);
        assert!(l.panels.overlay().is_none());
        assert!(l.home.editor.focused);
    }

    general(&mut s);
    let l = live(&s);
    assert!(l.app.home.draft.project.is_none());
    assert_eq!(l.app.home.draft.text, "Keep this draft");
    assert_eq!(l.app.home.draft.attachments.len(), 1);
    assert_eq!(l.app.sessions.len(), sessions);
    assert!(l.home.editor.focused);
}

#[test]
fn home_vm_goes_through_the_normal_home_draft_handoff() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    l.panels.screen = Screen::Home;
    l.app.home.draft.project = Some("/root".into());
    l.app.home.draft.text = "Home draft".into();
    l.app.home.draft.attachments.push(Attachment::new(
        "/root/notes.txt".into(),
        "notes".into(),
        None,
        false,
    ));
    l.home.editor.replace_text("Home draft");
    l.app.remote.inventory = Some(Inventory {
        account_label: None,
        account: "example".into(),
        machines: vec![machine("example")],
    });
    l.app
        .remote
        .saved
        .checkouts
        .insert("checkout-example".into(), checkout("/root", saved_thread()));
    let sessions = l.app.sessions.len();

    vm(&mut s, "checkout-example");
    let l = live(&s);
    let handoff = l.app.vm_handoff().expect("normal Home handoff");
    assert_eq!(handoff.project, "/root");
    assert_eq!(
        handoff.target().map(|target| target.key.id.as_str()),
        Some("vm-fixture")
    );
    assert_eq!(l.app.home.draft.text, "Home draft");
    assert_eq!(l.app.home.draft.attachments.len(), 1);
    assert_eq!(l.app.sessions.len(), sessions);
    assert_eq!(l.panels.overlay(), Some(Screen::VmSetup));
    assert_no_new_work(&mut s);
}

#[test]
fn home_vm_never_hijacks_a_draft_already_bound_to_another_project() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/home", "Home");
    project(&mut l.app, "/other", "Other");
    l.panels.screen = Screen::Home;
    l.app.home.draft.project = Some("/home".into());
    l.app.home.draft.text = "Home draft".into();
    l.app.home.draft.attachments.push(Attachment::new(
        "/home/notes.txt".into(),
        "notes".into(),
        None,
        false,
    ));
    l.home.editor.replace_text("Home draft");
    l.app.remote.saved.checkouts.insert(
        "checkout-example".into(),
        checkout("/other", saved_thread()),
    );
    let sessions = l.app.sessions.len();

    vm(&mut s, "checkout-example");
    let l = live(&s);
    assert!(l.app.vm_handoff().is_none());
    assert_eq!(l.app.home.draft.project.as_deref(), Some("/home"));
    assert_eq!(l.app.home.draft.text, "Home draft");
    assert_eq!(l.app.home.draft.attachments.len(), 1);
    assert_eq!(l.app.sessions.len(), sessions);
    assert!(l.app.home.error.is_some());
    let saved = &l.app.remote.saved.checkouts["checkout-example"].thread;
    assert_eq!(saved.title(), "Saved VM thread");
    assert_eq!(saved.draft, "Parked VM draft");
    assert_no_new_work(&mut s);
}

#[test]
fn home_general_vm_binds_only_to_the_chosen_projects_handoff() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    l.panels.screen = Screen::Home;
    l.app.home.draft.text = "General draft".into();
    l.home.editor.replace_text("General draft");
    l.app
        .remote
        .saved
        .checkouts
        .insert("checkout-example".into(), checkout("/root", saved_thread()));

    vm(&mut s, "checkout-example");
    let l = live(&s);
    assert_eq!(l.app.home.draft.project.as_deref(), Some("/root"));
    let handoff = l.app.vm_handoff().expect("normal Home handoff");
    assert_eq!(handoff.project, "/root");
    assert_eq!(l.app.home.draft.text, "General draft");
}

#[test]
fn home_vm_carries_the_chosen_machine_past_the_ui_row() {
    for (selected, expected_id, expected_name) in [
        ("checkout-a", "vm-a", "dev-a"),
        ("checkout-b", "vm-b", "dev-b"),
    ] {
        let mut s = home_draft_with_two_vms();
        let sessions = live(&s).app.sessions.len();

        vm(&mut s, selected);
        let l = live(&s);
        let handoff = l.app.vm_handoff().expect("targeted Home handoff");
        let target = handoff.target().expect("chosen machine");
        assert_eq!(target.key.id, expected_id);
        assert_eq!(target.name, expected_name);
        assert_eq!(l.app.home.draft.text, "Home draft");
        assert_eq!(l.app.home.draft.attachments.len(), 1);
        assert_eq!(l.app.sessions.len(), sessions);
        assert_no_new_work(&mut s);
    }
}

#[test]
fn targeted_home_handoff_renders_only_the_chosen_machine() {
    let mut s = home_draft_with_two_vms();
    let sessions = live(&s).app.sessions.len();

    vm(&mut s, "checkout-a");
    let source = live(&s).app.remote.saved.checkouts["checkout-a"]
        .source
        .clone();
    live_mut(&mut s).app.remote.picker = Some(Picker::Ready(source));

    let app = crate::app::spec();
    let mut rt = rune::Runtime::new(s, app.view, (800.0, 620.0), rune::Env::new(true, 1.0));
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("attach-vm-vm-a").is_some());
    assert!(rt.find("attach-vm-vm-b").is_none());
    assert!(rt.find("handoff-new-vm").is_none());
    assert!(rt.find("create-remote").is_none());
    assert!(rt.elements().iter().any(|el| {
        el.text
            .as_deref()
            .is_some_and(|text| text.contains("Attachments and unpublished Git work stay local."))
    }));
    let l = live(&rt.state);
    assert_eq!(
        l.app
            .vm_handoff()
            .and_then(|handoff| handoff.target())
            .map(|target| target.key.id.as_str()),
        Some("vm-a")
    );
    assert_eq!(l.app.home.draft.text, "Home draft");
    assert_eq!(l.app.home.draft.attachments.len(), 1);
    assert_eq!(l.app.sessions.len(), sessions);
}

#[test]
fn targeted_home_handoff_failed_source_keeps_target_and_retries() {
    let mut s = home_draft_with_two_vms();

    vm(&mut s, "checkout-a");
    live_mut(&mut s).app.remote.picker = Some(Picker::Failed {
        project: "/root".into(),
        error: "No saved account".into(),
    });

    let app = crate::app::spec();
    let mut rt = rune::Runtime::new(s, app.view, (800.0, 620.0), rune::Env::new(true, 1.0));
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.elements().iter().any(|element| {
        element.text.as_deref() == Some("No saved account") && !element.exiting
    }));
    let (x, y) = rt.find("retry-handoff-target").expect("retry control");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    let l = live(&rt.state);
    assert!(matches!(
        l.app.remote.picker,
        Some(Picker::Loading { .. }) | Some(Picker::Ready(_))
    ));
    assert_eq!(
        l.app
            .vm_handoff()
            .and_then(|handoff| handoff.target())
            .map(|target| target.key.id.as_str()),
        Some("vm-a")
    );
    assert_eq!(l.app.home.draft.text, "Home draft");
    assert_eq!(l.app.home.draft.attachments.len(), 1);
}

#[test]
fn targeted_home_handoff_keeps_the_chosen_machine_and_reports_its_own_blockers() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    l.panels.screen = Screen::Home;
    l.app.home.draft.project = Some("/root".into());
    l.app.home.draft.text = "Home draft".into();
    l.home.editor.replace_text("Home draft");
    let a = named_machine("example", "vm-a", "dev-a");
    let b = named_machine("example", "vm-b", "dev-b");
    l.app.remote.inventory = Some(Inventory {
        account_label: None,
        account: "example".into(),
        machines: vec![a.clone(), b.clone()],
    });
    l.app
        .remote
        .saved
        .checkouts
        .insert("checkout-a".into(), checkout_to("/root", saved_thread(), a));
    l.app.remote.saved.checkouts.insert(
        "checkout-b".into(),
        checkout_to("/root", saved_thread(), b.clone()),
    );
    vm(&mut s, "checkout-a");
    let source = live(&s).app.remote.saved.checkouts["checkout-a"]
        .source
        .clone();
    live_mut(&mut s).app.remote.picker = Some(Picker::Ready(source));
    let target = live(&s)
        .app
        .vm_handoff()
        .and_then(|handoff| handoff.target())
        .cloned()
        .expect("chosen machine");
    assert_eq!(live(&s).app.handoff_target_blocker(&target), None);

    let _ = live_mut(&mut s).app.commands();
    live_mut(&mut s)
        .app
        .confirm_vm_handoff(VmDestination::Existing(b), VmProvider::Codex);
    let l = live(&s);
    assert!(
        matches!(l.app.vm_handoff().unwrap().phase, HandoffPhase::Ready(_)),
        "a different machine cannot replace the chosen target"
    );
    let commands = live_mut(&mut s).app.commands();
    assert!(
        commands
            .iter()
            .all(|(_, command)| !matches!(command, Command::Remote(Operation::DiscoverHandoff(_))))
    );

    live_mut(&mut s)
        .app
        .remote
        .inventory
        .as_mut()
        .unwrap()
        .machines
        .retain(|machine| machine.key.id != "vm-a");
    assert_eq!(
        live(&s).app.handoff_target_blocker(&target),
        Some("This VM is no longer available.")
    );

    let mut stopped = named_machine("example", "vm-a", "dev-a");
    stopped.state = "stopped".into();
    live_mut(&mut s).app.remote.inventory = Some(Inventory {
        account_label: None,
        account: "example".into(),
        machines: vec![stopped],
    });
    assert_eq!(
        live(&s).app.handoff_target_blocker(&target),
        Some("Resume this VM before continuing the draft.")
    );

    live_mut(&mut s).app.remote.inventory = Some(Inventory {
        account_label: None,
        account: "switched".into(),
        machines: Vec::new(),
    });
    assert_eq!(
        live(&s).app.handoff_target_blocker(&target),
        Some("This VM belongs to another Boat account.")
    );
}

#[test]
fn vm_blocker_does_not_offer_another_machine_as_a_fallback() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    l.panels.screen = Screen::Home;
    l.app.home.draft.project = Some("/root".into());
    l.app.home.draft.text = "Home draft".into();
    l.home.editor.replace_text("Home draft");
    l.app.remote.inventory = Some(Inventory {
        account_label: None,
        account: "someone-else".into(),
        machines: vec![machine("someone-else")],
    });
    l.app
        .remote
        .saved
        .checkouts
        .insert("checkout-example".into(), checkout("/root", saved_thread()));

    assert_eq!(
        vm_blocker(&l.app, "checkout-example"),
        Some("Connect the Boat account that owns this VM.")
    );
    vm(&mut s, "checkout-example");
    let l = live(&s);
    assert!(l.app.vm_handoff().is_none());
    assert_eq!(l.app.home.draft.text, "Home draft");
    assert!(l.app.home.error.is_some());
    let saved = &l.app.remote.saved.checkouts["checkout-example"].thread;
    assert_eq!(saved.title(), "Saved VM thread");
    assert_eq!(saved.draft, "Parked VM draft");
}

#[test]
fn vm_turn_state_blocks_a_home_handoff_without_touching_the_draft() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    l.panels.screen = Screen::Home;
    l.app.home.draft.project = Some("/root".into());
    l.app.home.draft.text = "Home draft".into();
    l.home.editor.replace_text("Home draft");
    l.app
        .remote
        .saved
        .checkouts
        .insert("checkout-example".into(), checkout("/root", saved_thread()));
    l.app
        .remote
        .jobs
        .insert("checkout-example".into(), Job::Busy(1));

    vm(&mut s, "checkout-example");
    let l = live(&s);
    assert!(l.app.vm_handoff().is_none());
    assert_eq!(l.app.home.draft.text, "Home draft");
    assert!(l.app.home.error.is_some());
}

#[test]
fn a_missing_vm_does_not_open_another_destination() {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    l.panels.screen = Screen::Home;
    l.app.home.draft.project = Some("/root".into());
    l.app.home.draft.text = "Home draft".into();

    vm(&mut s, "checkout-missing");
    let l = live(&s);
    assert!(l.app.vm_handoff().is_none());
    assert!(l.app.remote.saved.checkouts.is_empty());
    assert_eq!(l.app.home.draft.text, "Home draft");
    assert!(l.app.home.error.is_some());
}

use super::*;

#[test]
fn titlebar_plus_records_a_new_project_thread_and_forward_keeps_its_draft() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = live_runtime_size(size);
        rt.update(|s, _| {
            live_mut(s).app.sessions[0].remote_id = Some("thread-0".into());
        });
        advance(&mut rt, 0.1);

        click(&mut rt, "thread-tabs-new");
        let fresh = live(&rt.state).app.selected.unwrap();
        assert_ne!(fresh, 0, "{size:?}");
        assert!(live(&rt.state).panels.history.can_go_back(), "{size:?}");
        fill(
            &mut rt,
            &format!("live-draft-{fresh}"),
            "Draft on the new thread",
        );

        click(&mut rt, "rail-back");
        assert_eq!(live(&rt.state).app.selected, Some(0), "{size:?}");
        click(&mut rt, "rail-forward");
        assert_eq!(live(&rt.state).app.selected, Some(fresh), "{size:?}");
        assert_eq!(
            live(&rt.state).drafts[fresh].text,
            "Draft on the new thread",
            "{size:?}"
        );
        assert!(!live(&rt.state).panels.history.can_go_forward(), "{size:?}");
    }
}

#[test]
fn titlebar_back_after_plus_returns_to_the_immediately_preceding_thread() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = live_runtime_size(size);
        rt.update(|s, _| {
            let l = live_mut(s);
            l.app.sessions[0].remote_id = Some("thread-0".into());
            l.app.sessions[1].remote_id = Some("thread-1".into());
        });
        advance(&mut rt, 0.1);
        click(&mut rt, "live-session-1");
        click(&mut rt, "thread-tabs-new");
        let fresh = live(&rt.state).app.selected.unwrap();
        assert_ne!(fresh, 1, "{size:?}");

        click(&mut rt, "rail-back");
        assert_eq!(live(&rt.state).app.selected, Some(1), "{size:?}");
        click(&mut rt, "rail-back");
        assert_eq!(live(&rt.state).app.selected, Some(0), "{size:?}");
        click(&mut rt, "rail-forward");
        assert_eq!(live(&rt.state).app.selected, Some(1), "{size:?}");
        click(&mut rt, "rail-forward");
        assert_eq!(live(&rt.state).app.selected, Some(fresh), "{size:?}");
    }
}

#[test]
fn titlebar_history_keeps_the_a_b_a_forward_branch() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = live_runtime_size(size);
        click(&mut rt, "live-session-1");
        click(&mut rt, "live-session-0");

        for expected in [1, 0, 1, 0] {
            click(
                &mut rt,
                if expected == 1 {
                    "rail-back"
                } else {
                    "rail-forward"
                },
            );
            assert_eq!(live(&rt.state).app.selected, Some(expected), "{size:?}");
        }
        assert!(!live(&rt.state).panels.history.can_go_forward(), "{size:?}");
    }
}

#[test]
fn titlebar_plus_records_boat_threads_and_forward_restores_the_new_draft() {
    use caelum_core::remote::VmProvider;

    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("", size);
        rt.update(|s, _| {
            crate::remote::scene(s, "remote-machine");
            let checkout = live_mut(s)
                .app
                .remote
                .saved
                .checkouts
                .get_mut("checkout-example")
                .unwrap();
            assert!(checkout.thread.conversation().is_some());
            checkout.thread.provider = VmProvider::Pi;
        });
        advance(&mut rt, 0.2);
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        let old = live(&rt.state).app.remote.saved.checkouts["checkout-example"]
            .thread
            .editor_key("checkout-example")
            .to_owned();
        fill(
            &mut rt,
            &format!("remote-draft-{old}"),
            "Follow up on the finished work",
        );

        click(&mut rt, "thread-tabs-new");
        let l = live(&rt.state);
        let fresh = l.app.remote.saved.checkouts["checkout-example"]
            .thread
            .editor_key("checkout-example")
            .to_owned();
        assert_ne!(fresh, old, "{size:?}");
        assert!(l.panels.history.can_go_back(), "{size:?}");
        assert_eq!(
            l.app.remote.saved.checkouts["checkout-example"]
                .thread
                .provider,
            VmProvider::Pi,
            "{size:?}"
        );

        fill(
            &mut rt,
            &format!("remote-draft-{fresh}"),
            "Draft on the new Boat thread",
        );
        click(&mut rt, "rail-back");
        assert_eq!(
            live(&rt.state).app.remote.saved.checkouts["checkout-example"]
                .thread
                .draft,
            "Follow up on the finished work"
        );
        assert_eq!(
            live(&rt.state).app.remote.saved.checkouts["checkout-example"]
                .thread
                .editor_key("checkout-example"),
            old,
            "{size:?}"
        );
        click(&mut rt, "rail-forward");
        let l = live(&rt.state);
        assert_eq!(
            l.app.remote.saved.checkouts["checkout-example"]
                .thread
                .editor_key("checkout-example"),
            fresh,
            "{size:?}"
        );
        assert_eq!(
            l.app.remote.saved.checkouts["checkout-example"]
                .thread
                .draft,
            "Draft on the new Boat thread",
            "{size:?}"
        );
        assert!(!l.panels.history.can_go_forward(), "{size:?}");
    }
}

#[test]
fn selecting_a_pi_tab_records_history_and_back_returns_to_it() {
    use caelum_core::remote::VmProvider;

    let mut rt = design_runtime("", (1280.0, 1000.0));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    let old = live(&rt.state).app.remote.saved.checkouts["checkout-example"]
        .thread
        .editor_key("checkout-example")
        .to_owned();

    rt.update(|s, _| {
        let l = live_mut(s);
        let checkout = l
            .app
            .remote
            .saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap();
        checkout.thread.provider = VmProvider::Pi;
        l.app.new_vm_session("checkout-example", VmProvider::Pi);
    });
    advance(&mut rt, 0.2);
    let pi = live(&rt.state).app.remote.saved.checkouts["checkout-example"]
        .thread
        .editor_key("checkout-example")
        .to_owned();
    assert_ne!(pi, old);
    assert_eq!(
        live(&rt.state).app.remote.saved.checkouts["checkout-example"]
            .thread
            .provider,
        VmProvider::Pi
    );
    fill(
        &mut rt,
        &format!("remote-draft-{pi}"),
        "Draft on the Pi thread",
    );

    click(&mut rt, &format!("t-vm-16-checkout-example-{old}"));
    assert_eq!(
        live(&rt.state).app.remote.saved.checkouts["checkout-example"]
            .thread
            .editor_key("checkout-example"),
        old
    );
    click(&mut rt, "rail-back");
    let l = live(&rt.state);
    assert_eq!(
        l.app.remote.saved.checkouts["checkout-example"]
            .thread
            .editor_key("checkout-example"),
        pi
    );
    assert_eq!(
        l.app.remote.saved.checkouts["checkout-example"]
            .thread
            .provider,
        VmProvider::Pi
    );
    assert_eq!(
        l.app.remote.saved.checkouts["checkout-example"]
            .thread
            .draft,
        "Draft on the Pi thread"
    );
    click(&mut rt, "rail-forward");
    assert_eq!(
        live(&rt.state).app.remote.saved.checkouts["checkout-example"]
            .thread
            .editor_key("checkout-example"),
        old
    );
}

#[test]
fn titlebar_tabs_cross_native_conversation_and_pi_remote_history() {
    use caelum_core::application::FeedSession;
    use caelum_core::remote::VmProvider;

    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("", size);
        rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
        advance(&mut rt, 0.2);
        key(&mut rt, Key::Escape, Mods::default());
        advance(&mut rt, 0.2);
        rt.update(|s, _| {
            live_mut(s)
                .app
                .remote
                .saved
                .checkouts
                .get_mut("checkout-example")
                .unwrap()
                .thread
                .provider = VmProvider::Codex;
        });
        advance(&mut rt, 0.1);

        // The titlebar plus starts a native VM-lane conversation in this checkout.
        click(&mut rt, "thread-tabs-new");
        let native = live(&rt.state).app.selected.unwrap();
        let native_scope = live(&rt.state).app.sessions[native].scope.project.clone();
        assert_eq!(
            caelum_core::remote::native::checkout_id(&native_scope),
            Some("checkout-example"),
            "{size:?}"
        );
        assert_eq!(
            live(&rt.state).panels.screen,
            crate::panels::Screen::Conversation,
            "{size:?}"
        );
        fill(&mut rt, &format!("live-draft-{native}"), "Native draft");

        // Start a separate Pi Boat thread and keep its editor for the remote side.
        rt.update(|s, _| {
            let l = live_mut(s);
            l.app
                .remote
                .saved
                .checkouts
                .get_mut("checkout-example")
                .unwrap()
                .thread
                .provider = VmProvider::Pi;
            assert!(crate::remote::new_boat_conversation(s, "checkout-example"));
        });
        advance(&mut rt, 0.2);
        let l = live(&rt.state);
        let boat = l.app.remote.saved.checkouts["checkout-example"]
            .thread
            .editor_key("checkout-example")
            .to_owned();
        assert_eq!(
            l.app.remote.saved.checkouts["checkout-example"]
                .thread
                .provider,
            VmProvider::Pi,
            "{size:?}"
        );
        assert!(l.managed_thread(), "{size:?}");
        assert_eq!(
            l.app.selected_feed_session(),
            Some(FeedSession::Vm(caelum_core::remote::VmLink {
                checkout: "checkout-example".into(),
                thread: boat.clone(),
            })),
            "{size:?}"
        );
        fill(&mut rt, &format!("remote-draft-{boat}"), "Pi Boat draft");

        // Actual titlebar tabs cross the two screens in both directions.
        click(&mut rt, &format!("t-local-{native}"));
        assert_eq!(
            live(&rt.state).panels.screen,
            crate::panels::Screen::Conversation,
            "{size:?}"
        );
        assert_eq!(live(&rt.state).app.selected, Some(native), "{size:?}");
        assert_eq!(
            live(&rt.state).drafts[native].text,
            "Native draft",
            "{size:?}"
        );
        click(&mut rt, &format!("t-vm-16-checkout-example-{boat}"));
        assert_eq!(
            live(&rt.state).panels.screen,
            crate::panels::Screen::Conversation,
            "{size:?}"
        );
        assert_eq!(live(&rt.state).app.selected, None, "{size:?}");

        // Back and forward alternate screens and keep both editors intact.
        click(&mut rt, "rail-back");
        let l = live(&rt.state);
        assert_eq!(
            l.panels.screen,
            crate::panels::Screen::Conversation,
            "{size:?}"
        );
        assert_eq!(l.app.selected, Some(native), "{size:?}");
        assert_eq!(l.drafts[native].text, "Native draft", "{size:?}");
        click(&mut rt, "rail-forward");
        let l = live(&rt.state);
        assert!(l.managed_thread(), "{size:?}");
        assert_eq!(
            l.app.remote.saved.checkouts["checkout-example"]
                .thread
                .editor_key("checkout-example"),
            boat,
            "{size:?}"
        );
        assert_eq!(
            l.app.remote.saved.checkouts["checkout-example"]
                .thread
                .draft,
            "Pi Boat draft",
            "{size:?}"
        );
    }
}

#[test]
fn selections_restored_behind_home_or_overview_do_not_enter_history() {
    let mut rt = live_runtime_size((800.0, 620.0));
    click(&mut rt, "nav-home");
    assert_eq!(live(&rt.state).panels.screen, crate::panels::Screen::Home);
    rt.update(|s, _| live_mut(s).app.select(1));
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).app.selected, Some(1));
    assert_eq!(element(&rt, "nav-home").label.as_deref(), Some("Back"));

    overview_shortcut(&mut rt);
    assert_eq!(
        live(&rt.state).panels.screen,
        crate::panels::Screen::Overview
    );
    rt.update(|s, _| live_mut(s).app.select(2));
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).app.selected, Some(2));
    click(&mut rt, "rail-back");
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert!(!live(&rt.state).panels.history.can_go_back());
    assert!(!live(&rt.state).panels.history.can_go_forward());
}

#[test]
fn home_back_restores_the_current_history_entry_and_preserves_forward() {
    let mut rt = live_runtime_size((800., 620.));
    click(&mut rt, "live-session-1");
    click(&mut rt, "live-session-2");
    click(&mut rt, "rail-back");
    assert_eq!(live(&rt.state).app.selected, Some(1));
    click(&mut rt, "nav-home");
    click(&mut rt, "nav-home");
    assert_eq!(live(&rt.state).app.selected, Some(1));
    click(&mut rt, "rail-forward");
    assert_eq!(live(&rt.state).app.selected, Some(2));
}

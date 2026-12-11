use super::*;
use crate::live::{live, live_mut};

fn tab(rt: &Runtime<Workspace>, slot: usize) -> Option<ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(&format!("t-local-{slot}")))
}

fn close_tab(rt: &mut Runtime<Workspace>, slot: usize) {
    let tab = tab(rt, slot).unwrap_or_else(|| panic!("missing local tab {slot}"));
    let [x, y, w, h] = tab.rect;
    rt.pointer_move(x + w / 2.0, y + h / 2.0);
    advance(rt, 0.1);
    let close = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("close") && e.path.starts_with(&tab.path))
        .unwrap_or_else(|| panic!("missing close control for local tab {slot}"));
    let [x, y, w, h] = close.rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    advance(rt, 0.2);
}

#[test]
fn open_threads_are_a_stable_working_set_not_the_recents_feed() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    assert!(rt.find("workspace-titlebar").is_some());
    assert!(tab(&rt, 0).is_some(), "the selected session starts open");
    assert!(tab(&rt, 1).is_none(), "unopened recents stay out");

    reveal(&mut rt, "live-session-1");
    click(&mut rt, "live-session-1");
    assert!(tab(&rt, 0).is_some());
    assert!(tab(&rt, 1).is_some());
    let first = tab(&rt, 0).unwrap().rect[0];
    click(&mut rt, "live-session-2");
    assert!(tab(&rt, 1).is_some());
    // Opening a later thread appends; it never reorders the set by recency.
    assert_eq!(tab(&rt, 0).unwrap().rect[0], first);
}

#[test]
fn the_real_tab_close_control_keeps_the_draft_work_and_reopens_it() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    click(&mut rt, "live-session-1");
    fill(&mut rt, "live-draft-1", "Keep this open thread draft");
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[1].conversation.set_working(true);
    });
    advance(&mut rt, 0.1);
    assert!(tab(&rt, 1).is_some());

    close_tab(&mut rt, 1);

    assert!(tab(&rt, 1).is_none());
    assert_eq!(live(&rt.state).app.selected, Some(0), "focus falls back");
    let session = &live(&rt.state).app.sessions[1];
    assert_eq!(session.draft, "Keep this open thread draft");
    assert!(!session.archived());
    assert!(session.working());

    click(&mut rt, "live-session-1");
    assert!(tab(&rt, 1).is_some(), "the sidebar reopens the same slot");
    assert_eq!(
        live(&rt.state).drafts[1].text,
        "Keep this open thread draft"
    );
}

#[test]
fn duplicate_provider_ids_do_not_collide_and_close_only_their_own_tab() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[1].remote_id = Some("duplicate-id".into());
        l.app.sessions[2].remote_id = Some("duplicate-id".into());
        l.drafts[1].replace_text("OpenCode duplicate draft");
        l.drafts[2].replace_text("Antigravity duplicate draft");
    });
    advance(&mut rt, 0.1);
    reveal(&mut rt, "live-session-1");
    click(&mut rt, "live-session-1");
    reveal(&mut rt, "live-session-2");
    click(&mut rt, "live-session-2");
    assert!(tab(&rt, 1).is_some());
    assert!(tab(&rt, 2).is_some());

    close_tab(&mut rt, 1);
    assert!(tab(&rt, 1).is_none());
    assert!(tab(&rt, 2).is_some());
    assert_eq!(
        live(&rt.state).app.sessions[1].draft,
        "OpenCode duplicate draft"
    );
    assert_eq!(
        live(&rt.state).app.sessions[2].draft,
        "Antigravity duplicate draft"
    );
}

#[test]
fn attach_transition_keeps_the_local_slot_tab_and_draft() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    rt.update(|s, _| crate::live::new_general_session(s));
    advance(&mut rt, 0.2);
    let slot = live(&rt.state).app.selected.unwrap();
    fill(
        &mut rt,
        &format!("live-draft-{slot}"),
        "General draft survives attach",
    );
    assert!(tab(&rt, slot).is_some());

    rt.update(|s, _| {
        let l = live_mut(s);
        assert!(l.app.attach_to_project(slot, "/project".into()));
        l.app.sessions[slot].remote_id = Some("attached-thread".into());
        l.sync_tabs();
    });
    advance(&mut rt, 0.2);

    assert!(tab(&rt, slot).is_some(), "the slot keeps its identity");
    assert_eq!(live(&rt.state).app.selected, Some(slot));
    assert_eq!(
        live(&rt.state).drafts[slot].text,
        "General draft survives attach"
    );
    assert_eq!(live(&rt.state).app.sessions[slot].scope.project, "/project");

    close_tab(&mut rt, slot);
    assert!(tab(&rt, slot).is_none());
    click(&mut rt, &format!("live-session-{slot}"));
    assert!(tab(&rt, slot).is_some());
    assert_eq!(
        live(&rt.state).drafts[slot].text,
        "General draft survives attach"
    );
}

#[test]
fn new_thread_ignores_configured_defaults_and_uses_the_displayed_conversation() {
    use caelum_core::application::Provider;

    let mut rt = live_runtime_size((1280.0, 1000.0));
    fill(&mut rt, "live-draft-0", "Keep the Codex draft");
    rt.update(|s, _| {
        live_mut(s).app.preferences.default_provider = Provider::OpenCode;
    });
    click(&mut rt, "thread-tabs-new");
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert_eq!(
        live(&rt.state).drafts[0].text,
        "Keep the Codex draft",
        "the displayed Codex conversation reuses its draft despite the OpenCode default"
    );

    // Make the displayed conversation no longer reusable: the next tab must still be Codex.
    rt.update(|s, _| {
        live_mut(s).app.sessions[0].remote_id = Some("displayed-codex".into());
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    let fresh = l.app.selected.unwrap();
    assert_ne!(fresh, 0);
    assert_eq!(l.app.sessions[fresh].scope.provider, Provider::Codex);
    assert_eq!(l.app.sessions[fresh].scope.project, "/project");

    // A local worktree follows its own conversation/provider too.
    reveal(&mut rt, "live-session-1");
    click(&mut rt, "live-session-1");
    fill(&mut rt, "live-draft-1", "Keep the OpenCode draft");
    rt.update(|s, _| {
        live_mut(s).app.preferences.default_provider = Provider::Codex;
        live_mut(s).app.sessions[1].remote_id = Some("displayed-opencode".into());
    });
    advance(&mut rt, 0.1);
    let before = live(&rt.state).app.sessions.len();
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    let opened = l.app.selected.unwrap();
    assert_ne!(opened, 1);
    assert_eq!(l.app.sessions.len(), before + 1);
    assert_eq!(l.app.sessions[opened].scope.provider, Provider::OpenCode);
    assert_eq!(l.app.sessions[opened].scope.project, "/project");
}

fn inspector_runtime(size: (f32, f32)) -> Runtime<Workspace> {
    let app = spec();
    let mut rt = Runtime::new(
        crate::evaluation::design(),
        app.view,
        size,
        Env::new(true, 1.0),
    );
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    rt.set_font_families(app.families.0, app.families.1);
    advance(&mut rt, 0.5);
    rt
}

#[test]
fn new_thread_from_the_inspector_fixture_does_not_steal_a_named_tab() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = inspector_runtime(size);
        let before = live(&rt.state).app.sessions.len();
        assert_eq!(live(&rt.state).app.selected, Some(0));

        click(&mut rt, "thread-tabs-new");
        advance(&mut rt, 0.2);

        let l = live(&rt.state);
        let fresh = l.app.selected.unwrap();
        assert_eq!(l.app.sessions.len(), before + 1);
        assert_ne!(fresh, 2, "the named inspector tab is not a new thread");
        assert_eq!(l.app.sessions[fresh].title, "New session");
        assert_eq!(l.app.sessions[2].title, "Review the provider adapters");
        assert!(tab(&rt, 0).is_some());
        assert!(tab(&rt, 2).is_none(), "the named tab stays closed");
        assert!(tab(&rt, fresh).is_some());
    }
}

#[test]
fn new_thread_never_takes_a_nonempty_draft_from_another_same_scope_tab() {
    use caelum_core::application::Provider;

    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = live_runtime_size(size);
        rt.update(|s, _| {
            let l = live_mut(s);
            l.app.sessions[0].remote_id = Some("displayed-thread".into());
            l.app.sessions[1].scope.provider = Provider::Codex;
            l.app.sessions[2].scope.provider = Provider::Codex;
            l.app.sessions[2].title = "Review the provider adapters".into();
            l.drafts[2].replace_text("Another tab's unsent work");
            l.app.select(0);
            l.sync_editors();
        });
        advance(&mut rt, 0.2);

        click(&mut rt, "thread-tabs-new");
        advance(&mut rt, 0.2);

        let l = live(&rt.state);
        let fresh = l.app.selected.unwrap();
        assert_ne!(fresh, 2, "another tab's nonempty draft is not reused");
        assert_eq!(l.app.sessions[2].title, "Review the provider adapters");
        assert_eq!(l.app.sessions[2].draft, "Another tab's unsent work");
        assert_eq!(l.app.sessions[fresh].title, "New session");
        assert_eq!(l.app.sessions[fresh].scope, l.app.sessions[0].scope);
        assert!(l.app.sessions[fresh].draft.is_empty());
        assert!(tab(&rt, 2).is_none());
    }
}

#[test]
fn restored_conversation_new_thread_keeps_an_unsupported_provider_on_the_picker() {
    use caelum_core::application::{Provider, Scope};

    for (project, provider) in [
        ("boat://checkout/checkout-example", Provider::OpenCode),
        ("boat://checkout/checkout-example", Provider::Antigravity),
        ("boat://checkout/checkout-example/opencode", Provider::Codex),
    ] {
        let mut rt = design_runtime("", (800., 620.));
        rt.update(|s, _| {
            crate::remote::scene(s, "remote-machine");
            let l = live_mut(s);
            let index = l.app.new_session(Scope {
                project: project.into(),
                provider: Provider::Codex,
            });
            l.app.sessions[index].scope.provider = provider;
            l.app.sessions[index].title = "Restored conversation".into();
            l.app.sessions[index].remote_id = Some("restored-thread".into());
            l.app.select(index);
            l.panels.clear_routes();
            l.panels.set_overlay(None);
            l.panels.screen = crate::panels::Screen::Conversation;
            l.sync_editors();
        });
        advance(&mut rt, 0.2);
        let before = live(&rt.state).app.sessions.len();

        click(&mut rt, "thread-tabs-new");
        advance(&mut rt, 0.2);

        let l = live(&rt.state);
        assert!(
            crate::palette::destinations::shown(l),
            "{provider:?} on {project} opens the destination picker"
        );
        assert_eq!(l.app.sessions.len(), before);
        let selected = l.app.selected.unwrap();
        assert_eq!(l.app.sessions[selected].scope.project, project);
        assert_eq!(l.app.sessions[selected].scope.provider, provider);
        assert_eq!(l.panels.screen, crate::panels::Screen::Conversation);
    }
}

#[test]
fn home_targets_decide_new_threads_instead_of_the_previous_conversation() {
    use caelum_core::application::{Provider, Scope};
    use caelum_protocol::ProjectInfo;

    let mut rt = live_runtime_size((1280.0, 1000.0));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.panels.screen = crate::panels::Screen::Home;
        l.app.home.draft.project = None;
        l.app.home.draft.provider = Some(Provider::Codex);
    });
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    let general = l.app.selected.unwrap();
    assert!(l.app.sessions[general].unbound);
    assert_ne!(
        l.app.sessions[general].scope.project, "/project",
        "a prior local conversation does not own a Home General draft"
    );

    // A prior local conversation also does not own a Home VM target.
    let mut vm = design_runtime("", (1280.0, 1000.0));
    vm.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut vm, 0.2);
    vm.update(|s, _| {
        let l = live_mut(s);
        l.app.projects.push(ProjectInfo {
            name: "Remote".into(),
            path: "/remote".into(),
        });
        let local = l.app.new_session(Scope {
            project: "/remote".into(),
            provider: Provider::OpenCode,
        });
        l.app.select(local);
        l.sync_editors();
        l.panels.screen = crate::panels::Screen::Home;
        l.app.home.draft.project =
            Some(caelum_core::remote::native::project_key("checkout-example"));
        l.app.home.draft.provider = Some(Provider::Codex);
    });
    advance(&mut vm, 0.2);
    click(&mut vm, "thread-tabs-new");
    let l = live(&vm.state);
    let fresh = l.app.selected.unwrap();
    assert_eq!(
        l.app.sessions[fresh].scope.project,
        "boat://checkout/checkout-example"
    );
    assert_eq!(l.app.sessions[fresh].scope.provider, Provider::Codex);
}

#[test]
fn home_keeps_the_working_set_and_creates_from_its_titlebar_plus() {
    use caelum_core::application::Provider;

    let mut rt = live_runtime_size((1280.0, 1000.0));
    click(&mut rt, "live-session-1");
    assert!(tab(&rt, 0).is_some() && tab(&rt, 1).is_some());
    click(&mut rt, "nav-home");
    assert_eq!(live(&rt.state).panels.screen, crate::panels::Screen::Home);
    assert!(tab(&rt, 0).is_some() && tab(&rt, 1).is_some());
    assert!(rt.find("thread-tabs-new").is_some());
    assert!(
        rt.find("new-session").is_none(),
        "Home uses the existing titlebar plus instead of a second New trigger"
    );

    close_tab(&mut rt, 1);
    close_tab(&mut rt, 0);
    assert!(tab(&rt, 0).is_none() && tab(&rt, 1).is_none());
    assert!(rt.find("thread-tabs-new").is_some());

    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.home.draft.project = Some("/project".into());
        l.app.home.draft.provider = Some(Provider::OpenCode);
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, crate::panels::Screen::Conversation);
    let selected = l.app.selected.unwrap();
    assert_eq!(l.app.sessions[selected].scope.project, "/project");
    assert_eq!(l.app.sessions[selected].scope.provider, Provider::OpenCode);
    assert!(tab(&rt, selected).is_some());
}

#[test]
fn remote_boat_pi_and_native_codex_tabs_keep_their_true_provider() {
    use caelum_core::remote::VmProvider;

    let mut rt = design_runtime("", (1280.0, 1000.0));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    let before = live(&rt.state).app.sessions.len();
    rt.update(|s, _| {
        let checkout = live_mut(s)
            .app
            .remote
            .saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap();
        checkout.thread.provider = VmProvider::Pi;
        checkout.root = None;
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    assert_eq!(
        l.app.remote.saved.checkouts["checkout-example"]
            .thread
            .provider,
        VmProvider::Pi,
        "a Boat/Pi thread keeps remote-only Pi execution without a native root"
    );
    assert_eq!(
        l.app.sessions.len(),
        before,
        "no native Codex editor is created for a Boat/Pi thread"
    );

    rt.update(|s, _| {
        let checkout = live_mut(s)
            .app
            .remote
            .saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap();
        checkout.thread.provider = VmProvider::Codex;
        checkout.root = Some("/home/user/project".into());
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    let native = l.app.selected.unwrap();
    assert_eq!(
        l.app.sessions[native].scope.project,
        "boat://checkout/checkout-example"
    );
    assert_eq!(
        l.app.sessions[native].scope.provider,
        caelum_core::application::Provider::Codex
    );
    assert_eq!(l.app.sessions.len(), before + 1);
}

#[test]
fn unsupported_remote_thread_opens_the_destination_picker_and_keeps_the_thread() {
    use caelum_core::remote::VmProvider;

    let mut rt = design_runtime("", (1280.0, 1000.0));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    let before = live(&rt.state).app.sessions.len();
    let thread_before = live(&rt.state).app.remote.saved.checkouts["checkout-example"]
        .thread
        .editor_key("checkout-example")
        .to_owned();

    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    assert!(crate::palette::destinations::shown(l));
    assert_eq!(
        l.app.remote.saved.checkouts["checkout-example"]
            .thread
            .provider,
        VmProvider::OpenCode,
        "an unsupported OpenCode lane is not silently changed to Pi"
    );
    assert_eq!(
        l.app.remote.saved.checkouts["checkout-example"]
            .thread
            .editor_key("checkout-example"),
        thread_before
    );
    assert_eq!(l.app.sessions.len(), before);
}

#[test]
fn boat_codex_without_a_native_root_starts_a_boat_codex_thread() {
    use caelum_core::remote::VmProvider;

    let mut rt = design_runtime("", (1280.0, 1000.0));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    let before = live(&rt.state).app.sessions.len();
    rt.update(|s, _| {
        let checkout = live_mut(s)
            .app
            .remote
            .saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap();
        checkout.thread.provider = VmProvider::Codex;
        checkout.root = None;
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    assert_eq!(
        l.app.remote.saved.checkouts["checkout-example"]
            .thread
            .provider,
        VmProvider::Codex,
        "Boat Codex creation keeps Codex when the native checkout has no root"
    );
    assert_eq!(l.app.sessions.len(), before);
}

#[test]
fn runner_checkout_does_not_override_a_displayed_codex_thread() {
    use caelum_core::application::Provider;
    use caelum_core::remote::VmProvider;

    let mut rt = design_runtime("", (1280.0, 1000.0));
    rt.update(|s, _| crate::remote::scene(s, "remote-runner"));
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
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    let opened = l.app.selected.unwrap();
    assert_eq!(
        l.app.sessions[opened].scope.project, "boat://checkout/checkout-example",
        "the runner flag does not force the OpenCode lane"
    );
    assert_eq!(l.app.sessions[opened].scope.provider, Provider::Codex);
}

#[test]
fn native_wait_keeps_the_displayed_provider_through_restore() {
    use caelum_core::application::Provider;
    use caelum_core::remote::VmProvider;

    let mut rt = design_runtime("", (1280.0, 1000.0));
    rt.update(|s, _| crate::remote::scene(s, "remote-runner"));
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
        let l = live_mut(s);
        l.app
            .check_vm_destination("checkout-example", "/projects/caelum".into());
        let machine = l.app.remote.inventory.as_ref().unwrap().machines[0].clone();
        let checkout = l
            .app
            .remote
            .saved
            .checkouts
            .get_mut("checkout-example")
            .unwrap();
        checkout.phase = caelum_core::remote::Phase::Ready {
            machine,
            branch: "feat/remote-checkout".into(),
        };
        checkout.root = Some("/home/user/project".into());
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "thread-tabs-new");
    assert_eq!(
        live(&rt.state).panels.screen,
        crate::panels::Screen::Remote,
        "an unready native open waits on the same remote thread"
    );

    rt.update(|s, _| {
        live_mut(s).app.dismiss_vm_destination("checkout-example");
    });
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    let restored = l.app.selected.expect("the wait opens once ready");
    assert_eq!(
        l.app.sessions[restored].scope.project, "boat://checkout/checkout-example",
        "the runner flag does not switch a displayed Codex retry to OpenCode"
    );
    assert_eq!(
        l.app.sessions[restored].scope.provider,
        Provider::Codex,
        "open_when_ready keeps the displayed provider"
    );
}

#[test]
fn new_tab_is_reachable_at_800_with_the_older_tab_and_draft_intact() {
    let mut rt = live_runtime_size((800.0, 620.0));
    click(&mut rt, "live-session-1");
    fill(&mut rt, "live-draft-1", "Older tab draft stays");
    rt.update(|s, _| {
        live_mut(s).app.sessions[1].remote_id = Some("older-opencode".into());
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    let fresh = l.app.selected.unwrap();
    assert_ne!(fresh, 1);
    assert!(tab(&rt, 1).is_some());
    let opened = tab(&rt, fresh).expect("new tab is mounted at 800");
    assert!(opened.visible[2] > 0.0 && opened.visible[3] > 0.0);
    assert_eq!(l.drafts[1].text, "Older tab draft stays");
}

#[test]
fn a_secondary_split_opens_the_new_thread_in_the_focused_primary_editor() {
    use caelum_core::application::Provider;

    for click_plus in [true, false] {
        let mut rt = live_runtime_size((1280.0, 1000.0));
        rt.update(|s, _| {
            live_mut(s).app.sessions[1].remote_id = Some("split-opencode".into());
        });
        rt.update(|s, _| {
            crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical)
        });
        advance(&mut rt, 0.2);
        assert_eq!(
            live(&rt.state).split.active,
            crate::split::ActivePane::Secondary
        );

        if click_plus {
            click(&mut rt, "thread-tabs-new");
        } else {
            key(
                &mut rt,
                Key::Command('n'),
                Mods {
                    cmd: true,
                    ..Default::default()
                },
            );
        }
        advance(&mut rt, 0.2);
        let l = live(&rt.state);
        let fresh = l.app.selected.unwrap();
        assert_ne!(fresh, 1);
        assert_eq!(
            l.split.active,
            crate::split::ActivePane::Primary,
            "the newly opened primary editor takes focus"
        );
        assert_eq!(
            l.split.visible_secondary(),
            Some(&crate::split::SecondaryPane::Session(1)),
            "the split keeps its old secondary pane"
        );
        assert_eq!(
            l.app.sessions[fresh].scope.provider,
            Provider::OpenCode,
            "the focused secondary conversation's provider is used"
        );
        assert!(l.drafts[fresh].focused);
    }
}

#[test]
fn titlebar_history_and_rail_visibility_follow_the_outer_window() {
    assert!(!crate::ui::rail::visible(1039.0));
    assert!(crate::ui::rail::visible(1040.0));
    assert!(crate::ui::rail::visible(1060.0));

    let mut narrow = live_runtime_size((800.0, 620.0));
    assert!(narrow.find("activity-rail").is_none());
    for key in [
        "workspace-titlebar",
        "rail-back",
        "rail-forward",
        "sidebar-toggle",
    ] {
        assert!(narrow.find(key).is_some(), "{key} stays reachable at 800");
    }
    reveal(&mut narrow, "live-session-1");
    click(&mut narrow, "live-session-1");
    reveal(&mut narrow, "live-session-2");
    click(&mut narrow, "live-session-2");
    click(&mut narrow, "rail-back");
    assert_eq!(live(&narrow.state).app.selected, Some(1));
    assert!(live(&narrow.state).panels.history.can_go_back());
    advance(&mut narrow, 0.35);
    click(&mut narrow, "rail-back");
    assert_eq!(live(&narrow.state).app.selected, Some(0));
    advance(&mut narrow, 0.35);
    click(&mut narrow, "rail-forward");
    assert_eq!(
        live(&narrow.state).app.selected,
        Some(1),
        "back kept the forward branch"
    );

    let wide = live_runtime_size((1039.0, 800.0));
    assert!(wide.find("activity-rail").is_none());
    let mut wide = wide;
    wide.set_viewport((1040.0, 800.0), 1.0);
    for _ in 0..4 {
        wide.frame(1.0 / 60.0);
    }
    let rail = element(&wide, "activity-rail");
    let divider = element(&wide, "activity-rail-divider");
    assert!(
        rail.rect[2] >= 43.0,
        "exactly 1040 outer points shows the rail"
    );
    assert!(
        divider.rect[1] >= element(&wide, "workspace-titlebar").rect[3] - 1.0,
        "rail divider starts below the titlebar and traffic lights"
    );
}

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
        let mut rt = design_runtime("remote-model-draft", size);
        let old = live(&rt.state).app.remote.saved.checkouts["checkout-example"]
            .thread
            .editor_key("checkout-example")
            .to_owned();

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
        assert_eq!(l.panels.screen, crate::panels::Screen::Remote, "{size:?}");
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
            crate::panels::Screen::Remote,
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
        assert_eq!(l.panels.screen, crate::panels::Screen::Remote, "{size:?}");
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
    assert!(!live(&rt.state).panels.history.can_go_back());

    click(&mut rt, "nav-overview");
    assert_eq!(
        live(&rt.state).panels.screen,
        crate::panels::Screen::Overview
    );
    rt.update(|s, _| live_mut(s).app.select(2));
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).app.selected, Some(2));
    assert!(!live(&rt.state).panels.history.can_go_back());
}

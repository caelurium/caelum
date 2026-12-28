mod history;
mod projects;
mod sections;

use super::*;
use crate::live::{live, live_mut};

#[test]
fn holding_control_previews_recent_threads_before_committing_or_cancelling() {
    use crate::ui::tabs::recent::modifiers;
    let mut rt = design_runtime("thread-tabs", (800., 620.));
    fill(&mut rt, "live-draft-0", "Keep my draft");
    click(&mut rt, "t-local-4");
    let ctrl = Mods {
        ctrl: true,
        ..Default::default()
    };
    rt.update(|s, tx| modifiers(s, ctrl, tx));
    key(&mut rt, Key::Tab, ctrl);
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).app.selected, Some(4));
    assert!(element(&rt, "recent-local-0").item_selected);
    assert!(rt.find("recent-local-8").is_none() && rt.find("recent-local-9").is_none());
    let list = element(&rt, "recent-threads");
    assert_eq!(list.rect, list.visible);
    assert!(
        element(&rt, "recent-local-3")
            .description
            .unwrap()
            .contains("Unread")
    );
    key(&mut rt, Key::Tab, ctrl);
    assert!(!element(&rt, "recent-local-0").item_selected);
    key(
        &mut rt,
        Key::Tab,
        Mods {
            shift: true,
            ..ctrl
        },
    );
    assert!(element(&rt, "recent-local-0").item_selected);
    key(&mut rt, Key::Escape, ctrl);
    rt.update(|s, tx| modifiers(s, Mods::default(), tx));
    assert_eq!(live(&rt.state).app.selected, Some(4));
    assert!(live(&rt.state).app.sessions[3].unread);
    rt.update(|s, tx| modifiers(s, ctrl, tx));
    key(&mut rt, Key::Tab, ctrl);
    rt.update(|s, tx| modifiers(s, Mods::default(), tx));
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert_eq!(live(&rt.state).drafts[0].text, "Keep my draft");
    assert!(rt.find("recent-threads").is_none());
}

fn tab(rt: &Runtime<Workspace>, slot: usize) -> Option<ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(&format!("t-local-{slot}")))
}

pub(super) fn preview_text(rt: &Runtime<Workspace>) -> String {
    let preview = element(rt, "thread-preview");
    assert!(preview.visible[2] >= preview.rect[2] - 1.);
    assert!(preview.visible[3] >= preview.rect[3] - 1.);
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.path.starts_with(&preview.path))
        .filter_map(|e| e.text)
        .collect::<Vec<_>>()
        .join("\n")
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
fn tabs_keep_project_badges_and_preview_the_other_checkout_without_switching() {
    let mut rt = design_runtime("session-feed", (1280., 1000.));
    let title = "Keep keyboard focus in the editor when switching between open projects";
    rt.update(|s, _| {
        let session = &mut live_mut(s).app.sessions[3];
        session.title = title.into();
        session.conversation.history(
            caelum_core::application::Provider::OpenCode,
            &[
                serde_json::json!({"id":"reply","type":"assistant","content":[
                    {"type":"text","text":"The editor keeps its **selection**."}
                ]}),
            ],
            false,
        );
        crate::live::select_session(s, 3);
    });
    advance(&mut rt, 0.4);
    click(&mut rt, "t-local-0");
    rt.pointer_move(600., 200.);
    advance(&mut rt, 0.4);
    let marker = |parent: &str, key: &str| {
        let path = element(&rt, parent).path;
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.path.starts_with(&path) && e.key.as_deref() == Some(key))
            .unwrap()
    };
    for (name, letters) in [
        ("rune", Some("RU")),
        ("tools", Some("DT")),
        ("caelum", None),
        ("website", None),
    ] {
        let tile = marker(
            &format!("thread-group-project-/projects/{name}"),
            "project-marker",
        );
        assert_eq!(tile.rect[2..], [20., 20.]);
        assert_eq!(tile.radius, 5.);
        assert_eq!(tile.fill.a > 0., letters.is_some());
        let mark = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.path.starts_with(&tile.path) && e.role == "image");
        assert_eq!(mark.as_ref().and_then(|e| e.label.as_deref()), letters);
        if let Some(mark) = mark {
            assert_eq!(mark.visible[2..], mark.rect[2..]);
        }
    }
    assert_ne!(
        marker("t-local-3", "project-badge").fill,
        marker("t-local-0", "project-badge").fill
    );
    let inactive = tab(&rt, 3).unwrap();
    assert!(tab(&rt, 0).unwrap().rect[2] > inactive.rect[2]);
    assert!(rt.find("thread-switcher-trigger").is_none());
    rt.pointer_move(inactive.rect[0] + 36., inactive.rect[1] + 12.);
    advance(&mut rt, 0.1);
    assert!(rt.find("thread-preview").is_none());
    advance(&mut rt, 1.);
    let help = preview_text(&rt);
    for value in [
        title,
        "rune",
        "fix/editor-focus",
        "Codex",
        "The editor keeps its selection.",
    ] {
        assert!(help.contains(value), "missing {value} in {help}");
    }
    assert_eq!(live(&rt.state).app.selected, Some(0));
    rt.update(|s, _| {
        let conversation = &mut live_mut(s).app.sessions[3].conversation;
        conversation.set_working(true);
        conversation.set_retrying(true);
    });
    advance(&mut rt, 0.2);
    let activity = preview_text(&rt);
    assert!(
        activity.contains("Retrying…") && !activity.contains("selection"),
        "{activity}"
    );
    rt.pointer_move(0., 0.);
    advance(&mut rt, 0.2);
    assert!(rt.find("thread-preview").is_none());
    rt.update(|s, _| live_mut(s).app.sessions[0].title = title.repeat(2));
    advance(&mut rt, 0.4);
    assert!(rt.find("thread-switcher-trigger").is_some());
    rt.update(|s, _| {
        let sessions = &mut live_mut(s).app.sessions;
        sessions[0].title = "Draft".into();
        sessions[3].title = "Focus".into();
    });
    advance(&mut rt, 0.5);
    assert!(rt.find("thread-switcher-trigger").is_none());
}

#[test]
fn crowded_tabs_reveal_selected_threads_and_switch_by_identity() {
    let mut rt = design_runtime("session-feed-many", (800.0, 620.0));
    for i in 1..18 {
        rt.update(|s, _| crate::live::select_session(s, i));
        advance(&mut rt, 0.1);
    }
    advance(&mut rt, 0.4);
    let active = tab(&rt, 17).unwrap();
    assert!(active.rect[2] > tab(&rt, 16).unwrap().rect[2]);
    assert!(
        active.rect[2] >= 132.0 && active.visible[2] >= active.rect[2] - 1.0,
        "{active:?}"
    );
    for key in ["thread-tabs-new", "thread-switcher-trigger"] {
        let e = element(&rt, key);
        assert!(
            e.visible[2] >= e.rect[2] - 1.0 && e.visible[2] >= 20.0,
            "{key}: {:?} visible {:?}, strip {:?}",
            e.rect,
            e.visible,
            element(&rt, "thread-tabs-bar").rect
        );
    }
    click(&mut rt, "thread-switcher-trigger");
    key(&mut rt, Key::End, Mods::default());
    advance(&mut rt, 0.4);
    let last = element(&rt, "thread-switcher-17");
    assert!(
        last.focused && last.visible[3] >= last.rect[3] - 1.0,
        "{last:?}"
    );
    key(&mut rt, Key::Home, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.4);
    assert_eq!(live(&rt.state).app.selected, Some(0));
    let first = tab(&rt, 0).unwrap();
    assert!(first.visible[2] >= first.rect[2] - 1.0);
    assert!(rt.find("thread-switcher-menu").is_none());
    assert!(element(&rt, "live-draft-0").focused);
    // Page past the overflow chevron to reach the next tab's close button.
    click(&mut rt, "overflow-end");
    advance(&mut rt, 0.4);
    let second = tab(&rt, 1).unwrap();
    assert!(second.visible[2] >= second.rect[2] - 1.0);
    close_tab(&mut rt, 1);
    assert!(tab(&rt, 1).is_none());
    assert_eq!(live(&rt.state).app.selected, Some(0));
}

#[test]
fn consecutive_closes_keep_the_next_close_button_under_the_pointer() {
    // Start on the active tab, on the tab before it, or on the tab after it.
    for selected in [3, 4, 0] {
        let mut rt = design_runtime("session-feed", (1280., 1000.));
        for index in [3, 4, 5, selected] {
            rt.update(|s, _| crate::live::select_session(s, index));
            advance(&mut rt, 0.3);
        }
        let [x, y, w, h] = tab(&rt, 3).unwrap().rect;
        let (x, y) = (x + w - 14., y + h / 2.);
        rt.pointer_move(x, y);
        for slot in [3, 4] {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            advance(&mut rt, 0.5);
            assert!(
                tab(&rt, slot).is_none(),
                "selected {selected}, closing {slot}"
            );
        }
        assert!(tab(&rt, 0).is_some() && tab(&rt, 5).is_some());
        rt.pointer_move(0., 0.);
        advance(&mut rt, 0.5);
        let (active, other) = if selected == 0 { (0, 5) } else { (5, 0) };
        assert_eq!(live(&rt.state).app.selected, Some(active));
        assert!(tab(&rt, active).unwrap().rect[2] > tab(&rt, other).unwrap().rect[2]);
    }
}

#[test]
fn dragging_the_wider_active_tab_keeps_its_identity_and_new_position() {
    let mut rt = design_runtime("session-feed", (1280., 1000.));
    for index in [3, 4] {
        rt.update(|s, _| crate::live::select_session(s, index));
        advance(&mut rt, 0.3);
    }
    let (x, y) = rt.find("t-local-4").unwrap();
    let left = tab(&rt, 0).unwrap().rect[0] + 16.;
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x - 20., y);
    advance(&mut rt, 0.1);
    rt.pointer_move(left, y);
    advance(&mut rt, 0.2);
    rt.pointer_up(left, y);
    advance(&mut rt, 0.5);
    let active = tab(&rt, 4).unwrap().rect;
    let next = tab(&rt, 0).unwrap().rect;
    assert!(active[0] + active[2] <= next[0] && active[2] > next[2]);
    assert_eq!(live(&rt.state).app.selected, Some(4));
    click(&mut rt, "t-local-0");
    advance(&mut rt, 0.5);
    assert_eq!(live(&rt.state).app.selected, Some(0));
    assert!(tab(&rt, 4).unwrap().rect[0] < tab(&rt, 0).unwrap().rect[0]);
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
    advance(&mut rt, 0.4);
    let first = element(&rt, "t-project-/project").rect[0];
    click(&mut rt, "live-session-2");
    advance(&mut rt, 0.4);
    // Adding another thread preserves the badge position and conversation order.
    assert_eq!(element(&rt, "t-project-/project").rect[0], first);
    let positions = [0, 1, 2].map(|i| tab(&rt, i).unwrap().rect[0]);
    assert!(positions[0] < positions[1] && positions[1] < positions[2]);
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
    let general = tab(&rt, slot).unwrap();
    rt.pointer_move(general.rect[0] + 32., general.rect[1] + 14.);
    advance(&mut rt, 1.);
    let help = preview_text(&rt);
    assert!(help.contains("\nChats · ") && !help.contains("/project"));
    assert!(
        element(&rt, "composer-project")
            .help
            .unwrap()
            .contains("No project")
    );
    rt.pointer_move(0., 0.);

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
    let empty = live(&rt.state).app.selected.unwrap();
    assert_ne!(empty, 0);
    assert_eq!(
        live(&rt.state).drafts[0].text,
        "Keep the Codex draft",
        "the displayed Codex draft is preserved"
    );

    // Repeating New on an empty editor only focuses it.
    advance(&mut rt, 0.1);
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    let fresh = l.app.selected.unwrap();
    assert_eq!(fresh, empty);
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
    rt.update(|s, _| live_mut(s).app.home_select_project("/project".into()));
    click(&mut rt, "nav-home");
    assert_eq!(live(&rt.state).panels.screen, crate::panels::Screen::Home);
    assert_eq!(element(&rt, "t-project-/project").expanded, Some(false));
    assert_eq!(live(&rt.state).app.open_tabs.len(), 2);
    assert!(rt.find("thread-tabs-new").is_some());
    assert!(
        rt.find("new-session").is_none(),
        "Home uses the existing titlebar plus instead of a second New trigger"
    );

    click(&mut rt, "t-project-/project");
    advance(&mut rt, 0.4);
    close_tab(&mut rt, 1);
    close_tab(&mut rt, 0);
    assert_eq!(live(&rt.state).panels.screen, crate::panels::Screen::Home);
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
        crate::panels::Screen::Conversation,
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
fn a_secondary_split_opens_the_new_thread_in_the_focused_editor() {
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
        let fresh = l.secondary_session().unwrap();
        assert_eq!(l.app.selected, Some(0));
        assert_ne!(fresh, 1);
        assert_eq!(l.split.active, crate::split::ActivePane::Secondary);
        assert_eq!(
            l.app.sessions[fresh].scope.provider,
            Provider::OpenCode,
            "the focused secondary conversation's provider is used"
        );
        assert!(l.drafts[fresh].focused);
    }
}

#[test]
fn titlebar_history_keeps_its_forward_branch_across_resizes() {
    let mut narrow = live_runtime_size((800.0, 620.0));
    assert!(narrow.find("activity-rail").is_none());
    for key in ["workspace-titlebar", "sidebar-toggle"] {
        assert!(narrow.find(key).is_some(), "{key} stays reachable at 800");
    }
    assert!(narrow.find("rail-back").is_none());
    assert!(narrow.find("rail-forward").is_none());
    reveal(&mut narrow, "live-session-1");
    click(&mut narrow, "live-session-1");
    assert!(element(&narrow, "rail-back").focusable);
    assert!(!element(&narrow, "rail-forward").focusable);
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

    narrow.set_viewport((1280.0, 800.0), 1.0);
    advance(&mut narrow, 0.35);
    click(&mut narrow, "rail-forward");
    assert_eq!(live(&narrow.state).app.selected, Some(2));
}

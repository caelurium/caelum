use super::*;
use crate::panels::Screen;
use caelum_core::application::{FeedSession, FeedSession::Local, Provider};

const PROJECTS: [usize; 5] = [0, 4, 3, 7, 6];
const CHATS: [usize; 2] = [8, 9];

fn command(rt: &mut Runtime<Workspace>, ch: char) {
    key(
        rt,
        Key::Command(ch),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(rt, 0.3);
}

fn strip(rt: &Runtime<Workspace>) -> Vec<usize> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "tab")
        .filter_map(|e| e.key?.strip_prefix("t-local-")?.parse().ok())
        .collect()
}

#[test]
fn switching_sections_preserves_the_interleaved_working_set_and_each_strip_order() {
    let mut rt = design_runtime("thread-tabs", (1512., 950.));
    let saved = [0, 4, 8, 3, 7, 9, 6].map(Local);
    assert_eq!(strip(&rt), PROJECTS);
    for _ in 0..2 {
        click(&mut rt, "nav-chats");
        advance(&mut rt, 0.3);
        assert_eq!(strip(&rt), CHATS);
        assert!(rt.find("thread-switcher-trigger").is_none());
        assert_eq!(live(&rt.state).app.open_tabs, saved);
        click(&mut rt, "nav-chats");
        advance(&mut rt, 0.3);
        assert_eq!(strip(&rt), PROJECTS);
        assert_eq!(live(&rt.state).app.open_tabs, saved);
    }
    assert_eq!(live(&rt.state).app.snapshot().open_tabs, saved);
}

#[test]
fn shortcuts_wrap_within_each_section_and_skip_recent_tabs_from_the_other_one() {
    let mut rt = design_runtime("thread-tabs", (800., 620.));
    for (ch, expected) in [('5', 6), (']', 0), ('[', 6), ('3', 3), ('6', 3)] {
        command(&mut rt, ch);
        assert_eq!(live(&rt.state).app.selected, Some(expected));
        let selected = tab(&rt, expected).unwrap();
        assert!(selected.visible[2] >= selected.rect[2] - 1.);
    }
    click(&mut rt, "nav-chats");
    let ctrl = Mods {
        ctrl: true,
        ..Default::default()
    };
    key(&mut rt, Key::Tab, ctrl);
    assert_eq!(live(&rt.state).app.selected, Some(9));
    for (ch, expected) in [('1', 8), ('[', 9), (']', 8), ('2', 9), ('3', 9)] {
        command(&mut rt, ch);
        assert_eq!(live(&rt.state).app.selected, Some(expected));
    }
    click(&mut rt, "nav-chats");
    key(&mut rt, Key::Tab, ctrl);
    assert_eq!(live(&rt.state).app.selected, Some(6));
}

#[test]
fn close_uses_the_next_visible_neighbor_then_returns_to_general_home() {
    let mut rt = design_runtime("thread-tabs", (800., 620.));
    click(&mut rt, "nav-chats");
    command(&mut rt, '1');
    command(&mut rt, 'w');
    assert_eq!(live(&rt.state).app.selected, Some(9));
    assert!(element(&rt, "live-draft-9").focused);
    assert_eq!(strip(&rt), [9]);
    assert_eq!(
        element(&rt, "thread-project").text.as_deref(),
        Some("Chats")
    );
    assert!(rt.find("thread-switcher-trigger").is_none());
    command(&mut rt, 'w');
    for ch in ['1', '[', ']'] {
        command(&mut rt, ch);
    }
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Home);
    assert_eq!(l.app.selected, None);
    assert_eq!(l.app.open_tabs, PROJECTS.map(Local));
    assert!(strip(&rt).is_empty());
    assert!(element(&rt, "home-draft").focused);
    click(&mut rt, "thread-tabs-new");
    let fresh = live(&rt.state).app.selected.unwrap();
    assert!(live(&rt.state).app.sessions[fresh].unbound);
    assert_eq!(strip(&rt), [fresh]);
    // Even an untouched New chat remains open while working in Projects.
    click(&mut rt, "nav-chats");
    assert!(live(&rt.state).app.open_tabs.contains(&Local(fresh)));
    assert_eq!(strip(&rt), PROJECTS);
    click(&mut rt, "nav-chats");
    assert_eq!(live(&rt.state).app.selected, Some(fresh));
}

#[test]
fn closing_project_tabs_skips_interleaved_chats_in_both_directions() {
    let mut rt = design_runtime("thread-tabs", (1512., 950.));
    command(&mut rt, '2');
    close_tab(&mut rt, 4);
    assert_eq!(live(&rt.state).app.selected, Some(3));
    command(&mut rt, '4');
    command(&mut rt, 'w');
    assert_eq!(live(&rt.state).app.selected, Some(7));
    assert_eq!(strip(&rt), [0, 3, 7]);
    click(&mut rt, "nav-chats");
    assert_eq!(strip(&rt), CHATS);
    assert_eq!(live(&rt.state).app.open_tabs, [0, 8, 3, 7, 9].map(Local));
}

#[test]
fn home_destination_overrides_the_previous_conversation_and_drives_new_thread() {
    let mut rt = design_runtime("thread-tabs", (800., 620.));
    click(&mut rt, "nav-home");
    // Restoring a session behind Home must not give it a selected tab.
    rt.update(|s, _| live_mut(s).app.select(4));
    advance(&mut rt, 0.3);
    assert_eq!(strip(&rt), CHATS);
    command(&mut rt, '[');
    assert_eq!(live(&rt.state).app.selected, Some(9));
    click(&mut rt, "nav-home");
    rt.update(|s, _| live_mut(s).app.home_select_project("/projects/rune".into()));
    advance(&mut rt, 0.3);
    assert_eq!(strip(&rt), PROJECTS);
    assert!(
        PROJECTS
            .iter()
            .all(|&i| !tab(&rt, i).unwrap().item_selected)
    );
    command(&mut rt, ']');
    assert_eq!(live(&rt.state).app.selected, Some(0));
    click(&mut rt, "nav-home");
    click(&mut rt, "thread-tabs-new");
    let app = &live(&rt.state).app;
    assert_eq!(
        app.sessions[app.selected.unwrap()].scope.project,
        "/projects/rune"
    );
    assert!(
        CHATS
            .iter()
            .all(|&i| tab(&rt, i).is_none() && app.open_tabs.contains(&Local(i)))
    );
}

#[test]
fn hidden_chat_does_not_reserve_attach_or_displace_the_lone_project_tab() {
    let mut rt = design_runtime("session-feed-colours", (800., 620.));
    let room = element(&rt, "workspace-titlebar-tabs").rect[2];
    click(&mut rt, "nav-chats");
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.4);
    assert_eq!(element(&rt, "workspace-titlebar-tabs").rect[2], room);
    assert_eq!(
        element(&rt, "thread-project").text.as_deref(),
        Some("caelum")
    );
    assert!(rt.find("thread-switcher-trigger").is_none());
    rt.update(|s, _| {
        live_mut(s)
            .app
            .home_select_project("/projects/caelum".into())
    });
    close_tab(&mut rt, 0);
    assert_eq!(live(&rt.state).panels.screen, Screen::Home);
    assert_eq!(live(&rt.state).app.open_tabs, [Local(8)]);
    assert!(strip(&rt).is_empty());
    assert!(rt.find("thread-switcher-trigger").is_none());
}

#[test]
fn project_groups_and_pins_stay_out_of_chat_drag_and_drop() {
    let mut rt = design_runtime("thread-tabs", (1512., 950.));
    rt.update(|s, _| crate::live::select_session(s, 1));
    advance(&mut rt, 0.4);
    let rune = "t-project-/projects/rune";
    secondary(&mut rt, rune);
    choose_context(&mut rt, "Pin project");
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.4);
    assert!(rt.find("project-pins").is_none());
    assert!(rt.find("thread-switcher-trigger").is_none());
    assert_eq!(strip(&rt), CHATS);
    let (x, y) = rt.find("t-local-9").unwrap();
    let left = tab(&rt, 8).unwrap().rect[0] + 8.;
    rt.pointer_down(x, y);
    rt.pointer_move(x - 20., y);
    rt.pointer_move(left, y);
    rt.pointer_up(left, y);
    advance(&mut rt, 0.4);
    assert_eq!(strip(&rt), [9, 8]);
    assert_eq!(live(&rt.state).app.selected, Some(9));
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.4);
    assert_eq!(strip(&rt), [0, 1]);
    click(&mut rt, rune);
    assert_eq!(live(&rt.state).app.selected, Some(3));
    secondary(&mut rt, rune);
    choose_context(&mut rt, "Unpin project");
    click(&mut rt, "nav-chats");
    assert_eq!(strip(&rt), [9, 8]);
    close_tab(&mut rt, 8);
    assert_eq!(strip(&rt), [9]);
    assert_eq!(live(&rt.state).app.selected, Some(9));
}

#[test]
fn chat_overflow_reveals_the_ninth_chat_and_numbers_only_chat_rows() {
    let mut rt = design_runtime("thread-tabs", (800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        for n in 3..=9 {
            let i = l.app.new_general_session(Provider::Codex);
            l.app.sessions[i].title = format!("Chat {n}");
            l.sync_tabs();
        }
        l.sync_editors();
    });
    advance(&mut rt, 0.4);
    command(&mut rt, '1');
    command(&mut rt, '9');
    assert_eq!(live(&rt.state).app.selected, Some(16));
    let last = tab(&rt, 16).unwrap();
    assert!(last.visible[2] >= last.rect[2] - 1.);
    click(&mut rt, "thread-switcher-trigger");
    let row = element(&rt, "thread-switcher-8");
    assert_eq!(row.label.as_deref(), Some("Chat 9"));
    assert!(rt.find("thread-switcher-9").is_none());
    assert!(rt.elements().iter().any(|e| e.path.starts_with(&row.path)
        && e.text.as_deref() == Some(crate::ui::shortcut("⌘9").as_ref())));
    command(&mut rt, '1');
    assert_eq!(live(&rt.state).app.selected, Some(8));
    assert!(rt.find("thread-switcher-menu").is_none());
}

#[test]
fn attaching_a_chat_moves_its_existing_tab_into_the_project_group() {
    use crate::ui::tabs::recent::modifiers;

    let mut rt = design_runtime("thread-tabs", (1280., 900.));
    click(&mut rt, "nav-chats");
    command(&mut rt, '1');
    fill(&mut rt, "live-draft-8", "Keep the workshop notes");
    let ctrl = Mods {
        ctrl: true,
        ..Default::default()
    };
    rt.update(|s, tx| modifiers(s, ctrl, tx));
    key(&mut rt, Key::Tab, ctrl);
    advance(&mut rt, 0.3);
    assert!(element(&rt, "recent-local-9").item_selected);
    assert!(rt.find("recent-local-0").is_none());
    rt.update(|s, _| {
        assert!(
            live_mut(s)
                .app
                .attach_to_project(8, "/projects/caelum".into())
        );
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("recent-threads").is_none());
    rt.update(|s, tx| modifiers(s, Mods::default(), tx));
    assert_eq!(strip(&rt), [0, 8]);
    assert!(tab(&rt, 8).unwrap().item_selected);
    assert_eq!(live(&rt.state).drafts[8].text, "Keep the workshop notes");
    click(&mut rt, "nav-chats");
    assert_eq!(strip(&rt), [9]);
    click(&mut rt, "nav-chats");
    assert_eq!(strip(&rt), [0, 8]);
    assert_eq!(
        live(&rt.state).app.open_tabs,
        [0, 8, 4, 3, 7, 9, 6].map(Local)
    );
}

#[test]
fn managed_vm_threads_belong_to_projects_and_do_not_follow_a_chat_home() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    let vm = live(&rt.state).app.selected_tab().unwrap();
    assert!(matches!(vm, FeedSession::Vm(_)));
    let vm_tab = "t-vm-16-checkout-example-checkout-example";
    assert!(element(&rt, vm_tab).item_selected);
    rt.update(|s, _| crate::live::new_general_session(s));
    advance(&mut rt, 0.3);
    let chat = live(&rt.state).app.selected.unwrap();
    assert_eq!(strip(&rt), [chat]);
    assert!(rt.find(vm_tab).is_none());
    assert!(live(&rt.state).app.open_tabs.contains(&vm));
    click(&mut rt, "nav-home");
    assert!(rt.find(vm_tab).is_none());
    rt.update(|s, _| crate::live::select_feed(s, &vm));
    advance(&mut rt, 0.3);
    assert!(element(&rt, vm_tab).item_selected);
    assert!(tab(&rt, chat).is_none());
    assert!(live(&rt.state).app.open_tabs.contains(&Local(chat)));
}

#[test]
fn mixed_split_plus_uses_the_focused_chat_and_narrowing_restores_the_primary_strip() {
    let mut rt = design_runtime("thread-tabs", (1280., 900.));
    rt.update(|s, _| crate::split::open_session(s, 8, crate::split::SplitOrientation::Vertical));
    advance(&mut rt, 0.3);
    assert!(rt.find("thread-tabs-bar").is_none());
    click(&mut rt, "thread-tabs-new");
    let l = live(&rt.state);
    let secondary = l.secondary_session().unwrap();
    assert_ne!(secondary, 8);
    assert!(l.app.sessions[secondary].unbound);
    assert_eq!(l.app.selected, Some(0));
    rt.set_viewport((800., 620.), 1.);
    advance(&mut rt, 0.4);
    assert_eq!(strip(&rt), PROJECTS);
    command(&mut rt, '3');
    assert_eq!(live(&rt.state).app.selected, Some(3));
    rt.set_viewport((1280., 900.), 1.);
    advance(&mut rt, 0.4);
    assert_eq!(live(&rt.state).secondary_session(), Some(secondary));
    command(&mut rt, 'w');
    assert_eq!(live(&rt.state).secondary_session(), Some(8));
    command(&mut rt, 'w');
    assert_eq!(strip(&rt), PROJECTS);
    assert_eq!(
        live(&rt.state).app.open_tabs,
        [0, 4, 8, 3, 7, 9, 6].map(Local)
    );
}

use super::*;
use crate::live::{live, live_mut};

const SINGULARITY: &str = "thread-group-project-/projects/singularity";
const GLANCE: &str = "thread-group-project-/projects/glance";
const RUNE: &str = "thread-group-project-/projects/rune";
const SITE: &str = "thread-group-project-/projects/website";
const CAELUM: &str = "thread-group-project-/projects/caelum";

fn y(rt: &Runtime<Workspace>, key: &str) -> f32 {
    element(rt, key).rect[1]
}

fn drag_to(rt: &mut Runtime<Workspace>, source: &str, target: &str) -> (f32, f32) {
    let (x, start) = rt.find(source).unwrap();
    let (_, end) = rt.find(target).unwrap();
    rt.pointer_move(x, start);
    rt.pointer_down(x, start);
    rt.pointer_move(x, end);
    advance(rt, 0.1);
    (x, end)
}

#[test]
fn option_click_isolates_then_reopens_projects_without_changing_the_active_chat() {
    let mut rt = design_runtime("session-feed-colours", (1280., 1000.));
    click(&mut rt, RUNE);
    rt.physical_input(rune::PhysicalInput::Modifiers(Mods {
        alt: true,
        ..Default::default()
    }));
    for expand_all in [false, true] {
        click(&mut rt, RUNE);
        advance(&mut rt, 0.4);
        assert_eq!(element(&rt, RUNE).expanded, Some(true));
        assert!(rt.find("live-session-3").is_some());
        for key in [SINGULARITY, CAELUM, GLANCE, SITE] {
            assert_eq!(element(&rt, key).expanded, Some(expand_all), "{key}");
        }
        assert_eq!(live(&rt.state).app.selected, Some(0));
        assert!(live(&rt.state).app.preferences.project_order.is_empty());
    }
}

#[test]
fn new_activity_waits_for_pointer_or_keyboard_navigation_to_finish() {
    for keyboard in [false, true] {
        let mut rt = design_runtime("session-feed", (1280., 1000.));
        let target = "live-session-0";
        let (x, y0) = rt.find(target).unwrap();
        if keyboard {
            rt.update(|_, tx| tx.focus(target, true));
        } else {
            rt.pointer_move(x, y0);
        }
        advance(&mut rt, 0.3);
        let before = y(&rt, target);
        assert!(y(&rt, RUNE) < before && y(&rt, "live-session-2") > before);
        rt.update(|s, _| {
            let session = &mut live_mut(s).app.sessions[2];
            session.last_activity = Some(1_900_000_000_000);
            session.conversation.set_working(true);
        });
        advance(&mut rt, 0.4);
        assert_eq!(y(&rt, target), before);
        assert!(y(&rt, "live-session-2") > before);
        assert!(
            element(&rt, "live-session-2")
                .description
                .unwrap()
                .contains("Working")
        );
        if keyboard {
            rt.update(|_, tx| tx.focus("live-draft-0", true));
        } else {
            rt.pointer_move(900., 600.);
        }
        advance(&mut rt, 0.5);
        assert!(y(&rt, "live-session-2") < y(&rt, target) && y(&rt, target) < y(&rt, RUNE));
    }
}

#[test]
fn a_recent_reply_stays_in_its_time_group_until_navigation_ends() {
    let mut rt = design_runtime("session-feed-current", (800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[2].last_activity = Some(l.feed.displayed_at() - 86_400_000);
    });
    advance(&mut rt, 0.3);
    let (x, y0) = rt.find("live-session-2").unwrap();
    rt.pointer_move(x, y0);
    advance(&mut rt, 0.3);
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[2].last_activity = Some(l.feed.displayed_at());
    });
    advance(&mut rt, 0.3);
    assert!(y(&rt, "thread-group-yesterday") < y(&rt, "live-session-2"));
    rt.pointer_move(700., 500.);
    advance(&mut rt, 0.3);
    assert!(rt.find("thread-group-yesterday").is_none());
    assert!(y(&rt, "live-session-2") < y(&rt, "live-session-0"));
}

#[test]
fn dragging_folded_and_expanded_groups_moves_the_whole_section_only_on_drop() {
    let mut rt = design_runtime("session-feed-colours", (800., 620.));
    fill(&mut rt, "live-draft-0", "Keep this draft");
    click(&mut rt, RUNE);
    advance(&mut rt, 0.3);
    let (x, end) = drag_to(&mut rt, RUNE, GLANCE);
    assert!(y(&rt, GLANCE) < y(&rt, RUNE));
    let line = element(&rt, "project-drop-line");
    assert!(line.visible[2] > 150. && (line.rect[1] - y(&rt, GLANCE)).abs() < 3.);
    rt.pointer_up(x, end);
    advance(&mut rt, 0.4);
    assert!(rt.find("project-drop-line").is_none());
    assert!(y(&rt, RUNE) < y(&rt, GLANCE) && y(&rt, GLANCE) < y(&rt, SINGULARITY));
    assert_eq!(element(&rt, RUNE).expanded, Some(false));
    assert!(rt.find("live-session-3").is_none());
    let (x, end) = drag_to(&mut rt, GLANCE, SINGULARITY);
    rt.pointer_up(x, end);
    advance(&mut rt, 0.4);
    assert!(y(&rt, SINGULARITY) < y(&rt, GLANCE) && y(&rt, GLANCE) < y(&rt, "live-session-6"));
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.drafts[0].text, "Keep this draft");
    assert_eq!(l.app.projects[0].path, "/projects/rune");
    click(&mut rt, "open-launcher");
    assert!(y(&rt, &launch_key("/projects/rune")) < y(&rt, &launch_key("/projects/glance")));
}

#[test]
fn closing_a_folded_project_from_the_sidebar_keeps_the_active_draft() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    fill(&mut rt, "live-draft-0", "Keep this draft");
    let close = format!("close-{RUNE}");
    assert!(element(&rt, &close).opacity < 0.01);
    click(&mut rt, RUNE);
    advance(&mut rt, 0.3);
    assert!(element(&rt, &close).opacity > 0.99);
    click(&mut rt, &close);
    advance(&mut rt, 0.3);
    assert!(rt.find(RUNE).is_none());
    let l = live(&rt.state);
    assert!(!l.app.project_is_open("/projects/rune"));
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.drafts[0].text, "Keep this draft");
    assert!(!l.app.sessions[3].archived());
}

#[test]
fn the_only_visible_project_heading_can_close_its_group_including_pins() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        for i in [1, 3, 4, 5] {
            app.toggle_pin(i);
        }
    });
    advance(&mut rt, 0.3);
    reveal(&mut rt, CAELUM);
    secondary(&mut rt, CAELUM);
    choose_context(&mut rt, "Close project");
    assert!(rt.find(CAELUM).is_none());
    assert!(rt.find("live-session-1").is_none());
    assert!(rt.find("live-session-3").is_some());
    let app = &live(&rt.state).app;
    assert!(app.sessions[1].pinned);
    assert_ne!(app.selected, Some(0));
}

#[test]
fn closing_the_current_project_from_a_worktree_closes_its_parent_folder() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    let worktree = "/worktrees/rune/key-navigation";
    rt.update(|s, _| {
        live_mut(s).app.preferences.session_scope = SessionScope::CurrentProject;
        crate::checkouts::select(s, worktree);
    });
    advance(&mut rt, 0.3);
    assert_eq!(
        element(&rt, "sidebar-project-name").text.as_deref(),
        Some("rune")
    );
    secondary(&mut rt, "open-launcher");
    choose_context(&mut rt, "Close project");
    let app = &live(&rt.state).app;
    assert!(!app.project_is_open(worktree));
    assert!(!app.project_is_open("/projects/rune"));
    assert!(app.project_is_open("/projects/caelum"));
}

#[test]
fn the_last_project_can_be_closed_from_the_picker_without_a_group_heading() {
    let mut rt = live_runtime_size((800., 620.));
    assert!(rt.find("thread-group-project-/project").is_none());
    click(&mut rt, "open-launcher");
    let project = launch_key("/project");
    let close = format!("close-{project}");
    rt.update(|_, tx| tx.focus(&project, true));
    key(&mut rt, Key::Tab, Mods::default());
    advance(&mut rt, 0.3);
    assert!(element(&rt, &close).focused);
    assert!(element(&rt, &close).opacity > 0.99);
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    advance(&mut rt, 0.3);
    assert!(live(&rt.state).app.projects.is_empty());
    assert!(rt.find("project-picker").is_none());
    assert!(rt.find("welcome-open").is_some());
}

#[test]
fn standalone_ssh_can_move_alongside_a_single_local_project() {
    use caelum_core::application::{Provider, Scope};

    let mut rt = design_runtime("session-feed-colours", (1280., 1000.));
    rt.update(|s, _| {
        live_mut(s)
            .app
            .projects
            .retain(|p| p.path == "/projects/caelum");
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("thread-group-project-").is_none());
    assert!(rt.find(CAELUM).is_none());

    let app = &mut live_mut(&mut rt.state).app;
    let machine = app
        .save_ssh_machine(None, "build-box", "dev@build-box", None)
        .unwrap();
    let id = app
        .register_ssh_checkout(&machine, "/srv/work", Provider::Codex)
        .unwrap();
    let path = caelum_core::remote::native::project_key(&id);
    let remote = format!("thread-group-project-{machine}");
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.new_session(Scope {
            project: path.clone(),
            provider: Provider::Codex,
        });
        l.app.select(0);
        l.sync_editors();
    });
    advance(&mut rt, 0.4);
    assert!(y(&rt, CAELUM) < y(&rt, &remote));
    assert!(
        element(&rt, &remote)
            .help
            .unwrap()
            .starts_with("SSH · dev@build-box\n")
    );
    secondary(&mut rt, &remote);
    assert!(!context_item(&rt, "Move project down").focusable);
    assert!(rt.find(&format!("close-{remote}")).is_none());
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Close project"))
    );
    choose_context(&mut rt, "Move project up");
    assert!(y(&rt, &remote) < y(&rt, CAELUM));
    let app = &mut live_mut(&mut rt.state).app;
    assert_eq!(app.projects.len(), 1);
    assert_eq!(app.selected, Some(0));
    app.forget_ssh_machine(&machine).unwrap();
    assert_eq!(app.preferences.project_order, ["/projects/caelum"]);
}

#[test]
fn standalone_ssh_checkouts_fold_together_and_keep_their_session_locations() {
    let mut rt = design_runtime("empty", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-sidebar"));
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    let machine = l
        .app
        .remote
        .saved
        .ssh_machines
        .keys()
        .next()
        .unwrap()
        .clone();
    let heading = format!("thread-group-project-{machine}");
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| !e.exiting && e.label.as_deref() == Some("build-box threads"))
            .count(),
        1
    );
    assert_eq!(
        element(&rt, &heading).description.as_deref(),
        Some("3 threads")
    );
    for (index, root) in [
        (3, "/srv/caelum"),
        (4, "/work/navigation"),
        (5, "/work/search"),
    ] {
        let session = &l.app.sessions[index];
        assert_eq!(
            crate::checkouts::session_location(l, session),
            format!("build-box · {root}")
        );
        assert!(
            element(&rt, &format!("live-session-{index}"))
                .description
                .unwrap()
                .contains(root)
        );
        assert!(!row_text(&rt, index, root.rsplit('/').next().unwrap()).text_cut);
    }
    click_row(&mut rt, "live-session-4");
    advance(&mut rt, 0.3);
    assert_current_project(&rt, "build-box", &machine);
    click(&mut rt, &heading);
    advance(&mut rt, 0.3);
    for index in 3..=5 {
        assert!(rt.find(&format!("live-session-{index}")).is_none());
    }
    assert!(rt.find("live-session-0").is_some());
    rt.update(|s, _| {
        live_mut(s)
            .app
            .save_ssh_machine(Some(&machine), "aegis", "dev@aegis", None)
            .unwrap();
    });
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, &heading).expanded, Some(false));
    assert_current_project(&rt, "aegis", &machine);
    click(&mut rt, &heading);
    click_row(&mut rt, "live-session-5");
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(5));
    assert_eq!(
        crate::checkouts::session_location(l, &l.app.sessions[5]),
        "aegis · /work/search"
    );
}

#[test]
fn identically_named_ssh_machines_have_distinct_headings_and_collapse_independently() {
    use caelum_core::application::{Provider, Scope};

    let mut rt = design_runtime("empty", (800., 620.));
    rt.update(|s, _| {
        s.inspector.set_open(false);
        let l = live_mut(s);
        for address in ["dev@one", "dev@two"] {
            let machine = l
                .app
                .save_ssh_machine(None, "aegis", address, Some(2222))
                .unwrap();
            let id = l
                .app
                .register_ssh_checkout(&machine, "/srv/caelum", Provider::Codex)
                .unwrap();
            l.app.new_background_session(Scope {
                project: caelum_core::remote::native::project_key(&id),
                provider: Provider::Codex,
            });
        }
        l.sync_editors();
    });
    advance(&mut rt, 0.3);
    let heading = |endpoint: &str| {
        let label = format!("aegis ({endpoint}:2222) threads");
        rt.elements()
            .into_iter()
            .find(|e| e.label.as_ref() == Some(&label))
            .unwrap()
            .key
            .unwrap()
    };
    let first = heading("dev@one");
    let second = heading("dev@two");
    click(&mut rt, &first);
    advance(&mut rt, 0.3);
    assert_eq!(element(&rt, &second).expanded, Some(true));
    assert!(rt.find("live-session-3").is_none());
    assert!(rt.find("live-session-4").is_some());
}

#[test]
fn a_refresh_cannot_move_the_drop_target_or_transfer_a_drag_to_another_project() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    let (x, end) = drag_to(&mut rt, SITE, RUNE);
    rt.update(|s, _| {
        live_mut(s).app.sessions[0].last_activity = Some(1_800_000_000_000);
    });
    advance(&mut rt, 0.4);
    assert!(y(&rt, RUNE) < y(&rt, CAELUM));
    rt.pointer_up(x, end);
    advance(&mut rt, 0.4);
    assert!(y(&rt, SITE) < y(&rt, RUNE) && y(&rt, RUNE) < y(&rt, CAELUM));

    let (x, end) = drag_to(&mut rt, SITE, RUNE);
    rt.update(|s, _| {
        live_mut(s).app.toggle_pin(4);
    });
    advance(&mut rt, 0.4);
    rt.pointer_up(x, end);
    advance(&mut rt, 0.4);
    assert!(rt.find("project-drop-line").is_none());
    assert!(rt.find(SITE).is_none());
    assert!(y(&rt, RUNE) < y(&rt, CAELUM));
    assert_eq!(
        live(&rt.state).app.preferences.project_order[0],
        "/projects/website"
    );
}

#[test]
fn the_entire_sticky_heading_accepts_a_drop_across_a_long_project() {
    let mut rt = design_runtime("session-feed-many", (800., 620.));
    reveal(&mut rt, "live-session-4");
    let (x, start) = rt.find(SITE).unwrap();
    let [_, top, _, height] = element(&rt, RUNE).rect;
    assert!((top - y(&rt, "sidebar-scroll")).abs() < 1.);
    // Drop on the lower half of the drawn heading, thousands of threads from its origin.
    let end = top + height - 5.;
    rt.pointer_down(x, start);
    rt.pointer_move(x, end);
    advance(&mut rt, 0.1);
    assert!(element(&rt, "project-drop-line").visible[2] > 150.);
    rt.pointer_up(x, end);
    advance(&mut rt, 0.4);
    assert!(y(&rt, SITE) < y(&rt, RUNE));
    assert!(element(&rt, SITE).visible[3] > 30.);

    let (x, end) = drag_to(&mut rt, SITE, RUNE);
    assert!(element(&rt, "project-drop-line").visible[2] > 150.);
    rt.pointer_up(x, end);
    advance(&mut rt, 0.4);
    assert!(y(&rt, RUNE) < y(&rt, SITE));
    assert!(element(&rt, SITE).visible[3] > 30.);
    assert_eq!(live(&rt.state).app.selected, Some(0));
}

#[test]
fn context_menu_follows_a_heading_moved_past_a_long_project() {
    let mut rt = design_runtime("session-feed-many", (800., 620.));
    reveal(&mut rt, SITE);
    for (action, before) in [("Move project up", true), ("Move project down", false)] {
        secondary(&mut rt, SITE);
        choose_context(&mut rt, action);
        let heading = element(&rt, SITE);
        assert_eq!(heading.rect[1] < y(&rt, RUNE), before);
        assert!(
            heading.focused && heading.visible[3] > 30.,
            "{action}: {:?}",
            heading.rect
        );
    }
}

#[test]
fn keyboard_moves_keep_the_focused_thread_on_screen_across_a_long_project() {
    let mut rt = design_runtime("session-feed-many", (800., 620.));
    reveal(&mut rt, "live-session-4");
    click_row(&mut rt, "live-session-4");
    for (direction, before) in [(Key::Up, true), (Key::Down, false)] {
        key(
            &mut rt,
            direction,
            Mods {
                alt: true,
                ..Default::default()
            },
        );
        advance(&mut rt, 0.4);
        let row = element(&rt, "live-session-4");
        assert_eq!(row.rect[1] < y(&rt, RUNE), before);
        assert!(row.focused && row.visible[3] > 45., "{row:?}");
        assert_eq!(live(&rt.state).app.selected, Some(4));
    }
}

#[test]
fn project_menu_and_keyboard_steps_follow_visible_groups_and_can_restore_activity_order() {
    let mut rt = design_runtime("session-feed", (1280., 1000.));
    rt.update(|s, _| {
        live_mut(s).app.toggle_pin(1);
    });
    advance(&mut rt, 0.4);
    secondary(&mut rt, SITE);
    choose_context(&mut rt, "Move project up");
    assert!(element(&rt, SITE).focused);
    assert!(y(&rt, "thread-group-pinned") < y(&rt, SITE) && y(&rt, SITE) < y(&rt, RUNE));
    secondary(&mut rt, SITE);
    assert!(!context_item(&rt, "Move project up").focusable);
    choose_context(&mut rt, "Move project down");
    assert!(y(&rt, RUNE) < y(&rt, SITE));
    let alt = Mods {
        alt: true,
        ..Default::default()
    };
    key(&mut rt, Key::Down, alt);
    advance(&mut rt, 0.3);
    assert!(y(&rt, CAELUM) < y(&rt, SITE));
    assert_eq!(live(&rt.state).app.selected, Some(0));
    click_row(&mut rt, "live-session-4");
    key(&mut rt, Key::Up, alt);
    advance(&mut rt, 0.3);
    assert!(y(&rt, SITE) < y(&rt, CAELUM));
    assert!(element(&rt, "live-session-4").focused);
    rt.update(|s, _| {
        live_mut(s).app.sessions[0].last_activity = Some(1_800_000_000_000);
    });
    advance(&mut rt, 0.3);
    assert!(y(&rt, SITE) < y(&rt, CAELUM));
    secondary(&mut rt, CAELUM);
    choose_context(&mut rt, "Sort projects by activity");
    assert!(y(&rt, CAELUM) < y(&rt, RUNE));
    assert_eq!(live(&rt.state).app.selected, Some(4));
}

#[test]
fn holding_a_heading_at_the_edge_scrolls_to_projects_below_the_fold() {
    let mut rt = design_runtime("session-feed-colours", (800., 620.));
    let [_, top, _, height] = element(&rt, "sidebar-scroll").rect;
    let (x, y0) = rt.find(GLANCE).unwrap();
    let bottom = top + height - 2.;
    let tools = "thread-group-project-/projects/tools";
    assert!(y(&rt, tools) > bottom);
    rt.pointer_move(x, y0);
    rt.pointer_down(x, y0);
    rt.pointer_move(x, bottom);
    advance(&mut rt, 1.2);
    assert!(
        y(&rt, tools) < bottom,
        "drag must keep scrolling with the pointer still"
    );
    rt.pointer_up(x, bottom);
    advance(&mut rt, 0.4);
    assert!(y(&rt, GLANCE) > y(&rt, tools));
    assert!(element(&rt, GLANCE).visible[3] > 30.);
}

#[test]
fn cancelled_and_outside_drags_leave_the_sidebar_in_activity_order() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    let (x, end) = drag_to(&mut rt, SITE, RUNE);
    assert!(rt.find("project-drop-line").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    rt.pointer_up(x, end);
    advance(&mut rt, 0.3);
    assert!(rt.find("project-drop-line").is_none());
    let (_, end) = drag_to(&mut rt, RUNE, SITE);
    rt.pointer_move(600., end);
    rt.pointer_up(600., end);
    advance(&mut rt, 0.3);
    assert!(y(&rt, RUNE) < y(&rt, SITE));
    assert!(live(&rt.state).app.preferences.project_order.is_empty());
    assert_eq!(element(&rt, RUNE).expanded, Some(true));
}

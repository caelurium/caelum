use super::*;
use crate::live::{live, live_mut};

const GENERAL: &str = "thread-group-project-";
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
fn dragging_folded_and_expanded_groups_moves_the_whole_section_only_on_drop() {
    let mut rt = design_runtime("session-feed-colours", (800., 620.));
    fill(&mut rt, "live-draft-0", "Keep this draft");
    click(&mut rt, RUNE);
    advance(&mut rt, 0.3);
    let (x, end) = drag_to(&mut rt, RUNE, GENERAL);
    assert!(y(&rt, GENERAL) < y(&rt, RUNE));
    let line = element(&rt, "project-drop-line");
    assert!(line.visible[2] > 150. && (line.rect[1] - y(&rt, GENERAL)).abs() < 3.);
    rt.pointer_up(x, end);
    advance(&mut rt, 0.4);
    assert!(rt.find("project-drop-line").is_none());
    assert!(y(&rt, RUNE) < y(&rt, GENERAL) && y(&rt, GENERAL) < y(&rt, GLANCE));
    assert_eq!(element(&rt, RUNE).expanded, Some(false));
    assert!(rt.find("live-session-3").is_none());
    let (x, end) = drag_to(&mut rt, GENERAL, GLANCE);
    rt.pointer_up(x, end);
    advance(&mut rt, 0.4);
    assert!(y(&rt, GLANCE) < y(&rt, GENERAL) && y(&rt, GENERAL) < y(&rt, "live-session-8"));
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.drafts[0].text, "Keep this draft");
    assert_eq!(l.app.projects[0].path, "/projects/rune");
    click(&mut rt, "open-launcher");
    assert!(y(&rt, &launch_key("/projects/rune")) < y(&rt, &launch_key("/projects/glance")));
}

#[test]
fn general_and_standalone_ssh_can_move_alongside_a_single_local_project() {
    use caelum_core::application::{Provider, Scope};

    let mut rt = design_runtime("session-feed-colours", (1280., 1000.));
    rt.update(|s, _| {
        live_mut(s)
            .app
            .projects
            .retain(|p| p.path == "/projects/caelum");
    });
    advance(&mut rt, 0.3);
    secondary(&mut rt, GENERAL);
    assert!(!context_item(&rt, "Move project up").focusable);
    choose_context(&mut rt, "Move project down");
    assert!(y(&rt, CAELUM) < y(&rt, GENERAL));
    secondary(&mut rt, GENERAL);
    assert!(!context_item(&rt, "Move project down").focusable);
    key(&mut rt, Key::Escape, Mods::default());

    let app = &mut live_mut(&mut rt.state).app;
    let machine = app
        .save_ssh_machine(None, "build-box", "dev@build-box", None)
        .unwrap();
    let id = app
        .register_ssh_checkout(&machine, "/srv/work", Provider::Codex)
        .unwrap();
    let path = caelum_core::remote::native::project_key(&id);
    let remote = format!("thread-group-project-{path}");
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
    assert!(y(&rt, GENERAL) < y(&rt, &remote));
    assert_eq!(element(&rt, &remote).help.as_deref(), Some("/srv/work"));
    secondary(&mut rt, &remote);
    choose_context(&mut rt, "Move project up");
    assert!(y(&rt, CAELUM) < y(&rt, &remote) && y(&rt, &remote) < y(&rt, GENERAL));
    let app = &mut live_mut(&mut rt.state).app;
    assert_eq!(app.projects.len(), 1);
    assert_eq!(app.selected, Some(0));
    app.forget_ssh_machine(&machine).unwrap();
    assert_eq!(app.preferences.project_order, ["/projects/caelum", ""]);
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
    let (x, y0) = rt.find(GENERAL).unwrap();
    let bottom = top + height - 2.;
    assert!(y(&rt, CAELUM) > bottom);
    rt.pointer_move(x, y0);
    rt.pointer_down(x, y0);
    rt.pointer_move(x, bottom);
    advance(&mut rt, 1.2);
    let tools = "thread-group-project-/projects/tools";
    assert!(
        y(&rt, tools) < bottom,
        "drag must keep scrolling with the pointer still"
    );
    rt.pointer_up(x, bottom);
    advance(&mut rt, 0.4);
    assert!(y(&rt, GENERAL) > y(&rt, tools));
    assert!(element(&rt, GENERAL).visible[3] > 30.);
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

use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{Event, Reply};

#[test]
fn busy_child_names_its_parent_without_displacing_activity_or_row_actions() {
    let mut rt = design_runtime("session-feed-child", (800., 620.));
    let child = live(&rt.state).app.selected.unwrap();
    let key = format!("session-child-{child}");
    let title = "Restore draft on tab switch";
    assert!(rt.find("session-child-0").is_none());
    assert!(rt.find("session-pull-request-0").is_some());
    assert!(rt.find(&format!("session-pull-request-{child}")).is_none());
    let label = row_text(&rt, child, &format!("Child of {title}"));
    let row = element(&rt, &format!("live-session-{child}"));
    let indicator = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.path.starts_with(&row.path)
                && e.key.as_deref() == Some("session-indicator")
        })
        .unwrap();
    let connector = element(&rt, "child-connector");
    assert!(indicator.rect[0] >= row.rect[0]);
    assert!(indicator.rect[0] + indicator.rect[2] < connector.rect[0]);
    assert_eq!(indicator.rect[2], indicator.visible[2]);
    let parent = element(&rt, "live-session-0");
    assert!(parent.rect[1] + parent.rect[3] <= row.rect[1] + 1.);
    assert!(label.visible[2] >= 80.);
    assert!(!row_text(&rt, child, "Replying…").text_cut);
    let (x, y) = rt.find(&key).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 1.);
    let (help, _) = rt.help_tooltip().unwrap();
    for field in [
        title,
        "PR #95 · macOS app smoke test",
        "feat/session-navigation",
    ] {
        assert!(help.contains(field), "missing {field} in {help}");
    }

    rt.update(|s, _| {
        s.sidebar.set_width(200.);
        let app = &mut live_mut(s).app;
        app.sessions[0].title = "Updated parent\nAnother line".into();
        app.sessions[child].title = "A new title".into();
    });
    advance(&mut rt, 0.4);
    let label = row_text(&rt, child, "Child");
    let status = row_text(&rt, child, "Replying…");
    let actions = element(&rt, &format!("session-actions-{child}"));
    assert!(!label.text_cut && !status.text_cut);
    assert!(label.rect[0] + label.rect[2] <= status.rect[0]);
    assert!(status.rect[0] + status.rect[2] <= actions.rect[0]);
    // The same long branch can be the only field alongside an idle row's age.
    let branch = row_text(&rt, 1, "feat/session-navigation");
    let age = row_text(&rt, 1, "30m");
    assert!(!branch.text_cut && branch.rect[0] + branch.rect[2] <= age.rect[0]);
    let row = element(&rt, &format!("live-session-{child}"));
    let description = row.description.unwrap();
    assert!(description.contains("Child session of Updated parent"));
    assert!(!description.contains("Another line"));
    click_row(&mut rt, "live-session-0");
    click(&mut rt, &key);
    assert_eq!(live(&rt.state).app.selected, Some(child));
}

#[test]
fn consecutive_checks_nest_together_until_one_is_pinned() {
    let mut rt = design_runtime("session-feed-child", (800., 620.));
    let child = live(&rt.state).app.selected.unwrap();
    rt.update(|s, _| {
        let sessions = &mut live_mut(s).app.sessions;
        sessions[1].origin = sessions[child].origin.clone();
        sessions[1].title = "Check Linux packaging".into();
        sessions[1].last_activity = sessions[child].last_activity;
        sessions[1].conversation.set_working(true);
    });
    advance(&mut rt, 0.4);
    let nested = |rt: &Runtime<Workspace>, index| {
        let path = element(rt, &format!("live-session-{index}")).path;
        rt.elements().iter().any(|e| {
            !e.exiting && e.path.starts_with(&path) && e.key.as_deref() == Some("child-connector")
        })
    };
    assert!(nested(&rt, 1) && nested(&rt, child));
    rt.update(|s, _| live_mut(s).app.sessions[1].pinned = true);
    advance(&mut rt, 0.4);
    assert!(!nested(&rt, 1) && nested(&rt, child));
    assert!(element(&rt, "live-session-1").rect[1] < element(&rt, "live-session-0").rect[1]);
}

#[test]
fn a_child_on_the_pr_branch_keeps_its_own_review_action() {
    let mut rt = design_runtime("session-feed-child", (800., 620.));
    let child = live(&rt.state).app.selected.unwrap();
    rt.update(|s, _| {
        s.sidebar.set_width(200.);
        let app = &mut live_mut(s).app;
        app.sessions[child].details = app.sessions[0].details.clone();
        app.sessions[child].conversation.set_working(false);
    });
    advance(&mut rt, 0.3);
    let label = row_text(&rt, child, "Child");
    let button = format!("session-pull-request-{child}");
    let pr = element(&rt, &button);
    let actions = element(&rt, &format!("session-actions-{child}"));
    assert!(!label.text_cut && pr.visible[2] >= pr.rect[2] - 1.);
    assert!(label.rect[0] + label.rect[2] <= pr.rect[0]);
    assert!(pr.rect[0] + pr.rect[2] <= actions.rect[0]);
    click(&mut rt, &button);
    assert!(
        live(&rt.state)
            .panels
            .review
            .as_ref()
            .unwrap()
            .1
            .ends_with("/95")
    );
}

#[test]
fn restored_child_keeps_its_source_when_the_parent_is_archived() {
    let mut rt = design_runtime("session-feed-child", (1280., 900.));
    let child = live(&rt.state).app.selected.unwrap();
    rt.update(|s, _| {
        let l = live_mut(s);
        let mut saved = l.app.snapshot();
        saved.sessions[0].archived = true;
        // A normal conversation can share the child's checkout and title.
        saved.sessions[1].title = "Check the build".into();
        saved.sessions[child].title = "Check the build".into();
        l.app = Default::default();
        l.app.enable_store("/unused/workspace.json".into());
        let request = l.app.commands()[0].0;
        l.app.apply(Event::Completed(
            request,
            Ok(Reply::Snapshot(Some(Box::new(saved)))),
        ));
        l.sync_editors();
    });
    advance(&mut rt, 0.4);
    assert!(rt.find("session-child-1").is_none());
    assert!(!row_text(&rt, child, "Child · PR #95").text_cut);
    assert!(rt.find("ci-fix-back-parent").is_none());
    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "child #95 smoke");
    assert!(rt.find("live-session-1").is_none());
    assert!(!row_text(&rt, child, "Child").text_cut);
    assert!(!row_text(&rt, child, "caelum").text_cut);
    key(&mut rt, Key::Escape, Mods::default());
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "child #95 smoke");
    let result = element(&rt, "palette-item-0");
    assert!(result.description.unwrap().contains("Child · PR #95"));
}

#[test]
fn subagents_are_identified_in_provider_history_and_stay_out_of_the_regular_feed() {
    let mut rt = live_runtime_size((800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.sessions[0].title = "Trace requests".into();
        app.sessions[0].remote_id = Some("ses_parent".into());
        app.sessions[1].scope = app.sessions[0].scope.clone();
        app.sessions[1].remote_id = Some("ses_child".into());
        app.sessions[1].origin = Some(caelum_protocol::SessionOrigin::Subagent {
            parent_remote_id: "ses_parent".into(),
            entry_id: "task".into(),
        });
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("live-session-1").is_none());
    fill(&mut rt, "live-draft-0", "/sessions");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    let child = element(&rt, "provider-session-1");
    assert!(
        child
            .description
            .unwrap()
            .contains("Child session of Trace requests")
    );
    assert!(rt.find("session-child-1").is_some());
    assert!(rt.find("session-child-0").is_none());
}

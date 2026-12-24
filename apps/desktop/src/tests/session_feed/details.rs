use super::*;
use crate::live::live_mut;
use caelum_core::application::{Attachment, Provider};
use serde_json::json;

fn row_has(rt: &Runtime<Workspace>, index: usize, value: &str) -> bool {
    find_row_text(rt, index, value).is_some()
}

fn assert_unread(rt: &Runtime<Workspace>, index: usize) {
    let row = element(rt, &format!("live-session-{index}"));
    assert!(!row_has(rt, index, "Unread"));
    assert!(row.description.unwrap().contains("Unread"));
    assert!(rt.elements().iter().any(|e| !e.exiting
        && e.path.starts_with(&row.path)
        && e.visible[2..] == [6., 6.]
        && e.fill == crate::theme::kit(true).c.text_accent));
}

#[test]
fn a_non_ascii_initial_keeps_the_whole_monogram_in_inter() {
    let mut rt = design_runtime("session-feed", (1280., 1000.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let project = app
            .projects
            .iter_mut()
            .find(|p| p.path == "/projects/rune")
            .unwrap();
        project.name = "rune-été".into();
    });
    advance(&mut rt, 0.3);
    let group = element(&rt, "thread-group-project-/projects/rune");
    let mark = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.path.starts_with(&group.path) && e.text.as_deref() == Some("RÉ"))
        .unwrap();
    assert!(!mark.text_cut);
    assert_eq!(mark.text_style.unwrap().family.as_deref(), Some("Inter"));
}

#[test]
fn narrow_rows_keep_the_queue_and_branch_visible_together() {
    let mut rt = design_runtime("sidebar-worktrees", (800., 620.));
    rt.update(|s, _| s.sidebar.set_width(200.));
    advance(&mut rt, 0.3);
    let project = element(&rt, "sidebar-project-name");
    assert_eq!(project.text.as_deref(), Some("caelum"));
    assert!(!project.text_cut);
    let app = &crate::live::live(&rt.state).app;
    let index = app
        .sessions
        .iter()
        .position(|s| !s.queue.is_empty())
        .unwrap();
    let branch = app.session_branch(&app.sessions[index]).unwrap().to_owned();
    let label = row_text(&rt, index, &branch);
    assert!(!label.text_cut && label.visible[2] >= label.rect[2] - 1.);
    let queue = row_text(&rt, index, "1 queued");
    let actions = element(&rt, &format!("session-actions-{index}"));
    assert!(!queue.text_cut && queue.rect[0] + queue.rect[2] <= actions.rect[0]);
    let row = element(&rt, &format!("live-session-{index}"));
    rt.pointer_move(row.rect[0] + 14., row.rect[1] + 14.);
    advance(&mut rt, 1.);
    assert!(rt.help_tooltip().unwrap().0.contains(&branch));
}

#[test]
fn pr_branch_stays_visible_and_never_borrows_a_different_checkout_branch() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    let branch = "fix/editor-focus";
    let pr = element(&rt, "session-pull-request-3");
    let label = row_text(&rt, 3, branch);
    let actions = element(&rt, "session-actions-3");
    let title = row_text(&rt, 3, "Keep keyboard focus in the editor");
    assert!((row_text(&rt, 3, "#42").rect[0] - title.rect[0]).abs() < 1.);
    assert!(pr.rect[0] + pr.rect[2] <= label.rect[0]);
    assert!(label.rect[0] + label.rect[2] <= actions.rect[0]);
    assert!(!label.text_cut);
    assert!(!row_text(&rt, 4, "feat/homepage").text_cut);
    assert_unread(&rt, 4);

    rt.update(|s, _| s.sidebar.set_width(200.));
    advance(&mut rt, 0.3);
    assert!(!row_text(&rt, 3, branch).text_cut);
    let (x, y) = rt.find("session-pull-request-3").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 1.);
    assert!(rt.help_tooltip().unwrap().0.contains(branch));

    rt.update(|s, _| {
        s.sidebar.set_width(300.);
        let app = &mut live_mut(s).app;
        let checkout = app.services.checkouts.get_mut("/projects/rune").unwrap();
        checkout.git.as_mut().unwrap().branch = Some("unrelated".into());
        app.services.revision += 1;
    });
    advance(&mut rt, 0.3);
    assert!(!row_has(&rt, 3, "unrelated") && !row_text(&rt, 3, branch).text_cut);
    assert!(
        element(&rt, "live-session-3")
            .description
            .unwrap()
            .contains("unrelated")
    );
    click(&mut rt, "session-pull-request-3");
    assert!(
        crate::live::live(&rt.state)
            .panels
            .review
            .as_ref()
            .unwrap()
            .1
            .ends_with("/42")
    );
}

#[test]
fn sidebar_status_pr_branch_and_age_fit_together_without_hover() {
    let mut rt = design_runtime("conversation-overview", (800., 620.));
    for width in [312., 200.] {
        rt.update(|s, _| s.sidebar.set_width(width));
        advance(&mut rt, 0.3);
        for (index, fields) in [
            (3, ["Replying…", "#42", "fix/editor-focus", "2m"]),
            (4, ["Approval needed", "#42", "feat/homepage", "7m"]),
            (5, ["1 queued", "#42", "build/dev-app", "45m"]),
        ] {
            let key = format!("live-session-{index}");
            reveal(&mut rt, &key);
            let row = element(&rt, &key);
            for value in fields {
                let field = row_text(&rt, index, value);
                let [x, y, w, h] = field.rect;
                assert!(
                    !field.text_cut
                        && field.opacity > 0.99
                        && field.visible[2] >= w - 1.
                        && field.visible[3] >= h - 1.
                        && x + w <= row.rect[0] + row.rect[2] + 1.
                        && y + h <= row.rect[1] + row.rect[3] + 1.,
                    "{width}: {value} in {:?}: {field:?}",
                    row.rect,
                );
            }
        }
    }
}

#[test]
fn folded_groups_surface_hidden_activity_and_resume_the_selected_session() {
    for (scene, heading) in [
        ("session-feed", "thread-group-project-/projects/caelum"),
        ("session-feed-current", "thread-group-recent"),
    ] {
        let mut rt = design_runtime(scene, (800., 620.));
        rt.update(|s, _| s.sidebar.set_width(200.));
        advance(&mut rt, 0.3);
        click_row(&mut rt, "live-session-0");
        key(&mut rt, Key::Left, Mods::default());
        advance(&mut rt, 0.3);
        assert_eq!(element(&rt, heading).expanded, Some(false));
        rt.update(|s, _| {
            let sessions = &mut live_mut(s).app.sessions;
            sessions[0].error = Some("Private failure details".into());
            sessions[1].conversation.set_working(true);
            sessions[2].unread = true;
        });
        advance(&mut rt, 0.3);
        let (x, y) = rt.find(heading).unwrap();
        rt.pointer_move(x, y);
        advance(&mut rt, 1.);
        let summary = "1 waiting · 1 running · 1 unread";
        let (help, _) = rt.help_tooltip().unwrap();
        assert!(
            help.contains(summary) && !help.contains("Private"),
            "{help}"
        );
        let group = element(&rt, heading);
        assert!(group.description.unwrap().contains(summary));
        let marker = |rt: &Runtime<Workspace>| {
            rt.elements()
                .into_iter()
                .filter(|e| !e.exiting && e.path.starts_with(&group.path))
                .filter(|e| e.rect[2..] == [6., 6.] || e.key.as_deref() == Some("status-running"))
                .collect::<Vec<_>>()
        };
        let k = crate::theme::kit(true);
        assert_eq!(marker(&rt).len(), 1);
        assert_eq!(marker(&rt)[0].fill, k.c.warning.fg);
        rt.update(|s, _| live_mut(s).app.sessions[0].error = None);
        advance(&mut rt, 0.2);
        assert_eq!(marker(&rt)[0].key.as_deref(), Some("status-running"));
        rt.update(|s, _| live_mut(s).app.sessions[1].conversation.set_working(false));
        advance(&mut rt, 0.6);
        assert_eq!(marker(&rt)[0].fill, k.c.text_accent);
        assert!(rt.find("live-session-2").is_none());
        key(&mut rt, Key::Right, Mods::default());
        advance(&mut rt, 0.3);
        assert!(marker(&rt).is_empty());
        assert!(element(&rt, "live-session-0").focused);
        reveal(&mut rt, "live-session-2");
        assert_unread(&rt, 2);
    }
}

#[test]
fn settled_summary_keeps_the_pr_and_branch_and_previews_without_reflow() {
    let mut rt = design_runtime("session-feed-details", (800., 620.));
    rt.update(|s, _| s.sidebar.set_width(200.));
    advance(&mut rt, 0.3);
    reveal(&mut rt, "live-session-3");
    let row = element(&rt, "live-session-3");
    let summary = element(&rt, "session-focus-3");
    let pr = element(&rt, "session-pull-request-3");
    assert!(summary.rect[1] + summary.rect[3] <= pr.rect[1]);
    let branch = row_text(&rt, 3, "fix/editor-focus");
    assert!(!branch.text_cut && branch.rect[1] + branch.rect[3] <= row.rect[1] + row.rect[3]);
    assert!(row.description.unwrap().contains("fix/editor-focus"));
    let (x, y) = rt.find("session-title-3").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    assert!(rt.find("sidebar-session-preview").is_none());
    advance(&mut rt, 0.8);
    let preview = element(&rt, "sidebar-session-preview");
    assert!(preview.rect[0] >= row.rect[0] + row.rect[2]);
    assert!(preview.rect[0] + preview.rect[2] <= 800.);
    assert_eq!(
        element(&rt, "live-session-3").rect.map(f32::round),
        row.rect.map(f32::round)
    );
    assert!(preview.visible[2] >= preview.rect[2] - 1.);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.path.starts_with(&preview.path)
                && e.text.as_deref() == Some("Next: Review the keyboard shortcuts."))
    );
    rt.pointer_move(760., 500.);
    advance(&mut rt, 0.5);
    assert!(rt.find("sidebar-session-preview").is_none());
}

#[test]
fn active_plan_keeps_activity_checkout_context_and_queue_counts() {
    let mut rt = design_runtime("session-feed-details", (800., 620.));
    let task = "Verify narrow layouts on the checkout page before publishing the release";
    rt.update(|s, _| {
        s.sidebar.set_width(200.);
        for index in [1, 4] {
            live_mut(s).app.sessions[index]
                .conversation
                .tasks
                .replace_steps(
                    vec![(
                        None,
                        task.into(),
                        caelum_core::application::TaskStepStatus::InProgress,
                    )],
                    1,
                );
        }
    });
    advance(&mut rt, 0.3);
    assert!(!row_text(&rt, 1, "2 queued").text_cut);
    assert_eq!(element(&rt, "session-focus-1").label.as_deref(), Some(task));
    reveal(&mut rt, "live-session-4");
    advance(&mut rt, 0.4);
    let row = element(&rt, "live-session-4");
    let progress = element(&rt, "session-focus-4");
    assert_eq!(progress.label.as_deref(), Some(task));
    assert!(progress.text_cut && progress.visible[2] >= progress.rect[2] - 1.);
    let title = row_text(&rt, 4, row.label.as_deref().unwrap());
    assert_eq!(progress.rect[0], title.rect[0]);
    assert_eq!(progress.rect[2], title.rect[2]);
    let pr = element(&rt, "session-pull-request-4");
    let action = row_text(&rt, 4, "Reading…");
    assert!(progress.rect[1] + progress.rect[3] <= pr.rect[1]);
    assert!(!action.text_cut && pr.rect[0] + pr.rect[2] <= action.rect[0]);
    assert!(row.description.unwrap().contains(task));

    let (x, y) = rt.find("session-focus-4").unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 1.);
    let preview = element(&rt, "sidebar-session-preview");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.path.starts_with(&preview.path)
                && e.text.as_deref() == Some(task)
                && !e.text_cut)
    );
    let actions = element(&rt, "session-actions-4");
    assert!(actions.opacity > 0.99 && action.rect[0] + action.rect[2] <= actions.rect[0]);
    assert_eq!(
        element(&rt, "session-focus-4").rect.map(f32::round),
        progress.rect.map(f32::round)
    );

    // Without a PR, the checkout branch sits beside the live action.
    rt.update(|s, _| {
        s.sidebar.set_width(312.);
        live_mut(s).app.sessions[4].details = None;
    });
    advance(&mut rt, 0.3);
    assert!(rt.find("session-pull-request-4").is_none());
    let branch = row_text(&rt, 4, "feat/homepage");
    assert!(!branch.text_cut && branch.rect[1] == row_text(&rt, 4, "Reading…").rect[1]);
    assert_eq!(element(&rt, "session-focus-4").label.as_deref(), Some(task));
}

#[test]
fn background_queue_counts_both_lanes_alongside_live_activity() {
    let mut rt = design_runtime("session-feed-details", (800., 620.));
    assert!(!row_text(&rt, 4, "Reading…").text_cut);
    assert!(!row_text(&rt, 1, "2 queued").text_cut);
    rt.update(|s, _| {
        s.sidebar.set_width(200.);
        let session = &mut live_mut(s).app.sessions[1];
        session.inbox.snapshot(
            session.inbox.revision,
            &[json!({
                "id":"queued", "type":"user", "payload":{"text":"A private follow-up"}
            })],
        );
        session.conversation.apply(
            Provider::Codex,
            "item/started",
            &json!({
                "item":{"id":"edit", "type":"fileChange", "changes":[]}
            }),
        );
    });
    advance(&mut rt, 0.3);
    let queue = row_text(&rt, 1, "3 queued");
    assert!(!queue.text_cut);
    assert!(!row_text(&rt, 1, "Editing…").text_cut);
    let [x, y, ..] = element(&rt, "live-session-1").rect;
    rt.pointer_move(x + 14., y + 14.);
    advance(&mut rt, 1.);
    let (help, bounds) = rt.help_tooltip().unwrap();
    let row = element(&rt, "live-session-1");
    assert!(bounds[0] >= row.rect[0] + row.rect[2] || bounds[1] + bounds[3] <= row.rect[1]);
    for detail in ["Codex", "GPT-5.4", "Patch…", "3 queued"] {
        assert!(help.contains(detail), "missing {detail}: {help}");
        assert!(row.description.as_ref().unwrap().contains(detail));
    }
    assert!(!help.contains("private"));
    click_row(&mut rt, "live-session-1");
    assert!(!row_has(&rt, 1, "3 queued"));
    assert!(!row_text(&rt, 1, "Editing…").text_cut);
}

#[test]
fn a_draft_follows_its_session_and_includes_attachment_only_messages() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    fill(&mut rt, "live-draft-0", "Keep the draft private");
    assert!(!row_has(&rt, 0, "Draft"));
    reveal(&mut rt, "live-session-1");
    click_row(&mut rt, "live-session-1");
    assert!(!row_text(&rt, 0, "Draft").text_cut);
    assert!(
        !element(&rt, "live-session-0")
            .description
            .unwrap()
            .contains("private")
    );
    click_row(&mut rt, "live-session-0");
    fill(&mut rt, "live-draft-0", "  \n ");
    reveal(&mut rt, "live-session-1");
    click_row(&mut rt, "live-session-1");
    assert!(!row_has(&rt, 0, "Draft"));
    rt.update(|s, _| {
        live_mut(s).app.sessions[0]
            .attachments
            .push(Attachment::new(
                "file.rs".into(),
                "fn main() {}".into(),
                None,
                false,
            ));
    });
    advance(&mut rt, 0.2);
    assert!(row_has(&rt, 0, "Draft"));
    rt.update(|s, _| live_mut(s).app.sessions[0].unread = true);
    advance(&mut rt, 0.2);
    assert_unread(&rt, 0);
    assert!(!row_text(&rt, 0, "Draft").text_cut);
}

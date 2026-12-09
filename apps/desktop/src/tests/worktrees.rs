use super::*;

#[test]
fn overview_creation_is_inline_and_back_restores_a_destination_search() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    click(&mut rt, "nav-overview");
    click(&mut rt, "overview-tab-worktrees");
    let root = "/projects/rune";
    let add = crate::code_view::source_key(root, "manager-new-worktree");
    reveal(&mut rt, &add);
    click(&mut rt, &add);
    assert!(crate::live::live(&rt.state).panels.overlay().is_none());
    assert!(rt.find("worktree-branch").is_some());
    reveal(&mut rt, "cancel-worktree");
    click(&mut rt, "cancel-worktree");
    assert!(rt.find("worktree-branch").is_none());
    rt.update(|s, _| crate::panels::open_launcher(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "launch-search", "rune");
    click(
        &mut rt,
        &crate::code_view::source_key(root, "launch-worktree"),
    );
    click(&mut rt, "workspace-back");
    let p = crate::live::live(&rt.state).panels.palette().unwrap();
    assert!(p.destinations);
    assert_eq!(p.query.text, "rune");
}

#[test]
fn managed_worktrees_keep_parent_groups_in_navigation_search_and_actions() {
    use caelum_core::application::{Command, Task};
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("sidebar-worktrees-projects", size);
        for (parent, child) in [
            ("/projects/caelum", "/projects/caelum-native"),
            ("/projects/rune", "/worktrees/rune/key-navigation"),
        ] {
            let group = element(&rt, &crate::code_view::source_key(parent, "project-group"));
            let row = element(&rt, &crate::code_view::source_key(child, "checkout"));
            assert!(row.path.starts_with(&group.path));
            assert!(
                row.rect[0]
                    > element(&rt, &crate::code_view::source_key(parent, "project")).rect[0] + 10.0
            );
        }
        assert!(
            rt.find(&crate::code_view::source_key(
                "/scratch/external-review",
                "checkout"
            ))
            .is_none()
        );
        assert!(
            rt.find(&crate::code_view::source_key(
                "/projects/caelum",
                "checkout"
            ))
            .is_none()
        );
        click(
            &mut rt,
            &crate::code_view::source_key("/projects/caelum", "manage-worktrees"),
        );
        let rows = element(&rt, "worktrees-scroll");
        assert!(
            element(
                &rt,
                &crate::code_view::source_key("/projects/caelum-native", "manage-checkout")
            )
            .path
            .starts_with(&rows.path)
        );
        assert!(
            element(
                &rt,
                &crate::code_view::source_key("/projects/caelum", "manage-checkout")
            )
            .path
            .starts_with(&rows.path)
        );
        assert!(
            rt.find(&crate::code_view::source_key(
                "/worktrees/rune/key-navigation",
                "manage-checkout"
            ))
            .is_none()
        );
        assert!(
            rt.find(&crate::code_view::source_key(
                "/scratch/external-review",
                "manage-checkout"
            ))
            .is_none()
        );
        advance(&mut rt, 0.2);
        click(&mut rt, "manager-new-worktree");
        fill(&mut rt, "worktree-branch", "work/owned-by-caelum");
        key(&mut rt, Key::Enter, Mods::default());
        assert!(
            rt.state
                .live
                .as_mut()
                .unwrap()
                .app
                .commands()
                .iter()
                .any(|(_, c)| matches!(c,
            Command::Task(Task::CreateWorktree { project, .. }) if project == "/projects/caelum"))
        );

        let mut rt = design_runtime("sidebar-worktrees-projects", size);
        rt.update(|s, _| crate::panels::open_launcher(s));
        advance(&mut rt, 0.3);
        for (parent, child) in [
            ("/projects/caelum", "/projects/caelum-native"),
            ("/projects/rune", "/worktrees/rune/key-navigation"),
        ] {
            let group = element(&rt, &crate::code_view::source_key(parent, "launch-group"));
            assert!(
                element(&rt, &crate::code_view::source_key(child, "launch"))
                    .path
                    .starts_with(&group.path)
            );
        }
        assert!(
            rt.find(&crate::code_view::source_key(
                "/scratch/external-review",
                "launch"
            ))
            .is_none()
        );
        fill(&mut rt, "launch-search", "key-navigation");
        assert!(
            rt.find(&crate::code_view::source_key(
                "/projects/rune",
                "launch-group"
            ))
            .is_some()
        );
        assert!(
            rt.find(&crate::code_view::source_key(
                "/projects/caelum",
                "launch-group"
            ))
            .is_none()
        );
        click(
            &mut rt,
            &crate::code_view::source_key("/worktrees/rune/key-navigation", "launch"),
        );
        assert_eq!(
            rt.state
                .live
                .as_ref()
                .unwrap()
                .app
                .active_project
                .as_deref(),
            Some("/worktrees/rune/key-navigation")
        );
    }
    let rt = design_runtime("worktrees-empty", (800.0, 620.0));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("No Caelum worktrees yet"))
    );
    assert!(element(&rt, "manager-new-worktree").visible[3] >= 30.0);
    let rt = design_runtime("worktrees-error", (800.0, 620.0));
    assert!(
        element(
            &rt,
            &crate::code_view::source_key(
                "/Users/oscar/.caelum/worktrees/caelum-7d0420ab/feat-native",
                "manage-checkout"
            )
        )
        .visible[3]
            >= 57.0
    );
}

#[test]
fn sidebar_worktrees_switch_exact_checkouts_and_keep_background_work() {
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("sidebar-worktrees", size);
        let root = "/projects/caelum";
        let linked = "/projects/caelum-native";
        let main_key = crate::code_view::source_key(root, "project");
        let linked_key = crate::code_view::source_key(linked, "checkout");
        fill(&mut rt, "live-draft-0", "Keep the main draft");
        reveal(&mut rt, &linked_key);
        let linked_path = element(&rt, &linked_key).path;
        assert!(rt.elements().iter().any(|e| e.path.starts_with(&linked_path)
            && e.text.as_deref() == Some("1 working")));
        click(&mut rt, &linked_key);
        let index = rt.state.live.as_ref().unwrap().app.selected.unwrap();
        assert_eq!(
            rt.state
                .live
                .as_ref()
                .unwrap()
                .app
                .active_project
                .as_deref(),
            Some(linked)
        );
        assert_eq!(
            rt.state.live.as_ref().unwrap().drafts[0].text,
            "Keep the main draft"
        );
        reveal(&mut rt, &main_key);
        click(&mut rt, &main_key);
        assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(index));
        let manage = crate::code_view::source_key(root, "manage-worktrees");
        reveal(&mut rt, &manage);
        click(&mut rt, &manage);
        click(
            &mut rt,
            &crate::code_view::source_key(root, "manage-checkout"),
        );
        assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
        assert!(rt.state.live.as_ref().unwrap().app.sessions[index].working());
        assert!(!rt.state.live.as_ref().unwrap().app.sessions[index].stopping());
        assert!(element(&rt, "sidebar-scroll").visible[3] >= 80.0);
        let toggle = crate::code_view::source_key(root, "worktrees-toggle");
        reveal(&mut rt, &toggle);
        click(&mut rt, &toggle);
        assert!(rt.find(&linked_key).is_none());
        assert_eq!(
            rt.state
                .live
                .as_ref()
                .unwrap()
                .app
                .preferences
                .worktree_expanded
                .get(root),
            Some(&false)
        );
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        assert!(rt.find(&linked_key).is_some());
        let next_key = crate::code_view::source_key("/projects/caelum-providers", "checkout");
        assert!(rt.accessibility_action(&next_key, rune::accesskit::Action::Focus, None));
        key(&mut rt, Key::Up, Mods::default());
        advance(&mut rt, 0.2);
        assert!(element(&rt, &linked_key).focused);
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.2);
        assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(index));
    }
}

#[test]
fn expanding_worktrees_reveals_cached_rows_at_full_opacity_on_the_first_frame() {
    let mut rt = design_runtime("sidebar-worktrees", (800.0, 620.0));
    let root = "/projects/caelum";
    let toggle = crate::code_view::source_key(root, "worktrees-toggle");
    let row_key = crate::code_view::source_key("/projects/caelum-native", "checkout");
    rt.update(|s, tx| {
        s.live
            .as_mut()
            .unwrap()
            .app
            .preferences
            .worktree_expanded
            .insert(root.into(), false);
        tx.instant();
    });
    advance(&mut rt, 0.2);
    assert!(rt.find(&row_key).is_none());

    let (x, y) = rt.find(&toggle).expect("worktrees toggle");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);

    let row = element(&rt, &row_key);
    assert!(
        row.opacity >= 0.99,
        "cached row mounted at {} opacity",
        row.opacity
    );
    let label = rt
        .elements()
        .into_iter()
        .find(|e| {
            !e.exiting
                && e.path.starts_with(&row.path)
                && e.text.as_deref() == Some("caelum-native")
        })
        .expect("worktree row label");
    assert!(
        label.opacity >= 0.99,
        "worktree label presented at {} opacity",
        label.opacity
    );
}

#[test]
fn selecting_a_session_keeps_its_worktree_group_collapsed_by_default() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800.0, 620.0));
    let root = "/projects/caelum";
    let selected_worktree = crate::code_view::source_key("/projects/caelum-native", "checkout");
    let other_expanded_worktree =
        crate::code_view::source_key("/worktrees/rune/key-navigation", "checkout");

    assert!(rt.find(&selected_worktree).is_some());
    assert!(rt.find(&other_expanded_worktree).is_some());
    rt.update(|_, tx| tx.scroll_into_view("live-session-1"));
    advance(&mut rt, 0.2);
    assert!(element(&rt, "live-session-1").visible[3] >= crate::live::SESSION_ROW_HEIGHT - 4.0);
    click(&mut rt, "live-session-1");

    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(1));
    assert_eq!(
        element(&rt, &crate::code_view::source_key(root, "worktrees-toggle")).expanded,
        Some(false)
    );
    assert!(rt.find(&selected_worktree).is_none());
    assert!(rt.find(&other_expanded_worktree).is_some());
}

#[test]
fn selecting_a_worktree_session_does_not_reopen_its_collapsed_group() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800.0, 620.0));
    let root = "/projects/caelum";
    let selected_worktree = crate::code_view::source_key("/projects/caelum-native", "checkout");
    let other_expanded_worktree =
        crate::code_view::source_key("/worktrees/rune/key-navigation", "checkout");

    assert!(rt.find(&selected_worktree).is_some());
    rt.update(|_, tx| tx.scroll_into_view("live-session-3"));
    advance(&mut rt, 0.2);
    assert!(element(&rt, "live-session-3").visible[3] >= crate::live::SESSION_ROW_HEIGHT - 4.0);
    click(&mut rt, "live-session-3");

    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(live.app.selected, Some(3));
    assert_eq!(
        live.app.sessions[3].scope.project,
        "/projects/caelum-native"
    );
    assert_eq!(
        element(&rt, &crate::code_view::source_key(root, "worktrees-toggle")).expanded,
        Some(false)
    );
    assert!(rt.find(&selected_worktree).is_none());
    assert!(rt.find(&other_expanded_worktree).is_some());
}

#[test]
fn worktree_management_keeps_its_project_and_missing_rows_cannot_navigate() {
    let mut rt = design_runtime("sidebar-worktrees-many", (800.0, 620.0));
    let root = "/projects/caelum";
    let missing = crate::code_view::source_key("/projects/caelum-task-11", "checkout");
    assert!(!element(&rt, &missing).focusable);
    let last = crate::code_view::source_key("/projects/caelum-task-10", "checkout");
    assert!(rt.accessibility_action(
        &crate::code_view::source_key("/projects/caelum-native", "checkout"),
        rune::accesskit::Action::Focus,
        None
    ));
    let selected = rt.state.live.as_ref().unwrap().app.selected;
    for _ in 0..12 {
        key(&mut rt, Key::Down, Mods::default());
    }
    advance(&mut rt, 0.3);
    let row = element(&rt, &last);
    assert!(row.focused && row.visible[3] >= 41.0, "{row:?}");
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, selected);
    rt.update(|s, tx| {
        tx.scroll_to_y("projects-scroll", 0.0);
        let l = s.live.as_mut().unwrap();
        l.app.projects.push(caelum_protocol::ProjectInfo {
            path: "/other".into(),
            name: "Other".into(),
        });
        l.app.select_project("/other");
        l.sync_editors();
        crate::checkouts::manage(s, root.into());
    });
    advance(&mut rt, 0.3);
    assert_eq!(
        rt.state.live.as_ref().unwrap().checkouts.project.as_deref(),
        Some(root)
    );
    assert!(
        rt.find(&crate::code_view::source_key(root, "manage-checkout"))
            .is_some()
    );
    click(
        &mut rt,
        &crate::code_view::source_key(root, "manage-checkout"),
    );
    assert_eq!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .app
            .active_project
            .as_deref(),
        Some(root)
    );
    assert!(rt.state.live.as_ref().unwrap().panels.overlay().is_none());
}

#[test]
fn worktree_discovery_loads_background_projects_once_and_refreshes_without_navigation() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    let mut rt = design_runtime("sidebar-projects", (1280.0, 1000.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.app.commands();
        assert!(l.checkouts.sync(&mut l.app));
        let commands = l.app.commands();
        assert_eq!(commands.len(), 4);
        for (id, command) in commands {
            assert!(matches!(command, Command::Task(Task::Worktrees { .. })));
            l.app.apply(Event::Completed(
                id,
                Ok(Reply::Task(TaskReply::Worktrees(None))),
            ));
        }
        assert!(
            !l.checkouts.sync(&mut l.app),
            "non-Git projects must not retry every frame"
        );
        assert!(l.app.commands().is_empty());
    });
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
    let mut rt = design_runtime("sidebar-worktrees", (1280.0, 1000.0));
    click(
        &mut rt,
        &crate::code_view::source_key("/projects/caelum", "refresh-worktrees"),
    );
    assert!(rt.state.live.as_mut().unwrap().app.commands().iter().any(|(_, c)| matches!(c, Command::Task(Task::Worktrees { project, .. }) if project == "/projects/caelum")));
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, Some(0));
}

#[test]
fn worktree_labels_can_be_edited_from_the_checkout_list() {
    use caelum_core::application::{Command, Task};
    let mut rt = design_runtime("worktrees", (800.0, 620.0));
    let path = "/Users/oscar/.caelum/worktrees/caelum-7d0420ab/feat-native";
    let rename_key = crate::code_view::source_key(path, "rename-worktree");
    let name_key = crate::code_view::source_key(path, "rename-worktree-name");
    let save_key = crate::code_view::source_key(path, "save-worktree-name");
    assert!(element(&rt, &rename_key).visible[3] > 0.0);
    click(&mut rt, &rename_key);
    fill(&mut rt, &name_key, "Fix checkout picker");
    click(&mut rt, &save_key);

    let commands = rt.state.live.as_mut().unwrap().app.commands();
    assert!(commands.iter().any(|(_, command)| matches!(
        command,
        Command::Task(Task::RenameWorktree { path, name, .. })
            if path == "/Users/oscar/.caelum/worktrees/caelum-7d0420ab/feat-native"
                && name == "Fix checkout picker"
    )));
}

#[test]
fn sidebar_badges_preview_and_report_follow_the_workspace_snapshot() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    use caelum_protocol::{
        WorktreeLifecycle, WorktreeLifecycleFlag, WorktreeLifecycleSnapshot, WorktreePruneReport,
    };
    let path = "/projects/caelum-native";
    let snapshot = WorktreeLifecycleSnapshot {
        project: "/projects/caelum".into(),
        worktrees: vec![
            WorktreeLifecycle {
                path: path.into(),
                branch: Some("feat/native-workspace".into()),
                head_oid: "0123456789abcdef".into(),
                pr_number: Some(42),
                flags: vec![WorktreeLifecycleFlag::Merged],
            },
            WorktreeLifecycle {
                path: "/projects/caelum-providers".into(),
                branch: Some("fix/provider-reconnect".into()),
                head_oid: "fedcba9876543210".into(),
                pr_number: Some(43),
                flags: vec![WorktreeLifecycleFlag::Closed],
            },
        ],
    };
    let mut rt = design_runtime("sidebar-worktrees", (1280.0, 1000.0));
    rt.update(|s, _| {
        let app = &mut s.live.as_mut().unwrap().app;
        app.refresh_worktree_lifecycle("/projects/caelum");
        let (request, _) = app
            .commands()
            .into_iter()
            .find(|(_, command)| {
                matches!(
                    command,
                    Command::Task(Task::WorktreeLifecycle { project, .. })
                        if project == "/projects/caelum"
                )
            })
            .expect("lifecycle refresh request");
        app.apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::WorktreeLifecycle(snapshot))),
        ));
    });
    advance(&mut rt, 0.3);
    let merged = format!("{}-merged", crate::code_view::source_key(path, "lifecycle"));
    let closed = format!(
        "{}-closed",
        crate::code_view::source_key("/projects/caelum-providers", "lifecycle")
    );
    assert!(element(&rt, &merged).visible[3] > 0.0);
    assert!(element(&rt, &closed).visible[3] > 0.0);

    let manage = crate::code_view::source_key("/projects/caelum", "manage-worktrees");
    reveal(&mut rt, &manage);
    click(&mut rt, &manage);
    click(&mut rt, "prune-worktrees");
    assert!(element(&rt, "prune-preview-confirm").visible[3] > 0.0);
    click(&mut rt, "prune-preview-confirm");
    let request = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .into_iter()
        .find_map(|(request, command)| {
            matches!(
                command,
                Command::Task(Task::PruneMerged { project, targets, .. })
                    if project == "/projects/caelum"
                        && targets.iter().any(|target| target.path == path)
            )
            .then_some(request)
        })
        .expect("prune request");
    rt.update(|s, _| {
        s.live.as_mut().unwrap().app.apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::WorktreePruned(
                WorktreePruneReport {
                    project: "/projects/caelum".into(),
                    removed: vec![path.into()],
                    skipped: Vec::new(),
                    automatic: false,
                },
            ))),
        ));
    });
    advance(&mut rt, 0.3);
    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.text)
        .collect();
    assert!(texts.iter().any(|text| text == "Worktree cleanup complete"));
    assert!(texts.iter().any(|text| text == path));
    let dismiss = crate::code_view::source_key("/projects/caelum", "dismiss-cleanup-report");
    click(&mut rt, &dismiss);
    assert!(rt.find("worktree-cleanup-report").is_none());
}

#[test]
fn worktree_cleanup_settings_are_discoverable_and_persist() {
    let mut rt = design_runtime("storage", (800.0, 620.0));
    reveal(&mut rt, "worktree-idle-30");
    click(&mut rt, "worktree-idle-30");
    assert_eq!(rt.state.live.as_ref().unwrap().app.worktree_idle_days(), 30);
    click(&mut rt, "worktree-idle-7");
    assert_eq!(rt.state.live.as_ref().unwrap().app.worktree_idle_days(), 7);
    reveal(&mut rt, "weekly-worktree-cleanup");
    let before = rt
        .state
        .live
        .as_ref()
        .unwrap()
        .app
        .weekly_worktree_cleanup();
    click(&mut rt, "weekly-worktree-cleanup");
    assert_eq!(
        rt.state
            .live
            .as_ref()
            .unwrap()
            .app
            .weekly_worktree_cleanup(),
        !before
    );
}

#[test]
fn prune_preview_captures_eligible_paths_branches_and_skip_reasons() {
    use caelum_protocol::{WorktreeLifecycle, WorktreeLifecycleFlag, WorktreeLifecycleSnapshot};
    let lifecycle = |path: &str, branch: &str, pr: Option<u64>, flags: &[WorktreeLifecycleFlag]| {
        WorktreeLifecycle {
            path: path.into(),
            branch: Some(branch.into()),
            head_oid: "0123456789abcdef".into(),
            pr_number: pr,
            flags: flags.to_vec(),
        }
    };
    let snapshot = WorktreeLifecycleSnapshot {
        project: "/projects/caelum".into(),
        worktrees: vec![
            lifecycle(
                "/worktrees/caelum/merged",
                "feat/merged",
                Some(12),
                &[WorktreeLifecycleFlag::Merged],
            ),
            lifecycle(
                "/worktrees/caelum/closed",
                "feat/closed",
                Some(13),
                &[WorktreeLifecycleFlag::Closed],
            ),
            lifecycle(
                "/worktrees/caelum/stale",
                "feat/stale",
                None,
                &[WorktreeLifecycleFlag::CleanIdle],
            ),
            lifecycle(
                "/worktrees/caelum/dirty",
                "feat/dirty",
                Some(14),
                &[WorktreeLifecycleFlag::Merged, WorktreeLifecycleFlag::Dirty],
            ),
            lifecycle(
                "/worktrees/caelum/unpushed",
                "feat/unpushed",
                None,
                &[WorktreeLifecycleFlag::Unpushed],
            ),
            lifecycle(
                "/worktrees/caelum/running",
                "feat/running",
                Some(15),
                &[
                    WorktreeLifecycleFlag::Merged,
                    WorktreeLifecycleFlag::Running,
                ],
            ),
            lifecycle(
                "/worktrees/caelum/queued",
                "feat/queued",
                Some(16),
                &[WorktreeLifecycleFlag::Merged, WorktreeLifecycleFlag::Queued],
            ),
            lifecycle(
                "/worktrees/caelum/command",
                "feat/command",
                Some(17),
                &[WorktreeLifecycleFlag::Merged, WorktreeLifecycleFlag::Runner],
            ),
            lifecycle(
                "/worktrees/caelum/ignored",
                "feat/ignored",
                Some(18),
                &[
                    WorktreeLifecycleFlag::Merged,
                    WorktreeLifecycleFlag::Ignored,
                ],
            ),
            lifecycle(
                "/worktrees/caelum/locked",
                "feat/locked",
                None,
                &[WorktreeLifecycleFlag::Locked],
            ),
            lifecycle(
                "/worktrees/caelum/missing",
                "feat/missing",
                None,
                &[WorktreeLifecycleFlag::Unavailable],
            ),
        ],
    };
    let preview =
        crate::checkouts::lifecycle::PrunePreview::capture("/projects/caelum", &snapshot).unwrap();
    assert_eq!(preview.targets.len(), 2);
    assert_eq!(preview.targets[0].path, "/worktrees/caelum/merged");
    assert_eq!(preview.targets[0].branch.as_deref(), Some("feat/merged"));
    assert_eq!(preview.targets[1].path, "/worktrees/caelum/ignored");
    assert_eq!(preview.targets[1].branch.as_deref(), Some("feat/ignored"));
    assert_eq!(preview.skipped.len(), 9);

    let mut rt = design_runtime("worktrees", (800.0, 620.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.checkouts.project = Some("/projects/caelum".into());
        l.checkouts.prune = Some(preview);
    });
    advance(&mut rt, 0.3);
    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.text)
        .collect();
    assert!(texts.iter().any(|text| text == "/worktrees/caelum/merged"));
    assert!(texts.iter().any(|text| text == "feat/merged · branch kept"));
    assert!(
        texts
            .iter()
            .any(|text| text.contains("All branches and commits are kept"))
    );
    for reason in [
        "uncommitted changes",
        "unpushed commits",
        "agent turn is running",
        "queued work is waiting",
        "checkout command is running",
        "locked",
        "unavailable",
    ] {
        assert!(
            texts
                .iter()
                .any(|text| text.to_lowercase().contains(reason)),
            "missing skip reason: {reason}"
        );
    }
    reveal(&mut rt, "prune-preview-confirm");
    click(&mut rt, "prune-preview-cancel");
    assert!(rt.state.live.as_ref().unwrap().checkouts.prune.is_none());
    assert!(rt.find("prune-preview-confirm").is_none());
}

#[test]
fn worktree_form_searches_bases_and_captures_project_provider_and_branch() {
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    let mut rt = design_runtime("worktree-create", (800.0, 620.0));
    assert!(element(&rt, "worktree-branch").focused);
    rt.paste("feat/café");
    advance(&mut rt, 0.1);
    click(&mut rt, "worktree-base-trigger");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.1);
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.overlay(),
        Some(crate::panels::Screen::Worktrees)
    );
    assert!(element(&rt, "worktree-base-trigger").focused);
    click(&mut rt, "worktree-base-trigger");
    fill(&mut rt, "worktree-base-search", "native");
    assert_eq!(
        element(&rt, "option0").label.as_deref(),
        Some("feat/native")
    );
    click(&mut rt, "option0");
    assert_eq!(
        rt.state.live.as_ref().unwrap().panels.overlay(),
        Some(crate::panels::Screen::Worktrees)
    );
    click(&mut rt, "worktree-branch");
    key(&mut rt, Key::Enter, Mods::default());
    let (request, command) = rt
        .state
        .live
        .as_mut()
        .unwrap()
        .app
        .commands()
        .into_iter()
        .find(|(_, c)| matches!(c, Command::Task(Task::CreateWorktree { .. })))
        .expect("Enter submits the form");
    assert!(
        matches!(command, Command::Task(Task::CreateWorktree { project, branch, base, .. })
        if project == "/projects/caelum" && branch == "feat/café" && base == "feat/native")
    );
    let mut open = None;
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.panels.launch_provider = caelum_core::application::Provider::Codex;
        l.apply(Event::Completed(request, Ok(Reply::Task(TaskReply::Worktree(serde_json::from_value(serde_json::json!({
            "path":"/linked","project":{"path":"/linked","name":"Linked"},"branch":"feat/café","main":false,"locked":null,"prunable":null,"available":true
        })).unwrap())))));
        open = Some(l.app.commands().into_iter().find(|(_, c)| matches!(c, Command::Open(_))).unwrap().0);
    });
    advance(&mut rt, 0.1);
    click(&mut rt, "worktree-branch");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(
        !rt.state
            .live
            .as_mut()
            .unwrap()
            .app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Task(Task::CreateWorktree { .. })))
    );
    rt.update(|s, _| {
        s.live.as_mut().unwrap().apply(Event::Completed(
            open.unwrap(),
            Ok(Reply::Project(caelum_protocol::ProjectInfo {
                path: "/linked".into(),
                name: "Linked".into(),
            })),
        ));
    });
    advance(&mut rt, 0.3);
    let l = rt.state.live.as_ref().unwrap();
    assert!(l.panels.overlay().is_none());
    assert_eq!(
        l.app.sessions[l.app.selected.unwrap()].scope.provider,
        caelum_core::application::Provider::OpenCode
    );
    assert!(element(&rt, &format!("live-draft-{}", l.app.selected.unwrap())).focused);
}

#[test]
fn worktree_form_scrolls_error_and_setup_preview_without_clipping() {
    let mut rt = design_runtime("worktrees-error", (800.0, 620.0));
    rt.update(|s, _| {
        crate::worktree::open(
            s,
            "/projects/caelum".into(),
            caelum_core::application::Provider::OpenCode,
        );
        let app = &mut crate::live::live_mut(s).app;
        let request = app
            .commands()
            .into_iter()
            .find_map(|(id, command)| {
                matches!(
                    command,
                    caelum_core::application::Command::Task(
                        caelum_core::application::Task::Worktrees { .. }
                    )
                )
                .then_some(id)
            })
            .expect("worktree refresh request");
        app.apply(caelum_core::application::Event::Completed(
            request,
            Err("Couldn't read branches".into()),
        ));
        let checkout = app.services.checkouts.get_mut("/projects/caelum").unwrap();
        checkout.project_config = Some(
            caelum_core::project_config::ProjectConfig::parse(
                "[worktree]\nsetup = [\"pnpm install\", \"direnv allow\"]\n",
            )
            .unwrap(),
        );
    });
    advance(&mut rt, 0.3);
    assert!(
        rt.elements()
            .iter()
            .any(|e| { e.text.as_deref() == Some("Couldn't create worktree") })
    );
    reveal(&mut rt, "worktree-setup-preview");
    let preview = element(&rt, "worktree-setup-preview");
    assert!(
        preview
            .rect
            .into_iter()
            .zip(preview.visible)
            .all(|(a, b)| (a - b).abs() < 1.0),
        "setup preview clipped: {preview:?}"
    );
    reveal(&mut rt, "create-worktree");
    assert!(element(&rt, "create-worktree").visible[3] > 0.0);
}

#[test]
fn leaving_inline_creation_ignores_both_pending_creation_and_pending_open() {
    use crate::live::{live, live_mut};
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};
    use caelum_protocol::{GitWorktree, ProjectInfo};

    for created in [false, true] {
        let mut rt = design_runtime("worktree-create", (800., 620.));
        let selected = live(&rt.state).app.selected;
        key(&mut rt, Key::Enter, Mods::default());
        let request = live_mut(&mut rt.state)
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Task(Task::CreateWorktree { .. })))
            .unwrap()
            .0;
        let project = ProjectInfo {
            path: "/new-worktree".into(),
            name: "New worktree".into(),
        };
        let tree = GitWorktree {
            path: project.path.clone(),
            project: project.clone(),
            branch: Some("example-work".into()),
            main: false,
            available: true,
            label: None,
            locked: None,
            prunable: None,
        };
        let complete = |rt: &mut Runtime<Workspace>| {
            rt.update(|s, _| {
                live_mut(s).apply(Event::Completed(
                    request,
                    Ok(Reply::Task(TaskReply::Worktree(tree.clone()))),
                ))
            });
            advance(rt, 0.1);
        };
        if created {
            complete(&mut rt);
        }
        click(&mut rt, "workspace-back");
        if !created {
            complete(&mut rt);
        }
        let open = live_mut(&mut rt.state)
            .app
            .commands()
            .into_iter()
            .find(|(_, c)| matches!(c, Command::Open(path) if path == &project.path));
        assert_eq!(open.is_some(), created);
        if let Some((id, _)) = open {
            rt.update(|s, _| {
                live_mut(s).apply(Event::Completed(id, Ok(Reply::Project(project.clone()))))
            });
        }
        assert_eq!(live(&rt.state).app.selected, selected);
        assert!(live(&rt.state).panels.overlay().is_none());
    }
}

#[test]
fn external_and_missing_worktrees_are_removable_in_the_manager() {
    use crate::live::live_mut;
    use caelum_core::application::{Command, Task};

    let mut rt = design_runtime("sidebar-worktrees-projects", (1280., 900.));
    let missing = "/scratch/missing-checkout";
    rt.update(|s, _| {
        let l = live_mut(s);
        let listing = l
            .app
            .services
            .checkouts
            .get_mut("/projects/caelum")
            .unwrap()
            .worktrees
            .as_mut()
            .unwrap();
        listing.worktrees.push(
            serde_json::from_value(serde_json::json!({
                "path": missing,
                "project": {"path": missing, "name": "missing-checkout"},
                "branch": "fix/missing",
                "main": false,
                "locked": null,
                "prunable": "gitdir file points to non-existent location",
                "available": false
            }))
            .unwrap(),
        );
    });
    advance(&mut rt, 0.2);

    click(
        &mut rt,
        &crate::code_view::source_key("/projects/caelum", "manage-worktrees"),
    );

    for path in ["/scratch/external-review", missing] {
        let remove_key = crate::code_view::source_key(path, "remove-worktree");
        let rename_key = crate::code_view::source_key(path, "rename-worktree");
        assert!(rt.find(&rename_key).is_none());
        reveal(&mut rt, &remove_key);
        click(&mut rt, &remove_key);
        assert!(
            live_mut(&mut rt.state)
                .app
                .commands()
                .iter()
                .any(|(_, c)| matches!(
                    c,
                    Command::Task(Task::RemoveWorktree { project, path: target })
                        if project == "/projects/caelum" && target == path
                )),
            "expected RemoveWorktree for {path}"
        );
    }
}

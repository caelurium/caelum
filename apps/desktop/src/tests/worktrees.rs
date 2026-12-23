use super::*;

mod selection;

#[test]
fn overview_creation_is_inline_and_back_restores_a_destination_search() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    click(&mut rt, "nav-overview");
    click(&mut rt, "overview-tab-worktrees");
    fill(&mut rt, "overview-search", "RUNE fix/ navigation");
    assert!(
        rt.find(&crate::code_view::source_key(
            "/worktrees/rune/key-navigation",
            "manage-checkout"
        ))
        .is_some()
    );
    assert!(
        rt.find(&crate::code_view::source_key(
            "/projects/caelum",
            "manage-checkout"
        ))
        .is_none()
    );
    let root = "/projects/rune";
    let add = crate::code_view::source_key(root, "manager-new-worktree");
    reveal(&mut rt, &add);
    click(&mut rt, &add);
    assert!(crate::live::live(&rt.state).panels.overlay().is_none());
    assert!(rt.find("worktree-branch").is_some());
    fill(&mut rt, "worktree-branch", "fix/navigation-focus");
    click(&mut rt, "overview-search-clear");
    reveal(&mut rt, "worktree-branch");
    assert_eq!(
        element(&rt, "worktree-branch").text.as_deref(),
        Some("fix/navigation-focus")
    );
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
    assert!(p.shows_destinations());
    assert_eq!(p.query.text, "rune");
}

#[test]
fn overview_search_opens_the_matching_worktree_instead_of_the_parent_checkout() {
    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    click(&mut rt, "nav-overview");
    advance(&mut rt, 0.3);
    let search = element(&rt, "overview-search").rect;
    click(&mut rt, "overview-tab-worktrees");
    advance(&mut rt, 0.2);
    assert_eq!(element(&rt, "overview-search").rect, search);
    fill(&mut rt, "overview-search", "rune fix/ navigation");
    let path = "/worktrees/rune/key-navigation";
    assert!(element(&rt, &crate::code_view::source_key(path, "manage-checkout")).item_selected);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        crate::live::live(&rt.state).app.active_project.as_deref(),
        Some(path)
    );
}

#[test]
fn overview_worktree_actions_and_refresh_follow_the_filtered_project() {
    use crate::code_view::source_key;
    use caelum_core::application::{Command, Task};

    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    click(&mut rt, "nav-overview");
    click(&mut rt, "overview-tab-worktrees");
    fill(&mut rt, "overview-search", "rune fix/ navigation");
    let path = "/worktrees/rune/key-navigation";
    let actions = source_key(path, "worktree-actions");
    click(&mut rt, &actions);
    assert!(rt.find(&source_key(path, "rename-worktree")).is_some());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, &actions).focused);

    crate::live::live_mut(&mut rt.state).app.commands();
    click(&mut rt, "overview-refresh");
    let refreshed: Vec<_> = crate::live::live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .filter_map(|(_, command)| match command {
            Command::Task(Task::Worktrees { project, .. }) => Some(project),
            _ => None,
        })
        .collect();
    assert_eq!(refreshed, ["/projects/rune"]);
    assert!(element(&rt, &source_key(path, "manage-checkout")).item_selected);
}

#[test]
fn pending_worktree_changes_invalidate_the_highlight_and_prevent_stale_split_actions() {
    use caelum_core::application::Task;
    let root = "/projects/rune";
    let path = "/worktrees/rune/key-navigation";
    for task in [
        Task::RemoveWorktree {
            project: root.into(),
            path: path.into(),
            discard: None,
        },
        Task::RenameWorktree {
            project: root.into(),
            path: path.into(),
            name: "keyboard".into(),
            directory: "/worktrees/rune/keyboard".into(),
        },
    ] {
        let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
        rt.update(|s, _| crate::palette::open(s));
        advance(&mut rt, 0.2);
        fill(&mut rt, "palette-search", "rune fix/ navigation");
        assert!(element(&rt, "palette-item-0").item_selected);
        rt.update(|s, _| crate::live::live_mut(s).app.task(task));
        advance(&mut rt, 0.2);
        assert!(rt.find("palette-item-0").is_none());
        key(&mut rt, Key::Enter, Mods::default());
        rt.update(|s, _| {
            crate::split::open_checkout(s, path, crate::split::SplitOrientation::Horizontal)
        });
        let l = crate::live::live(&rt.state);
        assert!(l.panels.palette().is_some());
        assert!(!l.split.is_open());
        assert_eq!(l.app.selected, Some(0));
    }
}

#[test]
fn managed_worktrees_keep_parent_groups_in_navigation_search_and_actions() {
    use caelum_core::application::{Command, Task};
    for size in [(800.0, 620.0), (1280.0, 1000.0)] {
        let mut rt = design_runtime("sidebar-worktrees-projects", size);
        show_launcher(&mut rt);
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
        let mut rt = design_runtime("sidebar-worktrees-projects", size);
        show_launcher(&mut rt);
        click(
            &mut rt,
            &crate::code_view::source_key("/projects/caelum", "launch-manage-worktrees"),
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
fn worktree_management_keeps_its_project_and_missing_rows_cannot_navigate() {
    let mut rt = design_runtime("sidebar-worktrees-many", (800.0, 620.0));
    let root = "/projects/caelum";
    show_launcher(&mut rt);
    click(
        &mut rt,
        &crate::code_view::source_key(root, "launch-manage-worktrees"),
    );
    let missing = crate::code_view::source_key("/projects/caelum-task-11", "manage-checkout");
    assert!(!element(&rt, &missing).focusable);
    let last = crate::code_view::source_key("/projects/caelum-task-10", "manage-checkout");
    assert!(rt.accessibility_action(&last, rune::accesskit::Action::Focus, None));
    let selected = rt.state.live.as_ref().unwrap().app.selected;
    reveal(&mut rt, &last);
    let row = element(&rt, &last);
    assert!(row.focusable && row.visible[3] >= 41.0, "{row:?}");
    assert_eq!(rt.state.live.as_ref().unwrap().app.selected, selected);
    rt.update(|s, _| {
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
    show_launcher(&mut rt);
    click(
        &mut rt,
        &crate::code_view::source_key("/projects/caelum", "launch-manage-worktrees"),
    );
    click(&mut rt, "manager-refresh-worktrees");
    assert!(rt.state.live.as_mut().unwrap().app.commands().iter().any(|(_, c)| matches!(c, Command::Task(Task::Worktrees { project, .. }) if project == "/projects/caelum")));
}

#[test]
fn worktree_labels_can_be_edited_from_the_checkout_list() {
    use caelum_core::application::{Command, Task};
    let mut rt = design_runtime("worktrees", (800.0, 620.0));
    let path = "/Users/oscar/.caelum/worktrees/caelum-7d0420ab/feat-native";
    let rename_key = crate::code_view::source_key(path, "rename-worktree");
    let name_key = crate::code_view::source_key(path, "rename-worktree-name");
    let save_key = crate::code_view::source_key(path, "save-worktree-name");
    let actions = crate::code_view::source_key(path, "worktree-actions");
    click(&mut rt, &actions);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, &actions).focused);
    click(&mut rt, &actions);
    assert!(element(&rt, &rename_key).visible[3] > 0.0);
    click(&mut rt, &rename_key);
    assert!(element(&rt, &name_key).focused);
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
    show_launcher(&mut rt);
    click(
        &mut rt,
        &crate::code_view::source_key("/projects/caelum", "launch-manage-worktrees"),
    );
    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.text)
        .collect();
    assert!(texts.iter().any(|text| text.contains("Merged PR #42")));
    assert!(texts.iter().any(|text| text.contains("Closed PR #43")));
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
    use caelum_protocol::WorktreeLifecycleFlag::*;
    use caelum_protocol::{WorktreeLifecycle, WorktreeLifecycleFlag, WorktreeLifecycleSnapshot};
    let lifecycle =
        |name: &str, pr: Option<u64>, flags: &[WorktreeLifecycleFlag]| WorktreeLifecycle {
            path: format!("/worktrees/caelum/{name}"),
            branch: Some(format!("feat/{name}")),
            head_oid: "0123456789abcdef".into(),
            pr_number: pr,
            flags: flags.to_vec(),
        };
    let snapshot = WorktreeLifecycleSnapshot {
        project: "/projects/caelum".into(),
        worktrees: vec![
            lifecycle("merged", Some(12), &[Merged]),
            lifecycle("closed", Some(13), &[Closed]),
            lifecycle("stale", None, &[CleanIdle]),
            lifecycle("dirty", Some(14), &[Merged, Dirty]),
            lifecycle("unpushed", None, &[Unpushed]),
            lifecycle("running", Some(15), &[Merged, Running]),
            lifecycle("queued", Some(16), &[Merged, Queued]),
            lifecycle("command", Some(17), &[Merged, Runner]),
            lifecycle("ignored", Some(18), &[Merged, Ignored]),
            lifecycle("cache", Some(19), &[Merged, DisposableIgnored]),
            lifecycle("locked", None, &[Locked]),
            lifecycle("missing", None, &[Unavailable]),
        ],
    };
    let preview =
        crate::checkouts::lifecycle::PrunePreview::capture("/projects/caelum", &snapshot).unwrap();
    assert_eq!(preview.targets.len(), 2);
    assert_eq!(preview.targets[0].path, "/worktrees/caelum/merged");
    assert_eq!(preview.targets[0].branch.as_deref(), Some("feat/merged"));
    assert_eq!(preview.targets[1].path, "/worktrees/caelum/cache");
    assert_eq!(preview.skipped.len(), 10);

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
    assert!(texts.iter().any(|text| text == "/worktrees/caelum/ignored"));
    assert!(
        texts
            .iter()
            .any(|text| text.contains("disposable files removed"))
    );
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
        "ignored files not marked disposable",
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
fn dirty_worktree_deletion_requires_a_separate_confirmation_for_the_clicked_path() {
    use crate::live::live_mut;
    use caelum_core::application::{Command, Event, Reply, Task, TaskReply};

    let mut rt = design_runtime("worktree-discard", (800., 620.));
    let project = "/projects/caelum";
    let changes = live_mut(&mut rt.state)
        .app
        .worktree_discard()
        .unwrap()
        .1
        .clone();
    let path = &changes.path;
    for name in [".env", "src/main.rs", "tmp/dev.db"] {
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some(name))
        );
    }
    let actions = crate::code_view::source_key(path, "worktree-actions");
    let delete = crate::code_view::source_key(path, "remove-worktree");
    assert!(element(&rt, "cancel-discard-worktree").focused);
    for cancel in ["escape", "button"] {
        if cancel == "escape" {
            key(&mut rt, Key::Escape, Mods::default());
        } else {
            click(&mut rt, "cancel-discard-worktree");
        }
        advance(&mut rt, 0.3);
        let app = &mut live_mut(&mut rt.state).app;
        assert!(app.worktree_discard().is_none());
        assert!(
            !app.commands()
                .iter()
                .any(|(_, c)| matches!(c, Command::Task(Task::RemoveWorktree { .. })))
        );
        assert!(
            app.managed_worktrees(project)
                .any(|tree| tree.path == *path)
        );

        click(&mut rt, &actions);
        assert!(element(&rt, &delete).focusable);
        click(&mut rt, &delete);
        rt.update(|s, _| {
            let l = live_mut(s);
            let (id, _) = l.app.commands().into_iter().find(|(_, c)| matches!(
                c, Command::Task(Task::RemoveWorktree { path: target, discard: None, .. }) if target == path
            )).unwrap();
            l.apply(Event::Completed(id, Ok(Reply::Task(TaskReply::WorktreeChanges(changes.clone())))));
        });
        advance(&mut rt, 0.3);
        assert!(rt.elements().iter().any(|e| e.text.as_ref() == Some(path)));
        assert!(element(&rt, "cancel-discard-worktree").focused);
    }
    click(&mut rt, "confirm-discard-worktree");
    let app = &mut live_mut(&mut rt.state).app;
    assert!(app.worktree_discard().is_none());
    assert!(app.commands().iter().any(|(_, c)| matches!(
        c, Command::Task(Task::RemoveWorktree { project: root, path: target, discard: Some(reviewed) })
        if root == project && target == path && reviewed == &changes
    )));
    assert!(
        app.managed_worktrees(project)
            .any(|tree| tree.path == *path)
    );
    assert!(
        app.services
            .pending_worktree_change(project, path)
            .is_some()
    );
}

#[test]
fn worktree_discard_rechecks_locks_pending_mutations_and_new_drafts() {
    use crate::live::live_mut;
    use caelum_core::application::{Command, Provider, Scope, Task};
    for change in ["lock", "rename", "draft"] {
        let mut rt = design_runtime("worktree-discard", (800., 620.));
        rt.update(|s, _| {
            let app = &mut live_mut(s).app;
            let path = app.worktree_discard().unwrap().1.path.clone();
            let project = "/projects/caelum";
            match change {
                "lock" => {
                    let listing = app
                        .services
                        .checkouts
                        .get_mut(project)
                        .unwrap()
                        .worktrees
                        .as_mut()
                        .unwrap();
                    listing
                        .worktrees
                        .iter_mut()
                        .find(|tree| tree.path == path)
                        .unwrap()
                        .locked = Some("In use".into());
                }
                "rename" => app.task(Task::RenameWorktree {
                    project: project.into(),
                    path,
                    name: "In use".into(),
                    directory: String::new(),
                }),
                _ => {
                    let session = app.new_session(Scope {
                        provider: Provider::Codex,
                        project: path,
                    });
                    app.sessions[session].draft = "Keep this".into();
                }
            }
        });
        click(&mut rt, "confirm-discard-worktree");
        let app = &mut live_mut(&mut rt.state).app;
        assert!(app.worktree_discard().is_none());
        assert!(
            !app.commands()
                .iter()
                .any(|(_, c)| matches!(c, Command::Task(Task::RemoveWorktree { .. })))
        );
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

    show_launcher(&mut rt);
    click(
        &mut rt,
        &crate::code_view::source_key("/projects/caelum", "launch-manage-worktrees"),
    );

    for path in ["/scratch/external-review", missing] {
        let remove_key = crate::code_view::source_key(path, "remove-worktree");
        let rename_key = crate::code_view::source_key(path, "rename-worktree");
        let actions = crate::code_view::source_key(path, "worktree-actions");
        reveal(&mut rt, &actions);
        click(&mut rt, &actions);
        assert!(!element(&rt, &rename_key).focusable);
        reveal(&mut rt, &remove_key);
        click(&mut rt, &remove_key);
        assert!(
            live_mut(&mut rt.state)
                .app
                .commands()
                .iter()
                .any(|(_, c)| matches!(
                    c,
                    Command::Task(Task::RemoveWorktree { project, path: target, discard: None })
                        if project == "/projects/caelum" && target == path
                )),
            "expected RemoveWorktree for {path}"
        );
    }
}

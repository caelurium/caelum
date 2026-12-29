use super::*;
use crate::live::{live, live_mut};
use caelum_core::application::{Command, Task};

fn select_task_worktrees(rt: &mut Runtime<Workspace>) {
    for path in ["/projects/caelum-task-0", "/projects/caelum-task-1"] {
        let key = crate::code_view::source_key(path, "select-worktree");
        reveal(rt, &key);
        click(rt, &key);
    }
}

fn removed_paths(rt: &mut Runtime<Workspace>) -> Vec<String> {
    let mut removed: Vec<_> = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .filter_map(|(_, command)| match command {
            Command::Task(Task::RemoveWorktree {
                path,
                discard: None,
                ..
            }) => Some(path),
            _ => None,
        })
        .collect();
    removed.sort();
    removed
}

#[test]
fn project_picker_new_worktree_uses_the_conversation_provider() {
    use caelum_core::application::Provider;

    let mut rt = design_runtime("sidebar-worktrees-projects", (800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[0].scope.provider = Provider::OpenCode;
        l.panels.launch_provider = Provider::Codex;
    });
    click(&mut rt, "open-launcher");
    click(&mut rt, "picker-manage");
    click(
        &mut rt,
        &crate::code_view::source_key("/projects/caelum", "launch-worktree"),
    );
    let l = live(&rt.state);
    assert!(l.panels.worktree().is_some());
    assert_eq!(l.checkouts.provider, Provider::OpenCode);
}

#[test]
fn bulk_delete_only_submits_selected_managed_paths_after_confirmation() {
    let mut rt = design_runtime("sidebar-worktrees-many", (800., 620.));
    rt.update(|s, _| crate::checkouts::manage(s, "/projects/caelum".into()));
    advance(&mut rt, 0.3);
    let first = crate::code_view::source_key("/projects/caelum-native", "select-worktree");
    click(&mut rt, &first);
    click(&mut rt, "worktrees-select-all");
    assert!(!element(&rt, "worktrees-delete").focusable);
    click(&mut rt, "worktrees-clear");
    select_task_worktrees(&mut rt);
    reveal(&mut rt, "worktrees-delete");
    assert!(element(&rt, "worktrees-delete").focusable);
    click(&mut rt, "worktrees-delete");
    let app = &mut rt.state.live.as_mut().unwrap().app;
    assert!(
        !app.commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::Task(Task::RemoveWorktree { .. })))
    );
    click(&mut rt, "worktrees-delete");
    assert_eq!(
        removed_paths(&mut rt),
        ["/projects/caelum-task-0", "/projects/caelum-task-1"]
    );
}

#[test]
fn overview_worktrees_supports_bulk_select_and_delete() {
    let mut rt = design_runtime("sidebar-worktrees-many", (800., 620.));
    overview_shortcut(&mut rt);
    click(&mut rt, "overview-tab-worktrees");
    advance(&mut rt, 0.2);
    select_task_worktrees(&mut rt);
    let delete = crate::code_view::source_key("/projects/caelum", "worktrees-delete");
    reveal(&mut rt, &delete);
    assert!(element(&rt, &delete).focusable);
    click(&mut rt, &delete);
    click(&mut rt, &delete);
    assert_eq!(
        removed_paths(&mut rt),
        ["/projects/caelum-task-0", "/projects/caelum-task-1"]
    );
}

#[test]
fn composer_quick_create_retargets_draft_without_opening_worktree_form() {
    use caelum_core::application::{Event, Reply, TaskReply};
    let mut rt = live_runtime_size((1000., 700.));
    let project = live(&rt.state).app.sessions[0].scope.project.clone();
    rt.update(|s, _| {
        let l = live_mut(s);
        install_worktrees(
            l,
            &project,
            &["main"],
            Some("work/session-1"),
            serde_json::json!([{
                "path": project,
                "project": {"name": "Project", "path": project},
                "branch": "main",
                "main": true,
                "available": true
            }]),
        );
        let provider = l.app.sessions[0].scope.provider;
        l.app.new_thread(
            caelum_core::application::Scope {
                project: project.clone(),
                provider,
            },
            None,
        );
        l.sync_editors();
    });
    advance(&mut rt, 0.2);
    let draft = live(&rt.state).app.selected.unwrap();
    click(&mut rt, "composer-branch");
    click(&mut rt, "checkout-quick-new");
    assert!(live(&rt.state).panels.overlay().is_none());
    let req = create_worktree_request(live_mut(&mut rt.state), "work/session-1");
    rt.update(|s, _| {
        live_mut(s).apply(Event::Completed(
            req,
            Ok(Reply::Task(TaskReply::Worktree(
                serde_json::from_value(serde_json::json!({
                    "path": "/worktrees/work-session-1",
                    "project": {"path": "/worktrees/work-session-1", "name": "work-session-1"},
                    "branch": "work/session-1",
                    "main": false,
                    "available": true
                }))
                .unwrap(),
            ))),
        ));
    });
    let l = live(&rt.state);
    assert_eq!(
        l.app.sessions[draft].scope.project,
        "/worktrees/work-session-1"
    );
    assert_eq!(l.app.sessions[draft].error, None);
}

#[test]
fn default_worktree_uses_session_title_as_display_name() {
    let mut rt = live_runtime_size((800., 620.));
    let tree: caelum_protocol::GitWorktree = serde_json::from_value(serde_json::json!({
        "path": "/worktrees/work-session-18",
        "project": {"path": "/worktrees/work-session-18", "name": "work-session-18"},
        "branch": "work/session-18",
        "main": false,
        "available": true
    }))
    .unwrap();
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let idx = app.new_session(caelum_core::application::Scope {
            project: "/worktrees/work-session-18".into(),
            provider: caelum_core::application::Provider::OpenCode,
        });
        app.sessions[idx].title = "Fix worktree switching".into();
    });
    assert_eq!(
        crate::checkouts::display_name(&live(&rt.state).app, &tree),
        "Fix worktree switching"
    );
    let mut renamed = tree;
    renamed.label = Some("Custom label".into());
    assert_eq!(
        crate::checkouts::display_name(&live(&rt.state).app, &renamed),
        "Custom label"
    );
}

//! Project worktrees stay visible in navigation, with independent session ownership.
pub(crate) mod lifecycle;

pub(crate) use lifecycle::poll as poll_cleanup;

use std::collections::HashSet;

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    quiet_button, ui,
};
use caelum_core::application::{Task, Workspace as Application};
use caelum_protocol::GitWorktree;
use rune::{El, ScrollSpec, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

#[derive(Default)]
pub struct State {
    requested: HashSet<String>,
    watched: Vec<String>,
    pub project: Option<String>,
    pub prune: Option<lifecycle::PrunePreview>,
}

impl State {
    pub fn sync_runtime(
        &mut self,
        app: &mut Application,
        runtime: &mut caelum_core::application::Runtime,
    ) -> bool {
        if app
            .projects
            .iter()
            .map(|p| p.path.as_str())
            .eq(self.watched.iter().map(String::as_str))
        {
            return false;
        }
        self.watched = app.projects.iter().map(|p| p.path.clone()).collect();
        runtime.watch_checkouts(self.watched.clone());
        self.sync(app)
    }

    pub fn sync(&mut self, app: &mut Application) -> bool {
        self.requested.retain(|path| app.project_is_open(path));
        let roots: Vec<_> = app
            .projects
            .iter()
            .filter(|p| app.group_path(&p.path) == p.path)
            .map(|p| p.path.clone())
            .collect();
        let mut changed = false;
        for project in roots {
            if !self.requested.insert(project.clone()) {
                continue;
            }
            let task = refresh_task(app, &project);
            if app.services.worktrees(&project).is_none()
                && !app.services.busy(&task)
                && app.services.error(&task).is_none()
            {
                app.task(task);
                changed = true;
            }
        }
        changed
    }
}

fn refresh_task(app: &Application, project: &str) -> Task {
    Task::Worktrees {
        project: project.into(),
        directory: app.preferences.worktree_directory.clone(),
    }
}

pub fn manage(s: &mut Workspace, project: String) {
    let l = live_mut(s);
    l.feed.close();
    let project = l.app.group_path(&project).to_owned();
    refresh(l, &project);
    l.checkouts.prune = None;
    l.checkouts.project = Some(project);
    l.panels.set_overlay(Some(Screen::Worktrees));
}

fn refresh(l: &mut Live, project: &str) {
    l.app.task(refresh_task(&l.app, project));
    lifecycle::refresh(&mut l.app, project);
}

pub fn removal(app: &Application, project: &str, path: &str) -> Option<Task> {
    if !app.project_is_open(project)
        || !app
            .managed_worktrees(project)
            .any(|tree| tree.path == path && tree.locked.is_none())
    {
        return None;
    }
    let task = Task::RemoveWorktree {
        project: project.into(),
        path: path.into(),
    };
    let rename = Task::RenameWorktree {
        project: project.into(),
        path: path.into(),
        name: String::new(),
        directory: String::new(),
    };
    (!app.services.busy(&task) && !app.services.busy(&rename)).then_some(task)
}

fn is_removing(app: &Application, project: &str, path: &str) -> bool {
    app.services.busy(&Task::RemoveWorktree {
        project: project.into(),
        path: path.into(),
    })
}

fn is_renaming_task(app: &Application, project: &str, path: &str) -> bool {
    app.services.busy(&Task::RenameWorktree {
        project: project.into(),
        path: path.into(),
        name: String::new(),
        directory: String::new(),
    })
}

pub(crate) fn navigation_path(l: &Live) -> Option<&str> {
    if l.panels.screen == Screen::Home {
        l.app.home.draft.project.as_deref()
    } else {
        l.app.active_project.as_deref()
    }
}

pub fn select_project(s: &mut Workspace, path: &str) {
    let l = live_mut(s);
    if l.panels.screen == Screen::Home {
        crate::home::select_destination(l, Some(path));
        return;
    }
    let trace = l.latency.begin("project");
    if l.app.select_project(path) {
        l.latency.track(trace, l.app.selected, true);
        show_selected(l);
    }
}

pub fn select(s: &mut Workspace, path: &str) {
    let l = live_mut(s);
    if l.panels.screen == Screen::Home {
        crate::home::select_destination(l, Some(path));
        return;
    }
    let trace = l.latency.begin("checkout");
    if l.app.select_checkout(path) {
        l.latency.track(trace, l.app.selected, true);
        show_selected(l);
    }
}

fn show_selected(l: &mut crate::live::Live) {
    l.feed.close();
    l.sync_editors();
    l.panels.screen = Screen::Conversation;
    l.panels.set_overlay(None);
    l.panels.archived = false;
    l.session_menu = None;
    l.app.task(Task::Git {
        project: l.app.active_project.clone().unwrap(),
    });
    l.app.refresh_files();
}

pub fn status(app: &Application, tree: &GitWorktree) -> String {
    if !tree.available {
        return "Missing checkout".into();
    }
    let path = &tree.project.path;
    let attention = app
        .approvals
        .iter()
        .filter(|p| &p.project_path == path)
        .count()
        + app
            .questions
            .iter()
            .filter(|p| &p.project_path == path)
            .count();
    let sessions: Vec<_> = app
        .sessions
        .iter()
        .filter(|s| &s.scope.project == path && !s.archived() && !s.forgotten())
        .collect();
    let working = sessions
        .iter()
        .filter(|s| s.working() || !s.shells.is_empty())
        .count();
    let queued: usize = sessions
        .iter()
        .map(|s| s.queue.len() + s.inbox.items.len())
        .sum();
    let detail = if attention > 0 {
        format!("{attention} need attention")
    } else if working > 0 {
        format!("{working} working")
    } else if queued > 0 {
        format!("{queued} queued")
    } else if sessions.iter().any(|s| s.unread) {
        "Unread activity".into()
    } else if tree.locked.is_some() {
        "Locked".into()
    } else if sessions.is_empty() {
        "No sessions yet".into()
    } else {
        format!(
            "{} session{}",
            sessions.len(),
            if sessions.len() == 1 { "" } else { "s" }
        )
    };
    if tree.main {
        format!("Main checkout · {detail}")
    } else {
        detail
    }
}

pub fn name(tree: &GitWorktree) -> &str {
    if let Some(label) = tree.label.as_deref() {
        return label;
    }
    std::path::Path::new(&tree.path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&tree.path)
}

pub fn project_name<'a>(app: &'a Application, project: &'a str) -> &'a str {
    app.projects
        .iter()
        .find(|p| p.path == project)
        .map(|p| p.name.as_str())
        .unwrap_or_else(|| project.rsplit('/').next().unwrap_or(project))
}

fn owner(s: &Workspace) -> Option<&str> {
    let l = live(s);
    l.checkouts
        .project
        .as_deref()
        .or(l.app.active_project.as_deref())
}

pub fn manager_height(s: &Workspace) -> f32 {
    let l = live(s);
    let app = &l.app;
    let project = owner(s);
    let count = project.map_or(0, |project| app.managed_worktrees(project).count());
    let has_error = project.is_some_and(|project| error(app, project).is_some());
    let editing = project.is_some_and(|project| {
        app.managed_worktrees(project)
            .any(|tree| crate::worktree::is_renaming(s, &tree.path))
    });
    let preview = l
        .checkouts
        .prune
        .as_ref()
        .filter(|preview| project == Some(preview.project.as_str()))
        .map_or(0.0, |preview| {
            92.0 + preview.targets.len() as f32 * 42.0
                + if preview.skipped.is_empty() {
                    0.0
                } else {
                    28.0 + preview.skipped.len() as f32 * 32.0
                }
        });
    let report = project
        .and_then(|project| app.worktree_prune_report(project))
        .map_or(0.0, |report| {
            52.0 + (report.removed.len() + report.skipped.len()) as f32 * 22.0
        });
    (132.0
        + count as f32 * 65.0
        + if editing { 44.0 } else { 0.0 }
        + if has_error { 96.0 } else { 0.0 }
        + preview
        + report)
        .clamp(240.0, 580.0)
}

pub fn error<'a>(app: &'a Application, project: &str) -> Option<&'a str> {
    app.services
        .error(&Task::CreateWorktree {
            project: project.into(),
            branch: String::new(),
            base: String::new(),
            directory: String::new(),
        })
        .or_else(|| app.services.error(&refresh_task(app, project)))
        .or_else(|| {
            app.services
                .checkouts
                .get(project)
                .and_then(|c| c.error.as_deref())
        })
}

pub fn manager(s: &Workspace, k: &Kit) -> El {
    let app = &live(s).app;
    let Some(project) = owner(s) else {
        return ui::empty(
            "Open a project",
            "Choose a project to create a Caelum worktree.",
            k,
        );
    };
    let parent = project_name(app, project);
    let refresh_job = refresh_task(app, project);
    let creating = app.services.busy(&Task::CreateWorktree {
        project: project.into(),
        branch: String::new(),
        base: String::new(),
        directory: String::new(),
    });
    let idle_days = app.worktree_idle_days();
    let eligible = lifecycle::eligible_count(app.worktree_lifecycle(project));
    let preview_open = live(s)
        .checkouts
        .prune
        .as_ref()
        .is_some_and(|preview| preview.project == project);
    let report = app.worktree_prune_report(project);
    let mut body = col().w_full().h_full().min_h(0.0).gap(12.0).child(
        row()
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(10.0)
            .center_y()
            .radius(8.0)
            .fill(k.c.layer_01)
            .border(1.0, k.c.border_base)
            .child(icon(&ui::FOLDER, 18.0).color(k.c.icon_muted))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(parent).font(k.ty.ui_medium).color(k.c.text_base))
                    .child(ui::caption(project, k).truncate().help(project)),
            )
            .child(
                quiet_button(&ui::REFRESH, "Refresh worktrees and cleanup eligibility")
                    .disabled(app.services.busy(&refresh_job))
                    .on_press({
                        let project = project.to_owned();
                        move |s: &mut Workspace| refresh(live_mut(s), &project)
                    })
                    .build(k)
                    .key("manager-refresh-worktrees"),
            )
            .child(
                ui::Button::new("Prune merged…")
                .variant(ButtonVariant::Outline)
                .disabled(eligible == 0 || preview_open)
                .on_press({
                    let project = project.to_owned();
                    move |s: &mut Workspace| {
                        lifecycle::capture(s, &project);
                    }
                })
                .build(k)
                .h(28.0)
                .px(9.0)
                .label("Prune merged worktrees")
                .help(format!(
                    "{eligible} eligible · preview every path and branch before removing anything"
                ))
                .key("prune-worktrees"),
            ),
    );
    if let Some(error) = error(app, project) {
        body = body.child(ui::notice("Couldn't update worktrees", error, k));
    }
    let mut rows = col()
        .w_full()
        .focus_group()
        .role("list")
        .label(format!("Caelum worktrees for {parent}"));
    let trees: Vec<_> = app.managed_worktrees(project).collect();
    let count = trees.len();
    for (index, tree) in trees.into_iter().enumerate() {
        if index > 0 {
            rows = rows.child(ui::divider(k));
        }
        let current = navigation_path(live(s)) == Some(&tree.project.path);
        let path = tree.project.path.clone();
        let tree_name = name(tree);
        let editing = crate::worktree::is_renaming(s, &tree.path);
        let removing = is_removing(app, project, &tree.path);
        let tree_busy = removing || is_renaming_task(app, project, &tree.path);
        let status = if removing {
            "Removing…".into()
        } else {
            status(app, tree)
        };
        let detail = lifecycle::lifecycle(app, project, &tree.path).map_or_else(
            || {
                format!(
                    "{} · {status}",
                    tree.branch.as_deref().unwrap_or("Detached HEAD")
                )
            },
            |worktree| lifecycle::detail(worktree, idle_days, &status),
        );
        let mut line = row()
            .w_full()
            .gap(4.0)
            .center_y()
            .py(3.0)
            .child(crate::context::worktree(
                ui::choice(tree_name, &detail, current, k)
                    .grow(1.0)
                    .min_w(0.0)
                    .h(58.0)
                    .disabled(!tree.available || tree_busy)
                    .label(format!("Open worktree {tree_name} for {parent}"))
                    .help(format!("{}\n{}\n{detail}", parent, tree.project.path))
                    .key(crate::code_view::source_key(
                        &tree.project.path,
                        "manage-checkout",
                    ))
                    .on_press(move |s: &mut Workspace| select(s, &path)),
                project.into(),
                tree.path.clone(),
                crate::code_view::source_key(&tree.project.path, "manage-checkout"),
            ));
        if !editing && !removing {
            line = line.child(crate::worktree::rename_control(
                s,
                k,
                project.to_owned(),
                &tree.path,
                tree_name,
            ));
        }
        line = line.child(
            ui::Button::new(if removing { "Removing…" } else { "Remove" })
                .variant(ButtonVariant::Danger)
                .disabled(removal(app, project, &tree.path).is_none())
                .on_press({
                    let project = project.to_owned();
                    let path = tree.path.clone();
                    move |s: &mut Workspace| {
                        let app = &mut live_mut(s).app;
                        if let Some(task) = removal(app, &project, &path) {
                            app.task(task);
                        }
                    }
                })
                .build(k)
                .h(28.0)
                .px(8.0)
                .label(format!("Remove worktree {tree_name} from {parent}"))
                .help(
                    tree.locked
                        .as_deref()
                        .unwrap_or("Remove worktree; keep its branch and commits"),
                )
                .key(crate::code_view::source_key(
                    &tree.project.path,
                    "remove-worktree",
                )),
        );
        rows = rows.child(line);
        if editing {
            rows = rows.child(crate::worktree::rename_control(
                s,
                k,
                project.to_owned(),
                &tree.path,
                tree_name,
            ));
        }
    }
    if count == 0 {
        rows = rows.child(
            if app.services.worktrees(project).is_none() && app.services.busy(&refresh_job) {
                ui::skeleton("Loading Caelum worktrees", 2, k)
            } else {
                col()
                    .w_full()
                    .py(20.0)
                    .gap(8.0)
                    .child(
                        row()
                            .center_y()
                            .gap(8.0)
                            .child(icon(&ui::FOLDER, 18.0).color(k.c.icon_muted))
                            .child(
                                text("No Caelum worktrees yet")
                                    .font(k.ty.ui_medium)
                                    .color(k.c.text_base),
                            ),
                    )
                    .child(
                        ui::caption(
                            format!("Create a worktree to work on {parent} in parallel."),
                            k,
                        )
                        .wrap(),
                    )
            },
        );
    }
    let provider = app
        .selected
        .map(|i| &app.sessions[i])
        .filter(|session| app.group_path(&session.scope.project) == project)
        .map_or(app.preferences.default_provider, |session| {
            session.scope.provider
        });
    let mut content = col().w_full().gap(12.0);
    if let Some(report) = report {
        content = content.children(lifecycle::report_view(report, k));
    }
    if preview_open {
        content = content.children(lifecycle::preview_view(s, project, k));
    }
    body.child(
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .key("worktrees-scroll")
            .child(content.child(rows))
            .scroll_bar(k),
    )
    .child(ui::divider(k))
    .child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                ui::Button::new("Open project folder")
                    .icon(&ui::FOLDER)
                    .variant(ButtonVariant::Outline)
                    .on_press({
                        let path = project.to_owned();
                        move |s: &mut Workspace| select(s, &path)
                    })
                    .build(k)
                    .key(crate::code_view::source_key(project, "manage-checkout")),
            )
            .child(rune::el().grow(1.0))
            .child(
                ui::Button::new("New worktree")
                    .icon(&crate::PLUS)
                    .variant(ButtonVariant::Contrast)
                    .disabled(creating)
                    .on_press({
                        let path = project.to_owned();
                        move |s: &mut Workspace| crate::worktree::open(s, path.clone(), provider)
                    })
                    .build(k)
                    .key("manager-new-worktree"),
            ),
    )
}

pub fn sidebar(s: &Workspace, k: &Kit, project: &str) -> Option<(El, f32)> {
    let app = &live(s).app;
    let count = app.managed_worktrees(project).count();
    if count == 0 {
        return None;
    }
    let task = refresh_task(app, project);
    let busy = app.services.busy(&task);
    let error = error(app, project);
    let idle_days = app.worktree_idle_days();
    let parent = project_name(app, project);
    let selected_path = navigation_path(live(s));
    let active = selected_path.is_some_and(|p| app.group_path(p) == project);
    let expanded = app
        .preferences
        .worktree_expanded
        .get(project)
        .copied()
        .unwrap_or(active);
    let toggle_project = project.to_owned();
    let manage_project = project.to_owned();
    let mut body = ui::project_group::group(k)
        .label(format!("Caelum worktrees for {parent}"))
        .key(crate::code_view::source_key(project, "worktree-group"))
        .child(
            row()
                .w_full()
                .h(28.0)
                .center_y()
                .gap(2.0)
                .child(
                    ui::project_group::toggle("Worktrees", count, expanded, k)
                        .key(crate::code_view::source_key(project, "worktrees-toggle"))
                        .label(if expanded {
                            "Hide worktrees"
                        } else {
                            "Show worktrees"
                        })
                        .description(format!("Worktrees belonging to {parent} · {project}"))
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s)
                                .app
                                .preferences
                                .worktree_expanded
                                .insert(toggle_project.clone(), !expanded);
                        }),
                )
                .child(
                    quiet_button(&ui::REFRESH, "Refresh worktrees and cleanup eligibility")
                        .disabled(busy)
                        .on_press({
                            let project = project.to_owned();
                            move |s: &mut Workspace| refresh(live_mut(s), &project)
                        })
                        .build(k)
                        .size(22.0, 24.0)
                        .key(crate::code_view::source_key(project, "refresh-worktrees")),
                )
                .child(
                    quiet_button(&ui::MORE, "Manage and prune worktrees")
                        .on_press(move |s: &mut Workspace| manage(s, manage_project.clone()))
                        .build(k)
                        .size(22.0, 24.0)
                        .key(crate::code_view::source_key(project, "manage-worktrees")),
                ),
        );
    let mut height = 36.0;
    if expanded {
        for tree in app.managed_worktrees(project) {
            let path = tree.project.path.clone();
            let selected = selected_path == Some(&path);
            let branch = tree.branch.as_deref().unwrap_or("Detached HEAD");
            let removing = is_removing(app, project, &tree.path);
            let status = if removing {
                "Removing…".into()
            } else {
                status(app, tree)
            };
            let worktree = lifecycle::lifecycle(app, project, &tree.path);
            let key = crate::code_view::source_key(&tree.project.path, "checkout");
            let mut help = format!("{parent} / {}\n{branch}\n{path}\n{status}", name(tree));
            if let Some(reason) = &tree.locked {
                help.push_str(&format!("\nLocked: {reason}"));
            }
            let badges = worktree
                .filter(|worktree| !lifecycle::badge_flags(worktree).is_empty())
                .map(|worktree| {
                    vec![lifecycle::badges(
                        worktree,
                        &crate::code_view::source_key(&tree.project.path, "lifecycle"),
                        true,
                        k,
                    )]
                })
                .unwrap_or_default();
            if let Some(worktree) = worktree
                && let Some(note) = lifecycle::note(worktree, idle_days)
            {
                help.push_str(&format!("\n{note}"));
            }
            body = body.child(crate::context::worktree(
                ui::project_group::item_with_badges(
                    name(tree),
                    &status,
                    &ui::FOLDER,
                    selected,
                    badges,
                    k,
                )
                .key(key.clone())
                .label(format!("Switch to worktree {}", name(tree)))
                .description(format!(
                    "{parent} · {status} · {}{}",
                    tree.project.path,
                    if selected { " · Current checkout" } else { "" }
                ))
                .help(help)
                .disabled(!tree.available || removing)
                .opacity(if tree.available && !removing {
                    1.0
                } else {
                    0.5
                })
                .on_press(move |s: &mut Workspace| select(s, &path)),
                project.into(),
                tree.path.clone(),
                key,
            ));
            height += 44.0;
        }
    }
    if let Some(error) = error {
        body = body.child(
            ui::caption("Couldn't update worktrees", k)
                .color(k.c.danger.fg)
                .truncate()
                .help(error)
                .px(8.0),
        );
        height += 20.0;
    }
    Some((body, height))
}

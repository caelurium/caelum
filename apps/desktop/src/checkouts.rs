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
use rune::{El, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit};

#[derive(Default)]
pub struct State {
    requested: HashSet<String>,
    watched: Vec<String>,
    pub project: Option<String>,
    pub(crate) provider: caelum_core::application::Provider,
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
    if l.app
        .native_checkout(&project)
        .is_some_and(|c| c.ssh_machine_id().is_some())
    {
        if crate::remote::native::git_ready(l, &project) {
            let provider = crate::worktree::provider(l, &project);
            crate::worktree::open(s, project, provider);
        }
        return;
    }
    let project = l.app.group_path(&project).to_owned();
    l.checkouts.provider = crate::worktree::provider(l, &project);
    refresh(l, &project);
    l.checkouts.prune = None;
    crate::worktree::cancel(l);
    l.checkouts.project = Some(project);
    crate::panels::open_page(l, Screen::Worktrees);
}

fn refresh(l: &mut Live, project: &str) {
    l.app.task(refresh_task(&l.app, project));
    lifecycle::refresh(&mut l.app, project);
}

pub fn removal(app: &Application, project: &str, path: &str) -> Option<Task> {
    if !app.project_is_open(project)
        || lifecycle::lifecycle(app, project, path).is_some_and(|tree| {
            tree.flags.iter().any(|flag| {
                matches!(
                    flag,
                    caelum_protocol::WorktreeLifecycleFlag::Dirty
                        | caelum_protocol::WorktreeLifecycleFlag::Unpushed
                        | caelum_protocol::WorktreeLifecycleFlag::Running
                        | caelum_protocol::WorktreeLifecycleFlag::Queued
                        | caelum_protocol::WorktreeLifecycleFlag::Runner
                        | caelum_protocol::WorktreeLifecycleFlag::Locked
                )
            })
        })
        || !app.services.worktrees(project).is_some_and(|list| {
            list.worktrees
                .iter()
                .any(|tree| !tree.main && tree.path == path && tree.locked.is_none())
        })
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

/// A split's focused checkout can differ from the selected primary tab.
pub(crate) fn focused_project(l: &Live) -> Option<&str> {
    match l.panels.screen {
        Screen::Home => l.app.home.draft.project.as_deref(),
        _ => {
            let session = l.app.sessions.get(crate::split::composer_target(l)?)?;
            (!session.unbound).then_some(session.scope.project.as_str())
        }
    }
}

/// A display label only: a detached checkout has no branch to pass to Git.
pub(crate) fn branch_label<'a>(app: &'a Application, project: &str) -> Option<&'a str> {
    if let Some(git) = app.services.checkouts.get(project)?.git.as_ref() {
        return git
            .branch
            .as_deref()
            .or(git.repository_root.as_ref().map(|_| "Detached HEAD"));
    }
    app.ssh_worktree_branch(project)
}

/// Checkout shown by Home, the focused conversation pane, or the remote screen.
/// Boat runners use the base VM's terminal. Personal machines use the open
/// provider's verified transport, including on an OpenCode-only host.
pub(crate) fn displayed_checkout(l: &Live) -> Option<String> {
    use caelum_core::remote::native::{checkout_id, lane, project_key};
    let project = match l.panels.screen {
        Screen::Remote => return l.app.remote.saved.selected.as_deref().map(project_key),
        Screen::Home | Screen::Conversation => focused_project(l),
        _ if crate::split::composer_target(l).is_some() => focused_project(l),
        _ if l
            .app
            .selected
            .and_then(|index| l.app.sessions.get(index))
            .is_some_and(|session| session.unbound) =>
        {
            None
        }
        _ => navigation_path(l),
    }?;
    Some(match checkout_id(project) {
        Some(id) if l.app.personal_checkout(id) => project_key(lane(project).unwrap_or(id)),
        Some(id) => project_key(id),
        None => project.to_owned(),
    })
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
    select_live(live_mut(s), path);
}

pub(crate) fn select_live(l: &mut Live, path: &str) {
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
    l.sync_editors();
    l.panels.screen = Screen::Conversation;
    l.panels.clear_routes();
    l.panels.set_overlay(None);
    l.panels.archived = false;
    crate::context::close_live(l);
    l.app.task(Task::Git {
        project: l.app.active_project.clone().unwrap(),
    });
    l.app.refresh_files();
}

fn status(app: &Application, tree: &GitWorktree) -> String {
    if !tree.available {
        return "Missing checkout".into();
    }
    let detail = activity(app, tree).unwrap_or_else(|| "No sessions yet".into());
    if tree.main {
        format!("Main checkout · {detail}")
    } else {
        detail
    }
}

pub(crate) fn activity(app: &Application, tree: &GitWorktree) -> Option<String> {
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
    Some(if attention > 0 {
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
        return None;
    } else {
        format!(
            "{} session{}",
            sessions.len(),
            if sessions.len() == 1 { "" } else { "s" }
        )
    })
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
    if let Some(name) = app
        .native_checkout(project)
        .filter(|checkout| checkout.ssh_machine_id().is_some())
        .and_then(|checkout| checkout.machine())
        .map(|machine| machine.name.as_str())
    {
        return name;
    }
    app.projects
        .iter()
        .find(|p| p.path == project)
        .map(|p| p.name.as_str())
        .unwrap_or_else(|| project.rsplit('/').next().unwrap_or(project))
}

/// The exact checkout shown in the Home destination and its Terminal.
pub(crate) fn checkout_label(app: &Application, path: &str) -> String {
    if let Some(source) = app.ssh_source(path)
        && app.projects.iter().any(|p| p.path == source)
    {
        return format!(
            "{} · {}",
            checkout_label(app, source),
            project_name(app, path)
        );
    }
    let root = app.group_path(path);
    let project = project_name(app, root);
    if let Some(personal) = app
        .native_checkout(path)
        .filter(|checkout| checkout.ssh_machine_id().is_some())
    {
        let folder = personal
            .personal_folder()
            .filter(|folder| !folder.is_empty() && *folder != project);
        return folder.map_or_else(
            || project.to_owned(),
            |folder| format!("{project} / {folder}"),
        );
    }
    if root == path {
        return if project.is_empty() { path } else { project }.to_owned();
    }
    let checkout = app
        .managed_worktrees(root)
        .find(|tree| tree.project.path == path);
    let checkout = checkout.map_or_else(|| project_name(app, path), name);
    format!("{project} / {checkout}")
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

pub(crate) fn section(
    s: &Workspace,
    k: &Kit,
    project: &str,
    trees: &[&GitWorktree],
    layers: &mut Vec<El>,
    scoped: bool,
) -> El {
    let app = &live(s).app;
    let key = |name: &str| {
        if scoped {
            name.to_owned()
        } else {
            crate::code_view::source_key(project, name)
        }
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
    let editing_form = live(s)
        .panels
        .worktree()
        .is_some_and(|f| f.project == project);
    let provider = if scoped {
        live(s).checkouts.provider
    } else {
        crate::worktree::provider(live(s), project)
    };
    let add = (!editing_form).then(|| {
        let project_path = project.to_owned();
        ui::Button::new("New worktree")
            .variant(ButtonVariant::Contrast)
            .icon(&crate::PLUS)
            .disabled(creating)
            .on_press(move |s| crate::worktree::open(s, project_path.clone(), provider))
            .build(k)
            .key(key("manager-new-worktree"))
    });
    let mut body = col()
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .py(6.0)
                .gap(10.0)
                .center_y()
                .flex_wrap()
            .child(
                k.interactive(
                    row()
                        .h(32.)
                        .center_y()
                        .gap(8.)
                        .child(live(s).feed.project_badge(app, project, k))
                        .child(text(parent).font(if scoped { crate::theme::page_title() } else { crate::theme::section_title() }).color(k.c.text_base).truncate().min_w(0.0).shrink()),
                )
                .role("button")
                .label(format!("Open project {parent}"))
                .help(project)
                .focusable(true)
                .focus_ring(1.5, 0., k.c.border_focus)
                .grow(1.)
                .min_w(64.)
                .on_press({
                    let path = project.to_owned();
                    move |s: &mut Workspace| select_project(s, &path)
                })
                .key(crate::code_view::source_key(project, "manage-checkout")),
            )
            .child(
                quiet_button(&ui::REFRESH, "Refresh worktrees and cleanup eligibility")
                    .disabled(app.services.busy(&refresh_job))
                    .on_press({
                        let project = project.to_owned();
                        move |s: &mut Workspace| {
                            let l = live_mut(s);
                            l.app.dismiss_worktree_prune_report(&project);
                            refresh(l, &project);
                        }
                    })
                    .build(k)
                    .key(key("manager-refresh-worktrees")),
            )
            .child(
                ui::Button::new("Prune merged")
                .variant(ButtonVariant::GhostMuted)
                .disabled(eligible == 0 || preview_open)
                .on_press({
                    let project = project.to_owned();
                    move |s: &mut Workspace| {
                        lifecycle::capture(s, &project);
                    }
                })
                .build(k)
                .h(32.0)
                .px(9.0)
                .label("Prune merged worktrees")
                .help(format!(
                    "{eligible} eligible · preview every path and branch before removing anything"
                ))
                .key(key("prune-worktrees")),
            )
            .children(add),
    )
    .child(ui::divider(k));
    if editing_form {
        body = body.child(
            col()
                .w_full()
                .py(4.0)
                .gap(12.0)
                .child(crate::worktree::view(s, k, layers))
                .child(ui::divider(k)),
        );
    }
    if let Some(error) = error(app, project) {
        body = body.child(ui::notice("Couldn't update worktrees", error, k));
    }
    let mut rows = col()
        .w_full()
        .focus_group()
        .role("list")
        .label(format!("Caelum worktrees for {parent}"));
    let count = trees.len();
    for (index, tree) in trees.iter().copied().enumerate() {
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
        } else if tree_busy {
            "Renaming…".into()
        } else {
            status(app, tree)
        };
        let lifecycle = lifecycle::lifecycle(app, project, &tree.path);
        let branch = lifecycle.map_or_else(
            || tree.branch.as_deref().unwrap_or("Detached HEAD"),
            lifecycle::branch,
        );
        let note = lifecycle.and_then(|tree| lifecycle::note(tree, idle_days));
        let detail = match &note {
            Some(note) => format!("{branch} · {status} · {note}"),
            None => format!("{branch} · {status}"),
        };
        let managed = app.managed_worktrees(project).any(|t| t.path == tree.path);
        let origin = crate::code_view::source_key(
            &tree.project.path,
            if managed {
                "manage-checkout"
            } else {
                "overview-worktree"
            },
        );
        let enabled = tree.available && !tree_busy;
        let title = row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(tree_name)
                    .font(crate::theme::row_title(k))
                    .color(k.c.text_base)
                    .min_w(0.0)
                    .grow(1.0)
                    .truncate()
                    .help_when_truncated(tree_name),
            )
            .child(ui::caption(&status, k).color(if tree.available {
                k.c.text_muted
            } else {
                k.c.warning.fg
            }));
        let meta = row()
            .w_full()
            .gap(6.0)
            .center_y()
            .child(
                ui::metadata(branch, k)
                    .min_w(0.0)
                    .shrink()
                    .truncate()
                    .help_when_truncated(branch),
            )
            .children(note.map(|note| {
                ui::caption(format!("· {note}"), k)
                    .shrink()
                    .min_w(0.0)
                    .truncate()
                    .help_when_truncated(note)
            }));
        let open = k
            .interactive(
                col()
                    .min_h(58.0)
                    .px(8.0)
                    .py(8.0)
                    .justify_center()
                    .gap(3.0)
                    .child(title)
                    .child(meta),
            )
            .role("button")
            .focusable(enabled)
            .focus_selected(current)
            .focus_ring(1.5, -1.5, k.c.border_focus);
        let line = row()
            .w_full()
            .gap(4.0)
            .center_y()
            .py(3.0)
            .child(crate::context::worktree(
                ui::selected_row(open, current, k)
                    .grow(1.0)
                    .min_w(0.0)
                    .disabled(!enabled)
                    .label(format!("Open worktree {tree_name} for {parent}"))
                    .description(&detail)
                    .help(format!("{}\n{}\n{detail}", parent, tree.project.path))
                    .key(&origin)
                    .on_press(move |s: &mut Workspace| select(s, &path)),
                project.into(),
                tree.path.clone(),
                origin,
            ))
            .child(
                crate::context::worktree_button(
                    s,
                    k,
                    project.to_owned(),
                    tree.path.clone(),
                    tree_name,
                )
                .disabled(editing || tree_busy),
            );
        rows = rows.child(line);
        if managed && editing {
            rows = rows.child(crate::worktree::rename_control(s, k));
        }
    }
    if count == 0 {
        rows = rows.child(
            if app.services.worktrees(project).is_none() && app.services.busy(&refresh_job) {
                ui::skeleton("Loading Caelum worktrees", 2, k)
            } else {
                col().w_full().py(20.0).gap(8.0).child(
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
            },
        );
    }
    let mut content = col().w_full().gap(12.0);
    if let Some(report) = report {
        content = content.children(lifecycle::report_view(project, report, k));
    }
    if preview_open {
        content = content.children(lifecycle::preview_view(s, project, k));
    }
    body.child(content.child(rows))
}

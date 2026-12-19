//! Project worktrees stay visible in navigation, with independent session ownership.
pub(crate) mod lifecycle;
mod selection;

pub(crate) use lifecycle::poll as poll_cleanup;

use std::collections::HashSet;

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    quiet_button, ui,
};
use caelum_core::application::{Session, Task, Workspace as Application};
use caelum_protocol::GitWorktree;
use rune::{El, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit};

#[derive(Default)]
pub struct State {
    selection: selection::Selection,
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
    l.checkouts.selection = Default::default();
    crate::worktree::cancel(l);
    l.checkouts.project = Some(project);
    crate::panels::open_page(l, Screen::Worktrees);
}

fn refresh(l: &mut Live, project: &str) {
    l.app.task(refresh_task(&l.app, project));
    lifecycle::refresh(&mut l.app, project);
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
    if let Some(git) = app
        .services
        .checkouts
        .get(project)
        .and_then(|c| c.git.as_ref())
    {
        return git
            .branch
            .as_deref()
            .or(git.repository_root.as_ref().map(|_| "Detached HEAD"));
    }
    app.ssh_worktree_branch(project)
}

pub(crate) fn worktree_branch<'a>(app: &'a Application, tree: &'a GitWorktree) -> &'a str {
    let path = &tree.project.path;
    branch_label(app, path).unwrap_or_else(|| {
        lifecycle::lifecycle(app, app.group_path(path), &tree.path).map_or_else(
            || tree.branch.as_deref().unwrap_or("Detached HEAD"),
            lifecycle::branch,
        )
    })
}

/// The exact project owning the visible draft. A parked split can leave
/// `active_project` pointing at the hidden pane until the window widens.
pub(crate) fn displayed_project(l: &Live) -> Option<&str> {
    match l.panels.screen {
        Screen::Automations => navigation_path(l),
        Screen::Remote => None,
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
    }
}

/// Boat runners use the base VM's terminal. Personal machines use the open
/// provider's verified transport, including on an OpenCode-only host.
pub(crate) fn displayed_checkout(l: &Live) -> Option<String> {
    use caelum_core::remote::native::{checkout_id, lane, project_key};
    if l.panels.screen == Screen::Remote {
        return l.app.remote.saved.selected.as_deref().map(project_key);
    }
    let project = displayed_project(l)?;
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
    if l.shows_split(l.window_width.get()) {
        crate::split::choose_checkout(l, path);
        if focused_project(l) == Some(path) {
            l.panels.clear_routes();
            l.panels.set_overlay(None);
            crate::context::close_live(l);
        }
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

/// Terms satisfied by the parent don't need to be repeated in a checkout name.
pub(crate) fn checkout_query(query: &str, project: &caelum_protocol::ProjectInfo) -> String {
    if query.is_empty() {
        return String::new();
    }
    let parent = format!("{} {}", project.name, project.path).to_lowercase();
    query
        .split_whitespace()
        .filter(|term| !parent.contains(term))
        .collect::<Vec<_>>()
        .join(" ")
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

pub(crate) fn close_project_button(l: &Live, k: &Kit, project: &str, row: &str) -> El {
    let key = format!("close-{row}");
    let focused = l.focus_key.as_deref() == Some(&key);
    let name = project_name(&l.app, project);
    let path = project.to_owned();
    quiet_button(&rune_kit::glyphs::CLOSE, "Close project")
        .control_size(rune_kit::ControlSize::Small)
        .help("Close project")
        .on_press(move |s: &mut Workspace| live_mut(s).close_project(&path))
        .build(k)
        .key(key)
        .label(format!("Close project {name}"))
        .description(project)
        .group_opacity(if focused { 1. } else { 0. }, 1.)
}

/// The affected session can belong to a different machine than the focused pane.
pub(crate) fn session_machine(l: &Live, project: &str) -> Option<String> {
    machine_label(l, l.app.native_checkout(project)?)
}

fn machine_label(l: &Live, checkout: &caelum_core::remote::Checkout) -> Option<String> {
    let name = &checkout.machine()?.name;
    if let Some(id) = checkout.ssh_machine_id()
        && let Some(host) = l.app.remote.saved.ssh_machines.get(id)
        && crate::remote::shared_ssh_name(l, id, name)
    {
        return Some(format!("{name} ({})", host.display_address()));
    }
    Some(name.clone())
}

/// Switchers lack the sidebar's project headings. Include the actual SSH path
/// so equally named folders on the same host are still distinguishable.
pub(crate) fn session_location(l: &Live, session: &Session) -> String {
    if session.unbound {
        return "Chats".into();
    }
    let path = &session.scope.project;
    if let Some(checkout) = l.app.native_checkout(path) {
        if checkout.ssh_machine_id().is_none() {
            return vm_location(&l.app, checkout);
        }
        if let Some(machine) = machine_label(l, checkout) {
            return match &checkout.root {
                Some(root) => format!("{machine} · {root}"),
                None => machine,
            };
        }
    }
    checkout_label(&l.app, path)
}

pub(crate) fn session_context(l: &Live, session: &Session) -> String {
    let location = session_location(l, session);
    let location = match session.child_source() {
        Some(source) => format!("Child · {source} · {location}"),
        None => location,
    };
    if !session.unbound
        && let Some(branch) = l.app.session_branch(session)
    {
        format!("{location} · {branch}")
    } else {
        location
    }
}

pub(crate) fn vm_location(app: &Application, checkout: &caelum_core::remote::Checkout) -> String {
    let project = project_name(app, app.group_path(&checkout.source.project));
    format!("{project} · VM {}", checkout.title())
}

pub(crate) fn vm_context(app: &Application, checkout: &caelum_core::remote::Checkout) -> String {
    let location = vm_location(app, checkout);
    match checkout.branch() {
        Some(branch) => format!("{location} · {branch}"),
        None => location,
    }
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

fn pending_action(app: &Application, project: &str, tree: &GitWorktree) -> Option<&'static str> {
    match app.services.pending_worktree_change(project, &tree.path) {
        Some(Task::RemoveWorktree { .. }) => Some("Removing…"),
        Some(Task::RenameWorktree { .. }) => Some("Renaming…"),
        _ => None,
    }
}

pub(crate) fn worktree_key(path: &str, managed: bool) -> String {
    crate::code_view::source_key(
        path,
        if managed {
            "manage-checkout"
        } else {
            "overview-worktree"
        },
    )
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
                row().grow(1.).min_w(64.).child(k.interactive(
                    row()
                        .h(32.)
                        .px(6.)
                        .radius(k.radius.md)
                        .center_y()
                        .gap(8.)
                        .child(live(s).feed.project_badge(app, Some(project), k))
                        .child(text(parent).font(if scoped { crate::theme::page_title() } else { crate::theme::section_title() }).color(k.c.text_base).truncate().min_w(0.0).shrink()),
                )
                .role("button")
                .label(format!("Open project {parent}"))
                .help(project)
                .focusable(true)
                .focus_ring(1.5, 0., k.c.border_focus)
                .shrink()
                .min_w(0.)
                .on_press({
                    let path = project.to_owned();
                    move |s: &mut Workspace| select_project(s, &path)
                })
                .key(crate::code_view::source_key(project, "manage-checkout"))),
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
    if scoped {
        body = body.children(selection::toolbar(s, k, project, trees));
    }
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
        let highlighted = !scoped && live(s).overview.highlights_worktree(&tree.project.path);
        let path = tree.project.path.clone();
        let tree_name = name(tree);
        let editing = crate::worktree::is_renaming(s, &tree.path);
        let pending = pending_action(app, project, tree);
        let status = pending.map_or_else(|| status(app, tree), str::to_owned);
        let lifecycle = lifecycle::lifecycle(app, project, &tree.path);
        let branch = worktree_branch(app, tree);
        let note = lifecycle.and_then(|tree| lifecycle::note(tree, idle_days));
        let detail = match &note {
            Some(note) => format!("{branch} · {status} · {note}"),
            None => format!("{branch} · {status}"),
        };
        let managed = app.managed_worktrees(project).any(|t| t.path == tree.path);
        let origin = worktree_key(&tree.project.path, managed);
        let enabled = app.checkout_available(&tree.project.path);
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
            .focus_selected(highlighted || current)
            .fill(if highlighted {
                k.c.hover
            } else {
                rune::Color::TRANSPARENT
            })
            .focus_ring(1.5, -1.5, k.c.border_focus);
        let line = row()
            .w_full()
            .gap(4.0)
            .center_y()
            .py(3.0)
            .children(scoped.then(|| selection::checkbox(s, k, tree)))
            .child(crate::context::worktree(
                ui::selected_row(open, current, k)
                    .grow(1.0)
                    .min_w(0.0)
                    .disabled(!enabled)
                    .label(format!("Open worktree {tree_name} for {parent}"))
                    .description(&detail)
                    .help(format!("{}\n{}\n{detail}", parent, tree.project.path))
                    .key(&origin)
                    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                        if scoped {
                            select(s, &path);
                        } else {
                            crate::overview::press_worktree(s, path.clone(), managed, tx);
                        }
                    }),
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
                .disabled(editing || pending.is_some()),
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

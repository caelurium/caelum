use super::*;
use std::borrow::Cow;

pub fn name(tree: &GitWorktree) -> &str {
    if let Some(label) = tree.label.as_deref() {
        return label;
    }
    std::path::Path::new(&tree.path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&tree.path)
}

fn is_default_worktree_name(folder: &str) -> bool {
    folder
        .strip_prefix("work-session-")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

pub fn display_name<'a>(app: &'a Application, tree: &'a GitWorktree) -> &'a str {
    if let Some(label) = tree.label.as_deref() {
        return label;
    }
    let folder = name(tree);
    if is_default_worktree_name(folder)
        && let Some(title) = app
            .sessions
            .iter()
            .rev()
            .filter(|s| {
                s.scope.project == tree.project.path
                    && !s.archived()
                    && !s.forgotten()
                    && s.child_source().is_none()
            })
            .map(|s| s.title.trim())
            .find(|t| !t.is_empty() && *t != "New session")
    {
        return title;
    }
    folder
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
    if let Some(machine) = app.remote.saved.ssh_machines.get(project) {
        return &machine.name;
    }
    if let Some(checkout) = app
        .native_checkout(project)
        .filter(|checkout| checkout.ssh_machine_id().is_some())
    {
        return checkout.title();
    }
    app.projects
        .iter()
        .find(|p| p.path == project)
        .map(|p| p.name.as_str())
        .unwrap_or_else(|| project.rsplit('/').next().unwrap_or(project))
}

pub(crate) fn project_heading<'a>(l: &'a Live, group: &'a str) -> Cow<'a, str> {
    ssh_label(l, group, project_name(&l.app, group))
}

/// A machine heading can cover many directories. Each row owns its exact path.
pub(crate) fn project_location(app: &Application, group: &str) -> String {
    if let Some(machine) = app.remote.saved.ssh_machines.get(group) {
        return format!("SSH · {}", machine.display_address());
    }
    app.checkout_directory(group).into_owned()
}

/// The affected session can belong to a different machine than the focused pane.
pub(crate) fn session_machine(l: &Live, project: &str) -> Option<String> {
    machine_label(l, l.app.native_checkout(project)?)
}

fn machine_label(l: &Live, checkout: &caelum_core::remote::Checkout) -> Option<String> {
    let name = &checkout.machine()?.name;
    Some(match checkout.ssh_machine_id() {
        Some(id) => ssh_label(l, id, name).into_owned(),
        None => name.clone(),
    })
}

fn ssh_label<'a>(l: &Live, id: &str, name: &'a str) -> Cow<'a, str> {
    if let Some(host) = l.app.remote.saved.ssh_machines.get(id)
        && crate::remote::shared_ssh_name(l, id, name)
    {
        return Cow::Owned(format!("{name} ({})", host.display_address()));
    }
    Cow::Borrowed(name)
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
    let checkout = checkout.map_or_else(|| project_name(app, path), |tree| display_name(app, tree));
    format!("{project} / {checkout}")
}

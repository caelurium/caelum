//! Resolve the displayed checkout and validate local or remote shell targets.
use std::path::Path;

use caelum_core::{
    application::{Access, Workspace as Application},
    remote::native,
};
use rune::Tx;

use crate::{
    Workspace,
    live::{Live, live_mut},
    terminal::Spawn,
};

fn writable_member(l: &Live, index: usize, project: &str) -> bool {
    let session = &l.app.sessions[index];
    crate::checkouts::displayed_project(l) == Some(&session.scope.project)
        && session
            .projects
            .iter()
            .flatten()
            .any(|p| p.worktree == project && p.access == Access::Write)
}

pub(crate) fn terminal_owner(l: &Live) -> Option<String> {
    if let Some((index, path)) = &l.panels.terminal.repository
        && crate::split::composer_target(l) == Some(*index)
        && writable_member(l, *index, path)
    {
        return Some(l.app.terminal_checkout(path));
    }
    crate::checkouts::displayed_checkout(l)
}

/// A fresh shell starts in the selected repository even if an existing shell changed directory.
pub(in crate::panels) fn repository(s: &mut Workspace, project: &str, tx: &mut Tx) {
    let l = live_mut(s);
    let Some(index) = crate::split::composer_target(l) else {
        return;
    };
    let primary = crate::checkouts::displayed_project(l) == Some(project);
    if !primary && !writable_member(l, index, project) {
        return;
    }
    let owner = l.app.terminal_checkout(project);
    if l.app.checkout_directory(&owner) != l.app.checkout_directory(project) {
        return;
    }
    l.panels.terminal.repository = (!primary).then(|| (index, project.to_owned()));
    l.panels.terminal.open = true;
    super::new_terminal(s, owner, tx);
}

/// A console command always runs on the local machine. VM project keys and
/// checkouts that are no longer present must never fall back to a local process.
fn owned_local_checkout<'a>(
    app: &Application,
    project: Option<&'a str>,
) -> Result<&'a str, &'static str> {
    let project = project.ok_or("No checkout is selected.")?;
    if project.starts_with("ssh://") {
        return Err("This checkout runs over SSH. Local terminals are unavailable.");
    }
    if native::checkout_id(project).is_some() {
        return Err("This checkout runs on a VM. Local terminals are unavailable.");
    }
    if !app.project_is_open(project) || !app.checkout_available(project) {
        return Err("This checkout is no longer available locally.");
    }
    Ok(project)
}

pub(crate) fn local_cwd(app: &Application, project: Option<&str>) -> Result<String, &'static str> {
    let project = owned_local_checkout(app, project)?;
    if !Path::new(project).is_dir() {
        return Err("This checkout is no longer available locally.");
    }
    Ok(project.to_owned())
}

pub(super) fn current_owner(l: &Live, owner: &str) -> bool {
    terminal_owner(l).as_deref() == Some(owner)
}

fn vm_launch(l: &Live, owner: &str) -> Result<native::terminal::Launch, String> {
    let launch = l.native.terminal(owner)?;
    if !crate::remote::native::project_ready(l, owner) {
        return Err("This VM checkout is no longer available.".into());
    }
    Ok(launch)
}

pub(super) fn availability(l: &Live, owner: Option<&str>) -> Result<(), String> {
    let owner = owner.ok_or("No checkout is selected.")?;
    if native::checkout_id(owner).is_some() {
        vm_launch(l, owner).map(|_| ())
    } else {
        owned_local_checkout(&l.app, Some(owner))
            .map(|_| ())
            .map_err(str::to_owned)
    }
}

pub(super) fn spawn_target(l: &Live, owner: &str) -> Result<Spawn, String> {
    if native::checkout_id(owner).is_some() {
        let launch = vm_launch(l, owner)?;
        return Ok(Spawn::detached(launch.program(), launch.args()));
    }
    let cwd = local_cwd(&l.app, Some(owner))?;
    Ok(Spawn::local_shell(cwd))
}

/// Whether the owner can still produce a terminal if its VM lane finishes
/// connecting. A disconnected or removed checkout must never leave a pending
/// spawn behind, and a local checkout never waits.
pub(super) fn connecting(l: &Live, owner: &str) -> bool {
    let Some(id) = native::checkout_id(owner) else {
        return false;
    };
    // Match the lane's own authenticated gate: a ready checkout from another
    // account, or a signed-out app, must never wait behind a pending terminal.
    if !crate::remote::native::project_ready(l, owner) {
        return false;
    }
    match l.native.status(native::lane(owner).unwrap_or(id)) {
        Some(native::Status::Connecting) => true,
        Some(_) => false,
        None => l
            .app
            .remote
            .saved
            .checkouts
            .get(id)
            .is_some_and(|checkout| checkout.native_target().is_some()),
    }
}

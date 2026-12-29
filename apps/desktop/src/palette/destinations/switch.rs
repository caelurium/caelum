//! Destination selection shared by the compact Projects picker.
//!
//! Home only retargets its unsent draft. A conversation restores the exact
//! checkout or VM thread it already owns instead of manufacturing a new one.

use caelum_core::{
    application::{Provider, Workspace as Application},
    remote::{
        Job, VmLink,
        native::{self, SessionIntent},
    },
};

use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
};

mod home;
#[cfg(test)]
mod tests;

pub(super) use home::vm_blocker;

/// Select a local project or worktree.
pub(in crate::palette) fn local(s: &mut Workspace, path: &str) {
    let l = live_mut(s);
    if l.panels.screen == Screen::Home {
        crate::home::select_destination(l, Some(path));
        return;
    }
    if !l.app.checkout_available(path) {
        return;
    }
    let handled = l.panels.screen == Screen::Conversation
        && crate::split::composer_target(l)
            .is_some_and(|i| l.app.sessions[i].scope.project == path || l.retarget_draft(i, path));
    if !handled {
        crate::checkouts::select(s, path);
    }
    settle(s);
}

/// Select the general (unbound) Home draft. General only exists on Home.
pub(super) fn general(s: &mut Workspace) {
    if live(s).panels.screen == Screen::Home {
        crate::home::select_destination(live_mut(s), None);
    }
}

/// Select a saved VM destination.
///
/// In a conversation this restores the VM's saved thread in the context that
/// owns it: a native continuation/local thread when one exists, otherwise the
/// saved Boat thread. It never creates a fresh VM thread just to show a
/// destination. On Home it starts the normal Home-draft handoff instead.
pub(super) fn vm(s: &mut Workspace, id: &str) {
    let l = live(s);
    if l.panels.screen == Screen::Home {
        home::handoff(s, id);
        return;
    }
    let Some(checkout) = l.app.remote.saved.checkouts.get(id) else {
        return;
    };
    if matches!(l.app.remote.jobs.get(id), Some(Job::Deleting(_))) {
        return;
    }
    let thread = checkout.thread.editor_key(id).to_owned();
    let runner = checkout.opencode_runner;
    let awaiting = checkout.thread.awaiting_native();
    if !checkout
        .thread
        .provider
        .native()
        .is_some_and(|provider| resume_native(s, id, provider, runner, awaiting))
    {
        // A stopped VM still keeps its saved thread on the read-only remote screen.
        let link = VmLink {
            checkout: id.to_owned(),
            thread,
        };
        crate::remote::open_session_row(s, &link);
    }
    settle(s);
}

fn resume_native(
    s: &mut Workspace,
    id: &str,
    provider: Provider,
    runner: bool,
    awaiting: bool,
) -> bool {
    let runner = (provider == Provider::OpenCode && runner).then(|| format!("{id}/opencode"));
    let lane = runner.as_deref().unwrap_or(id);
    let project = native::project_key(lane);
    if !Provider::for_project(Some(&project)).contains(&provider) {
        return false;
    }
    if awaiting {
        return crate::remote::native::open_for_thread(
            live_mut(s),
            lane,
            SessionIntent::Reopen,
            Some(provider),
            None,
        )
        .is_some();
    }
    let Some(index) = native_session(&live(s).app, &project, provider) else {
        return false;
    };
    crate::live::select_session(s, index);
    true
}

/// The exact local native thread for this provider; an unrelated provider's
/// session on the same VM is not this conversation.
fn native_session(app: &Application, project: &str, provider: Provider) -> Option<usize> {
    app.remembered_native_session(project, provider)
        .or_else(|| {
            app.sessions.iter().rposition(|session| {
                session.scope.project == project
                    && session.scope.provider == provider
                    && !session.archived()
                    && !session.forgotten()
            })
        })
}

fn settle(s: &mut Workspace) {
    let l = live_mut(s);
    l.panels.clear_routes();
    l.panels.set_overlay(None);
    l.focus();
}

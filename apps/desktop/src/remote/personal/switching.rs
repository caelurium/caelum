//! Direct execution-target switches stay in the focused composer. Only the
//! first visit to a worktree on a machine needs checkout preparation.
use super::{checkout_root, create, open_machine_for};
use crate::{
    Workspace,
    composer::chrome::Draft,
    live::{Live, live_mut},
    panels::Screen,
    remote::native,
};
use caelum_core::{
    application::Provider,
    remote::{
        SshMachine,
        native::{SshCheckoutSource, project_key},
    },
};

#[cfg(test)]
mod tests;

pub(crate) struct Pending {
    request: create::Request,
    machine_id: String,
    machine: SshMachine,
    project: String,
    provider: Provider,
    owner: Draft,
}

impl Pending {
    pub(crate) fn name(&self) -> &str {
        &self.machine.name
    }
}

pub(crate) fn cancel(s: &mut Workspace) {
    let l = live_mut(s);
    l.remote.ssh_switch = None;
    l.focus();
}

pub(crate) fn open(l: &mut Live, owner: &Draft, id: &str, project: Option<&str>) {
    let provider = owner.provider(l);
    let current = owner
        .project(l)
        .and_then(|p| l.app.native_checkout(p))
        .and_then(|c| c.ssh_machine_id());
    let Some(project) =
        project.filter(|_| provider != Provider::Antigravity && current != Some(id))
    else {
        open_machine_for(l, id, project, Some(owner));
        return;
    };
    let Some(machine) = l.app.remote.saved.ssh_machines.get(id) else {
        return;
    };
    if let Some(checkout) = l.app.ssh_target(id, project) {
        let root = checkout_root(&l.app.remote.saved.checkouts[checkout]).to_owned();
        activate(l, owner, id, project, provider, Ok(root));
        return;
    }
    match create::request(
        machine,
        SshCheckoutSource::Project(project.into()),
        l.waker(),
    ) {
        Ok(request) => {
            l.remote.ssh_switch = Some(Pending {
                request,
                machine_id: id.into(),
                machine: machine.clone(),
                project: project.into(),
                provider,
                owner: owner.clone(),
            });
        }
        Err(error) => activate(l, owner, id, project, provider, Err(error)),
    }
}

pub(super) fn poll(l: &mut Live) -> bool {
    let Some(p) = &l.remote.ssh_switch else {
        return false;
    };
    if l.base_obscured()
        || Draft::current(l).as_ref() != Some(&p.owner)
        || p.owner.provider(l) != p.provider
        || p.owner
            .project(l)
            .map(|path| l.app.ssh_source(path).unwrap_or(path))
            != Some(&p.project)
        || l.app.remote.saved.ssh_machines.get(&p.machine_id) != Some(&p.machine)
    {
        l.remote.ssh_switch = None;
        return true;
    }
    let Some(result) = p.request.try_recv() else {
        return false;
    };
    let p = l.remote.ssh_switch.take().expect("completed target switch");
    activate(l, &p.owner, &p.machine_id, &p.project, p.provider, result);
    true
}

fn activate(
    l: &mut Live,
    owner: &Draft,
    id: &str,
    source: &str,
    provider: Provider,
    root: Result<String, String>,
) {
    let checkout = root.and_then(|root| l.app.register_ssh_target(id, &root, provider, source));
    match checkout {
        Ok(checkout) => {
            let lane = native::personal_lane(&l.app, &checkout, None);
            switch(l, owner, &project_key(&lane));
        }
        Err(error) => {
            open_machine_for(l, id, Some(source), Some(owner));
            l.remote.ssh_picker.provider = Some(provider);
            l.remote.ssh_picker.create.error = Some(error);
        }
    }
}

pub(crate) fn local(l: &mut Live, owner: &Draft, source: Option<&str>) {
    if let Some(source) = source {
        switch(l, owner, source);
    } else if l.panels.screen == Screen::Home {
        crate::home::select_destination(l, None);
    } else if let Draft::Session(i) = owner
        && l.app.sessions[*i].composer_draft()
    {
        if let Err(error) = l.app.retarget_general_draft(*i) {
            l.app.sessions[*i].error = Some(error.into());
        }
        l.focus_session(*i);
    } else {
        let provider = l.app.default_provider_for(None);
        let index = if matches!(owner, Draft::Session(i) if Some(*i) != l.app.selected) {
            let index = l.app.new_background_general_session(provider);
            l.split.push_pane(
                crate::split::SecondaryPane::Session(index),
                l.split.orientation,
            );
            l.app.active_project = None;
            index
        } else {
            l.app.new_general_thread(provider, None)
        };
        l.sync_editors();
        l.focus_session(index);
    }
}

pub(super) fn switch(l: &mut Live, owner: &Draft, project: &str) {
    if let Draft::Session(index) = owner {
        l.panels.clear_routes();
        l.panels.set_overlay(None);
        match l.app.retarget_session(*index, project) {
            Ok(true) => {
                l.app.refresh_project();
                l.app.refresh_files();
            }
            Ok(false) => {
                if l.split.is_visible(l.window_width.get()) {
                    crate::split::choose_checkout(l, project);
                } else {
                    crate::checkouts::select_live(l, project);
                }
                l.reveal_new_session();
            }
            Err(error) => {
                if let Some(session) = l.app.sessions.get_mut(*index) {
                    session.error = Some(error.into());
                }
            }
        }
        l.focus();
    } else {
        crate::home::select_destination(l, Some(project));
    }
}

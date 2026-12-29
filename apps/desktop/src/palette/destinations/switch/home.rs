//! Validate the exact saved machine before binding or continuing a Home draft.
use caelum_core::{
    application::{HandoffSource, Workspace as Application},
    remote::{Job, Machine, Phase},
};

use crate::{
    Workspace,
    live::{Live, live_mut},
    panels::Screen,
};

/// Home's VM row means "Continue draft on VM…", never "new VM session".
pub(super) fn handoff(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let (source, machine) = match target(&l.app, id) {
        Ok(target) => target,
        Err(reason) => return block_home(l, reason, false),
    };
    let machine = machine.clone();

    // General Home drafts do not have a project to hand off yet. Choosing one
    // VM defines that destination; an already-bound draft is never silently
    // moved to another project.
    if l.app.home.draft.project.is_none() {
        if !l.app.projects.iter().any(|project| project.path == source) {
            block_home(
                l,
                "Open this VM's project before continuing the draft.",
                false,
            );
            return;
        }
        l.app.home_select_project(source.to_owned());
    }

    if let Some(blocker) = l.app.handoff_blocker(HandoffSource::HomeDraft) {
        block_home(l, blocker, true);
        return;
    }

    // Close the picker before the handoff builds its form; the picker's own
    // "New" intent must not leak into this resume-only flow.
    l.panels.clear_routes();
    l.panels.set_overlay(None);
    l.app.home.error = None;
    crate::remote::begin_home(s, machine);
}

/// The reason a Home draft cannot continue on this exact VM.
pub(in crate::palette::destinations) fn vm_blocker(
    app: &Application,
    id: &str,
) -> Option<&'static str> {
    if let Err(reason) = target(app, id) {
        return Some(reason);
    }
    app.home.draft.project.as_ref()?;
    app.handoff_blocker(HandoffSource::HomeDraft)
}

fn target<'a>(app: &'a Application, id: &str) -> Result<(&'a str, &'a Machine), &'static str> {
    let checkout = app
        .remote
        .saved
        .checkouts
        .get(id)
        .ok_or("This VM is no longer available.")?;
    if matches!(app.remote.jobs.get(id), Some(Job::Deleting(_))) {
        return Err("This VM is being deleted.");
    }
    const RESUME: &str = "Resume this VM before continuing the draft.";
    let Phase::Ready { machine, .. } = &checkout.phase else {
        return Err(RESUME);
    };
    if !machine.is_ready() {
        return Err(RESUME);
    }
    if let Some(inventory) = &app.remote.inventory {
        if inventory.account != machine.key.account {
            return Err("Connect the Boat account that owns this VM.");
        }
        if !inventory
            .machines
            .iter()
            .any(|item| item.key == machine.key && item.is_ready())
        {
            return Err(RESUME);
        }
    }
    if !app.can_switch_vm_thread(id) {
        return Err("Finish the current VM operation first.");
    }
    let source = checkout.source.project.as_str();
    if let Some(home) = app.home.draft.project.as_deref()
        && app.group_path(home) != app.group_path(source)
    {
        return Err("Choose this VM's project on Home before continuing the draft.");
    }
    Ok((source, machine))
}

fn block_home(l: &mut Live, reason: &'static str, sources: bool) {
    l.app.home.error = Some(reason.to_owned());
    l.app.dismiss_vm_handoff();
    if sources {
        l.remote.setup = crate::remote::Setup::Handoff;
        crate::panels::open_page(l, Screen::VmSetup);
    } else {
        l.panels.clear_routes();
        l.panels.set_overlay(None);
        l.focus();
    }
    l.schedule();
}

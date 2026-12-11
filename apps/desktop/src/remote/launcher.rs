use crate::{Workspace, live::live, ui};
use caelum_core::remote::Phase;
use rune::{El, col, row};
use rune_kit::Kit;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

pub(crate) fn group(k: &Kit, project: &str, ids: Vec<String>, focused: Option<&str>) -> Option<El> {
    if project.is_empty() {
        return ssh_group(k, ids, focused);
    }
    let focused = focused.map(str::to_owned);
    if ids.is_empty() {
        return None;
    }
    let mut version = DefaultHasher::new();
    ids.hash(&mut version);
    focused.hash(&mut version);
    let ids = Rc::new(ids);
    let keys = Rc::clone(&ids);
    let kit = k.clone();
    let rows = col()
        .key(crate::code_view::source_key(project, "launch-vms"))
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            ids.len(),
            48.0,
            move |_: &Workspace, i| format!("launch-vm-row-{}", keys[i]).into(),
            move |s: &Workspace, i| {
                let app = &live(s).app;
                let id = &ids[i];
                let Some(checkout) = app.remote.saved.checkouts.get(id) else {
                    return col();
                };
                if checkout.ssh_machine_id().is_some() {
                    return col();
                }
                let Phase::Ready { machine, branch } = &checkout.phase else {
                    return col();
                };
                let provider = if checkout.opencode_runner {
                    "OpenCode"
                } else {
                    "Codex"
                };
                let ready = !matches!(
                    app.remote.jobs.get(id),
                    Some(caelum_core::remote::Job::Deleting(_))
                );
                let owner = id.clone();
                let pi = id.clone();
                let row = row()
                    .w_full()
                    .center_y()
                    .gap(4.)
                    .child(
                        ui::choice(
                            &machine.name,
                            &format!("{provider} · {branch}"),
                            false,
                            &kit,
                        )
                        .fill(if focused.as_ref() == Some(id) {
                            kit.c.hover
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .h(48.0)
                        .grow(1.)
                        .min_w(0.)
                        .disabled(!ready)
                        .focusable(ready)
                        .label(format!("New {provider} session on VM {}", machine.name))
                        .on_press(move |s: &mut Workspace| super::new_session(s, &owner))
                        .key(format!("launch-vm-{id}")),
                    )
                    .child(
                        ui::Button::new("Pi")
                            .disabled(!ready || !app.can_start_vm_session(id))
                            .on_press(move |s: &mut Workspace| super::checkout::launch_pi(s, &pi))
                            .build(&kit)
                            .label(format!("New Pi session on VM {}", machine.name))
                            .key(format!("launch-pi-{id}")),
                    );
                crate::context::remote_checkout(row, id.clone(), format!("launch-vm-{id}"))
            },
        )
        .virtual_rows_version(version.finish());
    Some(
        col()
            .w_full()
            .pl(24.0)
            .gap(2.0)
            .child(ui::caption("Remote VMs", k).px(10.0).py(3.0))
            .child(rows),
    )
}

/// Personal machines belong to no local project, so they stay available in
/// the launcher even when every project is closed. One row per saved host
/// chooses a checkout folder; existing folders remain listed in that picker.
pub(crate) fn ssh_group(k: &Kit, ids: Vec<String>, focused: Option<&str>) -> Option<El> {
    let focused = focused.map(str::to_owned);
    if ids.is_empty() {
        return None;
    }
    let mut version = DefaultHasher::new();
    ids.hash(&mut version);
    focused.hash(&mut version);
    let ids = Rc::new(ids);
    let keys = Rc::clone(&ids);
    let kit = k.clone();
    let rows = col()
        .key("launch-ssh-machines")
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            ids.len(),
            44.0,
            move |_: &Workspace, i| format!("launch-ssh-row-{}", keys[i]).into(),
            move |s: &Workspace, i| {
                let app = &live(s).app;
                let id = &ids[i];
                let Some(machine) = app.remote.saved.ssh_machines.get(id) else {
                    return col();
                };
                let checkouts: Vec<_> = app
                    .remote
                    .saved
                    .checkouts
                    .values()
                    .filter(|checkout| checkout.ssh_machine_id() == Some(id.as_str()))
                    .collect();
                let destination = match machine.port {
                    Some(port) => format!("{}:{port}", machine.destination),
                    None => machine.destination.clone(),
                };
                let detail = match checkouts.as_slice() {
                    [] => format!("Choose a folder · {destination}"),
                    [_] => format!(
                        "{} · {destination}",
                        crate::remote::native::personal_provider(app, id).name()
                    ),
                    checkouts => format!("{} folders · {destination}", checkouts.len()),
                };
                let owner = id.clone();
                row().w_full().center_y().gap(4.).child(
                    ui::choice(&machine.name, &detail, false, &kit)
                        .fill(if focused.as_ref() == Some(id) {
                            kit.c.hover
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .grow(1.)
                        .min_w(0.)
                        .label(format!("New session on {}", machine.name))
                        .on_press(move |s: &mut Workspace| {
                            crate::remote::open_ssh_machine(s, &owner)
                        })
                        .key(format!("launch-ssh-{id}")),
                )
            },
        )
        .virtual_rows_version(version.finish());
    Some(
        col()
            .w_full()
            .pl(24.0)
            .gap(2.0)
            .child(ui::caption("SSH machines", k).px(10.0).py(3.0))
            .child(rows),
    )
}

use crate::{Workspace, live::live, ui};
use caelum_core::remote::Phase;
use rune::{El, col, row};
use rune_kit::Kit;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

pub(crate) fn group(k: &Kit, project: &str, ids: Vec<String>, focused: Option<&str>) -> Option<El> {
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

/// Keep one row per saved host, even when every local project is closed.
pub(crate) fn ssh_group<'a>(
    k: &Kit,
    ids: impl Iterator<Item = (&'a str, Option<&'a str>)>,
    focused: Option<&str>,
) -> Option<El> {
    let ids: Vec<_> = ids
        .map(|(id, folder)| (id.to_owned(), folder.map(str::to_owned)))
        .collect();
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
            move |_: &Workspace, i| format!("launch-ssh-{}", keys[i].0).into(),
            move |s: &Workspace, i| {
                let app = &live(s).app;
                let (id, matched) = &ids[i];
                let Some(machine) = app.remote.saved.ssh_machines.get(id) else {
                    return col();
                };
                let destination = machine.display_address();
                let duplicate = ids.len() > 1 && super::shared_ssh_name(live(s), id, &machine.name);
                let folder = matched.as_ref().and_then(|key| {
                    let c = app.remote.saved.checkouts.get(key)?;
                    (c.ssh_machine_id() == Some(id.as_str()))
                        .then(|| (key, c.root.as_deref().unwrap_or(&c.source.repository)))
                });
                let detail =
                    if let Some((key, path)) = folder {
                        let provider = super::native::personal_provider(app, key);
                        if duplicate {
                            format!("{destination} · {path} · {}", provider.name())
                        } else {
                            format!("{path} · {} · {destination}", provider.name())
                        }
                    } else {
                        let mut folders =
                            app.remote.saved.checkouts.iter().filter(|(_, checkout)| {
                                checkout.ssh_machine_id() == Some(id.as_str())
                            });
                        match (folders.next(), folders.count()) {
                            (None, _) => destination.clone(),
                            (Some((checkout_id, _)), 0) => format!(
                                "{} · {destination}",
                                super::native::personal_provider(app, checkout_id).name()
                            ),
                            (_, remaining) => format!("{} folders · {destination}", remaining + 1),
                        }
                    };
                let owner = id.clone();
                let matched = matched.clone();
                ui::choice(&machine.name, &detail, false, &kit)
                    .fill(if focused.as_ref() == Some(id) {
                        kit.c.hover
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .label(format!("Choose a checkout on {}", machine.name))
                    .on_press(move |s: &mut Workspace| {
                        super::show_ssh_match(s, &owner, matched.as_deref())
                    })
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

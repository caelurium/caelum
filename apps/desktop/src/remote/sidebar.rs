use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    quiet_button, ui,
};
use caelum_core::remote::Job;
use rune::{El, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, glyphs};

pub(crate) fn section(s: &Workspace, k: &Kit, project: &str) -> Option<(El, f32)> {
    let l = live(s);
    let r = &l.app.remote;
    // An empty project renders machines that are not part of an open local
    // project: personal SSH checkouts and remote-only drafts after a close.
    let standalone = project.is_empty();
    let rows: Vec<_> = r
        .saved
        .checkouts
        .iter()
        .filter(|(_, c)| {
            if standalone {
                !l.app
                    .projects
                    .iter()
                    .any(|p| l.app.group_path(&c.source.project) == p.path)
            } else {
                l.app.group_path(&c.source.project) == project
            }
        })
        .collect();
    let attached: std::collections::BTreeSet<String> = rows
        .iter()
        .filter_map(|(_, c)| c.ssh_machine_id().map(str::to_owned))
        .collect();
    let orphan_machines = if standalone {
        r.saved
            .ssh_machines
            .keys()
            .filter(|id| !attached.contains(*id))
            .count()
    } else {
        0
    };
    if rows.is_empty() && orphan_machines == 0 {
        return None;
    }
    let parent = if standalone {
        "Machines".to_owned()
    } else {
        crate::checkouts::project_name(&l.app, project).to_owned()
    };
    let key = if standalone { "machines" } else { project };
    let selected = r
        .saved
        .selected
        .as_ref()
        .filter(|_| l.panels.screen == Screen::Remote);
    let active = rows.iter().any(|(id, _)| Some(*id) == selected)
        || if standalone {
            super::native::selected(l).is_some_and(|id| rows.iter().any(|(row, _)| *row == id))
        } else {
            l.app
                .active_project
                .as_ref()
                .is_some_and(|p| l.app.group_path(p) == project)
        };
    let expanded = r
        .saved
        .expanded
        .get(key)
        .copied()
        .unwrap_or(standalone || active);
    let toggle = key.to_owned();
    let open = project.to_owned();
    let mut group = ui::project_group::group(k)
        .key(if standalone {
            "remote-machines-group".to_owned()
        } else {
            crate::code_view::source_key(project, "remote-group")
        })
        .label(if standalone {
            "Saved machines".to_owned()
        } else {
            format!("Remote VMs for {parent}")
        })
        .child(
            row()
                .w_full()
                .h(28.0)
                .center_y()
                .gap(2.0)
                .child(
                    ui::project_group::toggle(
                        if standalone { "Machines" } else { "Remote VMs" },
                        rows.len() + orphan_machines,
                        expanded,
                        k,
                    )
                    .key(if standalone {
                        "remote-machines-toggle".to_owned()
                    } else {
                        crate::code_view::source_key(project, "remote-toggle")
                    })
                    .label(if expanded {
                        "Hide machines"
                    } else {
                        "Show machines"
                    })
                    .on_press(move |s: &mut Workspace| {
                        live_mut(s)
                            .app
                            .remote
                            .saved
                            .expanded
                            .insert(toggle.clone(), !expanded);
                    }),
                )
                .children((!standalone).then(|| {
                    quiet_button(&crate::PLUS, "Open on remote machine…")
                        .on_press(move |s: &mut Workspace| super::open(s, open.clone()))
                        .build(k)
                        .size(22.0, 24.0)
                })),
        );
    let mut height = 36.0;
    if expanded {
        for (id, c) in rows {
            let ssh = c.ssh_machine_id().is_some();
            let lane = crate::remote::native::personal_lane(&l.app, id).unwrap_or_else(|| {
                if c.opencode_runner {
                    format!("{id}/opencode")
                } else {
                    id.clone()
                }
            });
            let connection = ssh.then(|| l.native.status(&lane)).flatten();
            let status = super::status::status_with(r, id, c, connection);
            let branch = super::status::branch(c);
            let title = c
                .machine()
                .map(|m| m.name.as_str())
                .or(branch)
                .unwrap_or("VM setup");
            let endpoint = c
                .ssh_machine_id()
                .and_then(|machine| r.saved.ssh_machines.get(machine))
                .map(|machine| match machine.port {
                    Some(port) => format!("{}:{port}", machine.destination),
                    None => machine.destination.clone(),
                });
            let detail = match (endpoint, branch.filter(|_| c.machine().is_some())) {
                (Some(endpoint), Some(branch)) => {
                    format!("{} · {endpoint} · {branch}", status.label)
                }
                (Some(endpoint), None) => format!("{} · {endpoint}", status.label),
                (None, Some(branch)) => format!("{} · {branch}", status.label),
                (None, None) => status.label.clone(),
            };
            let item_key = if standalone {
                format!("machines-checkout-{id}")
            } else {
                format!("remote-checkout-{id}")
            };
            let remove_key = format!("remove-remote-{id}");
            let is_current = Some(id) == selected || super::native::selected(l) == Some(id);
            let show_action = !ssh
                && (is_current
                    || l.focus_key
                        .as_ref()
                        .is_some_and(|v| v.ends_with(&remove_key)));
            let remove = id.clone();
            let open = id.clone();
            let item = ui::project_group::item(title, &detail, &ui::SERVER, is_current, k)
                .key(&item_key)
                .label(format!("Open {title}"))
                .description(&detail)
                .help(format!(
                    "{parent} / {title}\n{}\n{detail}",
                    c.source.repository
                ))
                .min_w(0.0)
                .grow(1.0)
                .on_press(move |s: &mut Workspace| super::select(s, &open));
            let mut row_ = row()
                .w_full()
                .h(42.0)
                .center_y()
                .hover_group()
                .child(crate::context::remote_checkout(item, id.clone(), item_key));
            if !ssh {
                row_ = row_.child(
                    quiet_button(
                        &glyphs::CLOSE,
                        if c.machine().is_some() {
                            "Delete VM on Boat…"
                        } else {
                            "Remove VM setup…"
                        },
                    )
                    .disabled(!l.app.can_remove_remote(id))
                    .on_press(move |s: &mut Workspace| request_removal(s, &remove))
                    .build(k)
                    .size(22.0, 24.0)
                    .key(remove_key)
                    .label(if c.machine().is_some() {
                        format!("Delete {title} on Boat")
                    } else {
                        format!("Remove {title} setup")
                    })
                    .group_opacity(if show_action { 1.0 } else { 0.0 }, 1.0),
                );
            }
            group = group.child(row_);
            height += 44.0;
        }
        if standalone {
            for (id, machine) in &r.saved.ssh_machines {
                if attached.contains(id) {
                    continue;
                }
                let endpoint = match machine.port {
                    Some(port) => format!("{}:{port}", machine.destination),
                    None => machine.destination.clone(),
                };
                let owner = id.clone();
                group = group.child(
                    row().w_full().h(42.0).center_y().hover_group().child(
                        ui::project_group::item(
                            &machine.name,
                            &format!("No checkout · {endpoint}"),
                            &ui::SERVER,
                            false,
                            k,
                        )
                        .key(format!("machines-machine-{id}"))
                        .label(format!("Set up a checkout on {}", machine.name))
                        .description(&endpoint)
                        .min_w(0.0)
                        .grow(1.0)
                        .on_press(move |s: &mut Workspace| {
                            crate::remote::open_ssh_machine(s, &owner)
                        }),
                    ),
                );
                height += 44.0;
            }
        }
    }
    Some((group, height))
}

pub(crate) fn request_removal(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    if l.app
        .remote
        .saved
        .checkouts
        .get(id)
        .is_some_and(|c| c.ssh_machine_id().is_some())
    {
        return;
    }
    if l.app.can_remove_remote(id) {
        l.panels.open_removal(crate::panels::Removal {
            checkout: id.into(),
            machine: l.app.remote.saved.checkouts[id]
                .machine()
                .map(|m| m.key.clone()),
        });
    }
}

pub(crate) fn removal(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some((id, c)) = l.panels.removal().and_then(|removal| {
        l.app
            .remote
            .saved
            .checkouts
            .get_key_value(&removal.checkout)
            .filter(|(_, c)| {
                c.ssh_machine_id().is_none()
                    && c.machine().map(|m| &m.key) == removal.machine.as_ref()
            })
    }) else {
        return col();
    };
    let owner = id.clone();
    let target = c.machine().map(|m| m.key.clone());
    let deleting = matches!(l.app.remote.jobs.get(id), Some(Job::Deleting(_)));
    let confirm = if deleting {
        "Deleting…"
    } else if target.is_some() {
        "Delete VM on Boat"
    } else {
        "Remove setup"
    };
    let target_summary = col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .center_y()
                .gap(8.0)
                .child(
                    row()
                        .size(26.0, 26.0)
                        .center()
                        .radius(6.0)
                        .fill(k.c.layer_02)
                        .child(icon(&ui::SERVER, 14.0).color(k.c.icon_muted)),
                )
                .child(
                    col()
                        .min_w(0.0)
                        .grow(1.0)
                        .gap(1.0)
                        .child(
                            text(c.machine().map_or("VM setup", |m| &m.name))
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base)
                                .truncate(),
                        )
                        .child(
                            ui::caption(
                                format!(
                                    "{} · {}",
                                    c.source.repository,
                                    super::status::branch(c).unwrap_or("Remote checkout")
                                ),
                                k,
                            )
                            .truncate(),
                        ),
                ),
        )
        .children(target.as_ref().map(|m| {
            ui::caption(format!("Boat machine ID: {}", m.id), k)
                .selectable(true)
                .wrap()
        }));
    let warning = if target.is_some() {
        "Permanently delete this VM and its disk on Boat, ending any running work. Caelum will remove its VM chats and drafts. Your local session stays here."
    } else {
        "Remove this setup and its saved drafts from Caelum. No Boat machine ID was returned for this checkout."
    };
    let details = col()
        .w_full()
        .gap(10.0)
        .child(target_summary)
        .child(ui::divider(k))
        .child(ui::caption(warning, k).color(k.c.text_base))
        .children(
            l.app
                .remote
                .delete_errors
                .get(id)
                .map(|e| ui::notice("Couldn’t remove the VM", e, k).role("alert")),
        );
    col()
        .w_full()
        .min_h(0.0)
        .gap(12.0)
        .child(details)
        .child(ui::divider(k))
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(6.0)
                .child(
                    ui::Button::new(if deleting { "Close" } else { "Cancel" })
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(cancel_removal)
                        .build(k)
                        .key("cancel-remove-vm"),
                )
                .child(
                    ui::Button::new(confirm)
                        .variant(ButtonVariant::Danger)
                        .disabled(!l.app.can_remove_remote(id))
                        .on_press(move |s: &mut Workspace| {
                            let l = live_mut(s);
                            if l.panels.removal().is_some_and(|removal| {
                                removal.checkout == owner && removal.machine == target
                            }) {
                                l.app.remove_remote(&owner, target.as_ref());
                                l.schedule();
                            }
                        })
                        .build(k)
                        .key("confirm-remove-vm"),
                ),
        )
}

fn cancel_removal(s: &mut Workspace) {
    let l = live_mut(s);
    l.panels.set_overlay(None);
    l.focus();
}

pub(crate) fn finish_removals(s: &mut Workspace) -> bool {
    let l = live_mut(s);
    let removed = std::mem::take(&mut l.app.remote.removed);
    if removed.is_empty() {
        return false;
    }
    l.remote.editors.retain(|owner, _| {
        l.app.remote.saved.checkouts.iter().any(|(id, c)| {
            std::iter::once(&c.thread)
                .chain(&c.other_threads)
                .any(|t| t.editor_key(id) == owner)
        })
    });
    if l.panels
        .removal()
        .is_some_and(|removal| removed.contains(&removal.checkout))
    {
        l.panels.set_overlay(None);
    }
    if (l.panels.screen == Screen::Remote && l.app.remote.saved.selected.is_none())
        || (l.panels.screen == Screen::Conversation
            && l.app.selected.is_none()
            && l.app.active_project.is_none())
    {
        if l.app.selected.is_some() {
            l.panels.screen = Screen::Conversation;
            l.sync_editors();
            l.focus();
            s.inspector.set_open(false);
        } else {
            crate::home::open(s);
        }
    }
    true
}

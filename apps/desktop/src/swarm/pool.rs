use super::{ModelTarget, Workspace, eyebrow, live, live_mut};
use crate::{live::Live, panels::Screen, ui};
use caelum_core::{
    application::{
        Provider, Scope,
        swarm::{MAX_PROVISION_VMS, MAX_WORKERS, Setup, suggested_vms},
    },
    remote::{Connection, Picker, Size, native},
};
use rune::{El, col, row};
use rune_kit::{ButtonVariant, Kit};

pub(crate) fn catalogue(l: &Live, i: usize, target: ModelTarget) -> Scope {
    if target == ModelTarget::Orchestrator {
        return l.app.sessions[i].scope.clone();
    }
    let runner = match target {
        ModelTarget::Selected => l.app.sessions[i].swarm.run.as_ref().and_then(|r| {
            l.swarm
                .selection
                .first()
                .and_then(|n| r.setup.placement(*n))
        }),
        _ => l.swarm.setup.pool.iter().find(|r| match target {
            ModelTarget::Explorers => r.readers > 0,
            ModelTarget::Writers => r.writers > 0,
            _ => true,
        }),
    };
    runner.map_or_else(
        || l.app.sessions[i].scope.clone(),
        |r| Scope {
            project: r.project.clone(),
            provider: Provider::OpenCode,
        },
    )
}

pub(super) fn warm_provisioning(l: &mut Live, lead: usize) {
    if l.app.remote.inventory.is_none() {
        if matches!(l.app.remote.connection, Connection::Idle) {
            l.app.list_machines();
        }
        return;
    }
    let Some(source) = l.app.swarm_runner_source(lead) else {
        return;
    };
    let loaded_or_loading = match &l.app.remote.picker {
        Some(Picker::Ready(s)) => s.project == source,
        Some(Picker::Loading { project, .. }) => project == &source,
        _ => false,
    };
    if !loaded_or_loading {
        l.app.remote_picker(source);
    }
}

pub(super) fn sync_provisioning(l: &mut Live) {
    if l.panels.screen != Screen::Swarm || !l.swarm.creating {
        return;
    }
    let Some(lead) = l.swarm.owner.filter(|i| l.app.selected == Some(*i)) else {
        return;
    };
    warm_provisioning(l, lead);
    if l.swarm.provisioning_ids.is_empty() {
        return;
    }
    let ready = l.app.swarm_runners(lead);
    let mut added = false;
    let mut completed = Vec::new();
    for id in &l.swarm.provisioning_ids {
        let project = native::project_key(&format!("{id}/opencode"));
        if let Some(runner) = ready.iter().find(|r| r.project == project) {
            if !l.swarm.setup.pool.iter().any(|r| r.project == project) {
                l.swarm.setup.pool.push(runner.clone());
                l.app.refresh_choices_for(Scope {
                    project,
                    provider: Provider::OpenCode,
                });
                added = true;
            }
            completed.push(id.clone());
        }
    }
    for id in completed {
        l.swarm.provisioning_ids.remove(&id);
    }
    if added {
        l.swarm.balance_setup();
    }
}

fn size_label(size: Size) -> &'static str {
    match size {
        Size::Small => "Small",
        Size::Standard => "Standard",
        Size::Large => "Large",
        Size::Xlarge => "XL",
    }
}

fn next_size(size: Size) -> Size {
    match size {
        Size::Small => Size::Standard,
        Size::Standard => Size::Large,
        Size::Large => Size::Xlarge,
        Size::Xlarge => Size::Small,
    }
}

fn plural_vms(n: usize) -> String {
    if n == 1 {
        "1 VM".into()
    } else {
        format!("{n} VMs")
    }
}

pub(super) fn picker(s: &Workspace, i: usize, setup: &Setup, k: &Kit) -> El {
    let l = live(s);
    let ready = l.app.swarm_runners(i);
    let pending = l.app.provisioning_swarm_runners(i);
    let workers = setup.workers.max(1);
    let writers = setup.writers.min(workers);
    let suggested = suggested_vms(workers, writers);
    let active_pending = pending.iter().filter(|p| p.error.is_none()).count();
    let recommended_add = suggested.saturating_sub(ready.len() + active_pending);
    let provision_count = l
        .swarm
        .provision_count
        .unwrap_or_else(|| recommended_add.max(1))
        .clamp(1, MAX_PROVISION_VMS);
    let suggestion_text = if recommended_add == 0 && !ready.is_empty() {
        format!(
            "{} ready · Suggested: {}",
            ready.len(),
            plural_vms(suggested)
        )
    } else if writers > 0 {
        format!(
            "Suggested: {} ({workers} workers, {writers} writers)",
            plural_vms(suggested)
        )
    } else {
        format!("Suggested: {} ({workers} workers)", plural_vms(suggested))
    };
    let badge_tone = if recommended_add == 0 && !ready.is_empty() {
        k.c.success.fg
    } else {
        k.c.text_accent
    };
    let mut panel = ui::card(k).gap(10.).child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(eyebrow("REMOTE RUNNERS", k).grow(1.))
            .child(
                ui::caption(suggestion_text, k)
                    .color(badge_tone)
                    .px(7.0)
                    .py(2.0)
                    .radius(5.0)
                    .fill(k.alpha(badge_tone, 0.12))
                    .key("swarm-vm-suggestion"),
            ),
    );
    for runner in &ready {
        let selected = setup.pool.iter().find(|r| r.project == runner.project);
        let checked = selected.is_some();
        let name = runner.name.clone();
        let project = runner.project.clone();
        let to_add = runner.clone();
        let mut line = row().w_full().center_y().gap(6.).child(
            ui::Button::new(format!("{} {name}", if checked { "✓" } else { "+" }))
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    let pool = &mut l.swarm.setup.pool;
                    if checked {
                        pool.retain(|r| r.project != to_add.project);
                    } else {
                        pool.push(to_add.clone());
                        l.app.refresh_choices_for(Scope {
                            project: to_add.project.clone(),
                            provider: Provider::OpenCode,
                        });
                    }
                    l.swarm.balance_setup();
                })
                .build(k)
                .h(28.)
                .self_center()
                .key(format!("swarm-runner-{project}")),
        );
        if let Some(r) = selected {
            for (reader, label, n) in [
                (true, "explorers", r.readers),
                (false, "writers", r.writers),
            ] {
                let mut controls = row()
                    .gap(2.)
                    .center_y()
                    .child(ui::caption(format!("{n} {label}"), k));
                for plus in [false, true] {
                    let p = project.clone();
                    controls = controls.child(
                        ui::Button::new(if plus { "+" } else { "−" })
                            .variant(ButtonVariant::GhostMuted)
                            .disabled(if plus { n >= MAX_WORKERS } else { n == 0 })
                            .on_press(move |s: &mut Workspace| {
                                if let Some(r) = live_mut(s)
                                    .swarm
                                    .setup
                                    .pool
                                    .iter_mut()
                                    .find(|r| r.project == p)
                                {
                                    let value = if reader {
                                        &mut r.readers
                                    } else {
                                        &mut r.writers
                                    };
                                    *value = if plus {
                                        (*value + 1).min(MAX_WORKERS)
                                    } else {
                                        value.saturating_sub(1)
                                    };
                                }
                            })
                            .build(k)
                            .size(24., 24.)
                            .self_center()
                            .help(format!(
                                "{} {label} on {name}",
                                if plus { "Add" } else { "Remove" }
                            )),
                    );
                }
                line = line.child(controls);
            }
        }
        panel = panel.child(line.flex_wrap());
    }
    for item in &pending {
        let id = item.id.clone();
        let mut line = row()
            .w_full()
            .center_y()
            .gap(8.)
            .key(format!("swarm-pending-runner-{}", item.id))
            .child(ui::caption(&item.name, k).color(k.c.text_base));
        if let Some(err) = &item.error {
            line = line
                .child(
                    ui::caption(err, k)
                        .color(k.c.danger.fg)
                        .truncate()
                        .grow(1.)
                        .min_w(0.)
                        .help(err),
                )
                .child(
                    ui::Button::new("Retry")
                        .variant(ButtonVariant::Outline)
                        .on_press(move |s: &mut Workspace| {
                            let l = live_mut(s);
                            l.app.refresh_remote(&id);
                            l.schedule();
                        })
                        .build(k)
                        .h(25.)
                        .self_center(),
                );
        } else {
            line = line.child(ui::busy_text(&item.status, k.ty.small, k));
        }
        panel = panel.child(line);
    }
    if !setup.pool.is_empty() {
        match setup.check_capacity() {
            Ok(()) => {
                panel = panel.child(
                    ui::caption(
                        "Capacity available. Selected VMs must match the published commit and worker models.",
                        k,
                    )
                    .wrap(),
                );
            }
            Err(err) => {
                panel = panel.child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(8.)
                        .child(
                            ui::caption(err, k)
                                .color(k.c.warning.fg)
                                .wrap()
                                .grow(1.)
                                .min_w(0.),
                        )
                        .child(
                            ui::Button::new("Auto-balance")
                                .variant(ButtonVariant::Outline)
                                .on_press(|s: &mut Workspace| live_mut(s).swarm.balance_setup())
                                .build(k)
                                .h(26.)
                                .self_center()
                                .key("swarm-balance-pool"),
                        ),
                );
            }
        }
    } else if !ready.is_empty() {
        panel = panel
            .child(ui::caption("Select at least one VM above, or provision more below.", k).wrap());
    }
    let provision = provision_bar(s, i, ready.is_empty(), recommended_add, provision_count, k);
    if !ready.is_empty() || !pending.is_empty() {
        panel.child(ui::divider(k)).child(provision)
    } else {
        panel.child(
            col()
                .w_full()
                .gap(10.0)
                .padding(12.0)
                .radius(8.0)
                .fill(k.c.bg_deep)
                .border(1.0, k.c.border_base)
                .child(
                    ui::caption(
                        "No OpenCode runner VMs are ready for this project yet. Provision VMs below to run workers remotely.",
                        k,
                    )
                    .wrap(),
                )
                .child(provision),
        )
    }
}

fn provision_bar(
    s: &Workspace,
    i: usize,
    no_ready: bool,
    recommended_add: usize,
    provision_count: usize,
    k: &Kit,
) -> El {
    let l = live(s);
    if matches!(l.app.remote.connection, Connection::SignedOut) {
        return row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(
                ui::caption(
                    "Connect Boat to provision OpenCode runner VMs for this project.",
                    k,
                )
                .wrap()
                .grow(1.)
                .min_w(0.),
            )
            .child(
                ui::Button::new("Connect Boat…")
                    .icon(&ui::SERVER)
                    .variant(ButtonVariant::Outline)
                    .on_press(|s: &mut Workspace| {
                        let l = live_mut(s);
                        l.panels.settings_page = crate::settings::Page::Remote;
                        l.panels.set_overlay(Some(Screen::Settings));
                    })
                    .build(k)
                    .h(28.)
                    .self_center()
                    .key("swarm-connect-boat"),
            );
    }
    if l.app.remote.inventory.is_none() {
        return ui::busy_text("Connecting to Boat…", k.ty.small, k);
    }
    let source_path = l.app.swarm_runner_source(i);
    match &l.app.remote.picker {
        Some(Picker::Failed { project, error }) if source_path.as_deref() == Some(project) => {
            let project = project.clone();
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(
                    ui::caption(error, k)
                        .color(k.c.danger.fg)
                        .wrap()
                        .grow(1.)
                        .min_w(0.),
                )
                .child(
                    ui::Button::new("Retry")
                        .icon(&ui::REFRESH)
                        .variant(ButtonVariant::Outline)
                        .on_press(move |s: &mut Workspace| {
                            let l = live_mut(s);
                            l.app.remote_picker(project.clone());
                            l.schedule();
                        })
                        .build(k)
                        .h(28.)
                        .self_center()
                        .key("swarm-provision-retry"),
                )
        }
        Some(Picker::Ready(source)) if source_path.as_deref() == Some(source.project.as_str()) => {
            if source.published_tip.is_none() {
                return ui::caption(
                    "Push this branch to origin before provisioning runner VMs.",
                    k,
                )
                .color(k.c.warning.fg)
                .wrap();
            }
            let size = l.swarm.provision_size;
            let lifetime = l.swarm.provision_lifetime;
            let action = if no_ready {
                format!("Provision {}", plural_vms(provision_count))
            } else if recommended_add > 0 {
                format!("Provision {} more", plural_vms(provision_count))
            } else {
                format!("Add {}", plural_vms(provision_count))
            };
            row()
                .w_full()
                .center_y()
                .flex_wrap()
                .gap(6.)
                .child(
                    row()
                        .center_y()
                        .gap(2.)
                        .child(
                            ui::Button::new("−")
                                .variant(ButtonVariant::GhostMuted)
                                .disabled(provision_count <= 1)
                                .on_press(move |s: &mut Workspace| {
                                    live_mut(s).swarm.provision_count =
                                        Some(provision_count.saturating_sub(1).max(1));
                                })
                                .build(k)
                                .size(24., 24.)
                                .self_center()
                                .key("swarm-provision-dec")
                                .help("Fewer VMs to provision"),
                        )
                        .child(
                            ui::caption(plural_vms(provision_count), k)
                                .color(k.c.text_base)
                                .px(4.),
                        )
                        .child(
                            ui::Button::new("+")
                                .variant(ButtonVariant::GhostMuted)
                                .disabled(provision_count >= MAX_PROVISION_VMS)
                                .on_press(move |s: &mut Workspace| {
                                    live_mut(s).swarm.provision_count =
                                        Some((provision_count + 1).min(MAX_PROVISION_VMS));
                                })
                                .build(k)
                                .size(24., 24.)
                                .self_center()
                                .key("swarm-provision-inc")
                                .help("More VMs to provision"),
                        ),
                )
                .child(
                    ui::Button::new(format!("{} · {}", size_label(size), lifetime.label()))
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(move |s: &mut Workspace| {
                            live_mut(s).swarm.provision_size = next_size(size);
                        })
                        .build(k)
                        .h(26.)
                        .self_center()
                        .key("swarm-provision-size")
                        .help("Cycle VM size"),
                )
                .child(rune::el().grow(1.))
                .child(
                    ui::Button::new(action)
                        .icon(&ui::SERVER)
                        .variant(if no_ready {
                            ButtonVariant::Contrast
                        } else {
                            ButtonVariant::Outline
                        })
                        .on_press(move |s: &mut Workspace| {
                            let l = live_mut(s);
                            let ids =
                                l.app
                                    .provision_swarm_runners(provision_count, size, lifetime);
                            l.swarm.provisioning_ids.extend(ids);
                            l.swarm.provision_count = None;
                            l.schedule();
                        })
                        .build(k)
                        .h(28.)
                        .self_center()
                        .key("swarm-provision-runners"),
                )
        }
        _ => col().child(ui::busy_text("Checking repository on Boat…", k.ty.small, k)),
    }
}

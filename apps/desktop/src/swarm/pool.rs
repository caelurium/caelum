use super::{ModelTarget, Workspace, eyebrow, live, live_mut};
use crate::{live::Live, ui};
use caelum_core::application::{
    Provider, Scope,
    swarm::{MAX_WORKERS, Setup},
};
use rune::{El, col, row};
use rune_kit::{ButtonVariant, Kit};

pub(crate) fn catalogue(l: &Live, i: usize, target: ModelTarget) -> Scope {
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

pub(super) fn picker(s: &Workspace, i: usize, setup: &Setup, k: &Kit) -> El {
    let l = live(s);
    let mut panel = ui::card(k).gap(6.).child(eyebrow("REMOTE RUNNERS", k));
    let ready = l.app.swarm_runners(i);
    if ready.is_empty() {
        return panel.child(
            ui::caption(
                "Prepare an OpenCode VM for this project to launch workers.",
                k,
            )
            .wrap(),
        );
    }
    for runner in ready {
        let selected = setup.pool.iter().find(|r| r.project == runner.project);
        let checked = selected.is_some();
        let name = runner.name.clone();
        let project = runner.project.clone();
        let mut line = row().w_full().center_y().gap(6.).child(
            ui::Button::new(format!("{} {name}", if checked { "✓" } else { "+" }))
                .variant(ButtonVariant::Outline)
                .on_press(move |s: &mut Workspace| {
                    let l = live_mut(s);
                    let pool = &mut l.swarm.setup.pool;
                    if checked {
                        pool.retain(|r| r.project != runner.project);
                    } else {
                        pool.push(runner.clone());
                        l.app.refresh_choices_for(Scope {
                            project: runner.project.clone(),
                            provider: Provider::OpenCode,
                        });
                    }
                })
                .build(k)
                .key(format!("swarm-runner-{project}")),
        );
        if let Some(r) = selected {
            for (reader, label, n) in [(true, "readers", r.readers), (false, "writers", r.writers)]
            {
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
    let detail = if setup.pool.is_empty() {
        "Select at least one VM. All workers run remotely.".into()
    } else {
        setup.check_capacity().err().unwrap_or_else(||"Capacity available. All selected VMs must match the published commit and worker models.".into())
    };
    panel.child(col().child(ui::caption(detail, k).wrap()))
}

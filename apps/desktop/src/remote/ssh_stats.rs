//! A personal machine has one CPU history across all its checkouts and providers.
use crate::{
    Workspace,
    live::{Live, live_mut},
    ui,
};
use caelum_core::{
    host_stats::{HostHistory, HostSample},
    remote::{
        SshMachine,
        native::{SshStatsRequest, monitor_ssh_machine},
    },
};
use rune::{El, Waker, row};
use rune_kit::Kit;

#[cfg(test)]
mod tests;

pub(crate) enum Reading {
    Sampling,
    Live(HostHistory),
    Failed(String),
}

pub(super) struct Watch {
    machine: SshMachine,
    request: Option<SshStatsRequest>,
    reading: Reading,
}

impl Watch {
    fn start(machine: &SshMachine, wake: Option<Waker>) -> Self {
        let mut watch = Self {
            machine: machine.clone(),
            request: None,
            reading: Reading::Sampling,
        };
        if let Some(wake) = wake {
            match monitor_ssh_machine(machine.clone(), move || wake()) {
                Ok(request) => watch.request = Some(request),
                Err(error) => watch.reading = Reading::Failed(error),
            }
        }
        watch
    }

    fn update(&mut self, result: Result<HostSample, String>) {
        match result {
            Ok(sample) => match &mut self.reading {
                Reading::Live(history) => history.push(sample),
                _ => self.reading = Reading::Live(HostHistory::from_sample(sample)),
            },
            Err(error) => {
                self.request = None;
                self.reading = Reading::Failed(error);
            }
        }
    }
}

pub(crate) fn reading<'a>(l: &'a Live, id: &str) -> Option<&'a Reading> {
    let watch = l.remote.ssh_stats.get(id)?;
    (l.app.remote.saved.ssh_machines.get(id) == Some(&watch.machine)).then_some(&watch.reading)
}

pub(crate) fn retry_failed(l: &mut Live) {
    l.remote
        .ssh_stats
        .retain(|_, watch| !matches!(watch.reading, Reading::Failed(_)));
}

pub(super) fn sync(l: &mut Live) -> bool {
    if l.fixture || l.evaluation {
        return false;
    }
    if l.app.window_background {
        l.remote.ssh_stats.clear();
        return false;
    }
    let detail = super::inspection::owner(l)
        .and_then(|id| l.app.remote.saved.checkouts.get(id)?.ssh_machine_id())
        .or_else(|| super::personal::stats_owner(l));
    let mut visible = crate::overview::visible_ssh(l);
    if let Some(id) = detail {
        visible.push(id.to_owned());
    }
    let machines = &l.app.remote.saved.ssh_machines;
    let wake = l.waker();
    let watches = &mut l.remote.ssh_stats;
    // Retire hidden or edited endpoints before reading any queued results.
    watches.retain(|id, watch| visible.contains(id) && machines.get(id) == Some(&watch.machine));
    let mut changed = false;
    for id in visible {
        let Some(machine) = machines.get(&id) else {
            continue;
        };
        let watch = watches.entry(id).or_insert_with(|| {
            changed = true;
            Watch::start(machine, wake.clone())
        });
        if let Some(result) = watch.request.as_ref().and_then(SshStatsRequest::try_recv) {
            watch.update(result);
            changed = true;
        }
    }
    changed
}

pub(super) fn details(l: &Live, id: &str, k: &Kit) -> El {
    let line = row()
        .key("ssh-machine-stats")
        .role("status")
        .w_full()
        .min_h(24.)
        .center_y()
        .gap(8.);
    match reading(l, id) {
        Some(Reading::Live(host)) => line
            .flex_wrap()
            .gap(20.)
            .child(
                row()
                    .center_y()
                    .gap(6.)
                    .child(ui::caption("CPU", k))
                    .child(ui::cpu_history(host, k))
                    .child(
                        ui::metadata(format!("{:.0}%", host.cpu_percent), k).color(k.c.text_base),
                    ),
            )
            .child(
                row()
                    .center_y()
                    .gap(6.)
                    .child(ui::caption("Memory", k))
                    .child(
                        ui::metadata(format!("{:.1} / {:.1} GB", host.used_gb, host.total_gb), k)
                            .color(k.c.text_base),
                    ),
            ),
        Some(Reading::Failed(error)) => {
            let id = id.to_owned();
            line.child(
                ui::caption("Stats unavailable", k)
                    .help(error)
                    .description(error),
            )
            .child(
                crate::quiet_button(&ui::REFRESH, "Retry machine stats")
                    .on_press(move |s: &mut Workspace| {
                        live_mut(s).remote.ssh_stats.remove(&id);
                    })
                    .build(k)
                    .key("ssh-retry-stats"),
            )
        }
        _ => line.child(ui::caption("Reading machine stats…", k)),
    }
}

pub(super) fn scene(l: &mut Live, id: &str) {
    let machine = &l.app.remote.saved.ssh_machines[id];
    let mut watch = Watch::start(machine, None);
    for cpu_percent in [21., 36., 30., 44., 65., 71., 62., 49., 42., 38.] {
        watch.update(Ok(HostSample {
            name: machine.name.clone(),
            cpu_percent,
            used_gb: 18.4,
            total_gb: 64.,
        }));
    }
    l.remote.ssh_stats.insert(id.into(), watch);
}

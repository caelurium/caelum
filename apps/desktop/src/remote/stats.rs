use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::remote::{Activity, Checkout, Job, Lifetime, Monitor, Phase, Process};
use rune::{El, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(super) fn wide() -> bool {
    rune::memo::window_layout("main-pane").is_none_or(|r| r[2] >= 520.0)
}
fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub(super) fn sync(l: &mut Live, tx: &mut Tx, now: Instant) {
    if l.fixture || l.evaluation {
        return;
    }
    let unix_now = unix_now();
    let deadlines: Vec<_> = l
        .app
        .remote
        .saved
        .checkouts
        .iter()
        .filter_map(|(id, checkout)| {
            if checkout.ssh_machine_id().is_some() {
                return None;
            }
            let Phase::Ready { machine, .. } = &checkout.phase else {
                return None;
            };
            Some((
                id.clone(),
                machine.key.clone(),
                machine.auto_stop_unix?,
                checkout.lifetime,
            ))
        })
        .collect();
    let active_deadlines: std::collections::HashSet<_> = deadlines
        .iter()
        .map(|(_, machine, deadline, _)| (machine.clone(), *deadline))
        .collect();
    l.remote
        .checked_deadlines
        .retain(|key| active_deadlines.contains(key));
    let mut next_auto_stop = None;
    for (id, machine, deadline, lifetime) in deadlines {
        if l.app.remote.jobs.contains_key(&id)
            || matches!(l.app.remote.lifetimes.get(&id), Some(Job::Busy(_)))
        {
            continue;
        }
        let active = l.app.sessions.iter().any(|session| {
            caelum_core::remote::native::checkout_id(&session.scope.project) == Some(id.as_str())
                && session.working()
        });
        let at = if active {
            deadline.saturating_sub(300)
        } else {
            deadline.saturating_add(6)
        };
        let remaining = at.saturating_sub(unix_now);
        if remaining > 0 {
            let remaining = Duration::from_secs(remaining as u64);
            next_auto_stop =
                Some(next_auto_stop.map_or(remaining, |next: Duration| next.min(remaining)));
            continue;
        }
        let key = (machine, deadline);
        if l.remote.checked_deadlines.insert(key) {
            if active {
                l.app.set_vm_lifetime(&id, lifetime);
            } else {
                l.app.refresh_remote(&id);
            }
        }
    }
    if let Some(at) = next_auto_stop {
        tx.wake_after(at);
    }
    let inspected = super::inspection::owner(l);
    let id = if l.app.window_background {
        None
    } else if inspected.is_some() {
        inspected
    } else if l.panels.screen == Screen::Remote && l.panels.overlay().is_none() {
        l.app.remote.saved.selected.as_deref()
    } else if l.panels.screen == Screen::Conversation && l.panels.overlay().is_none() {
        super::native::selected(l)
    } else {
        None
    };
    let Some((id, checkout)) = id.and_then(|id| l.app.remote.saved.checkouts.get_key_value(id))
    else {
        l.app.monitor_remote(None, now);
        return;
    };
    if checkout.ssh_machine_id().is_some() {
        l.app.monitor_remote(None, now);
        return;
    }
    let visible = (inspected.is_some() || (wide() && checkout.pinned_stats)).then(|| id.clone());
    if let Some(at) = l.app.monitor_remote(visible.as_deref(), now) {
        tx.wake_after(at.saturating_duration_since(now));
    }
}

fn process(p: &Process) -> String {
    format!("{} · {:.0}% CPU", p.name, p.cpu_percent)
}

pub(super) fn pinned(s: &Workspace, k: &Kit, id: &str, c: &Checkout) -> Option<El> {
    if c.ssh_machine_id().is_some()
        || !c.pinned_stats
        || !wide()
        || super::inspection::owner(live(s)) == Some(id)
    {
        return None;
    }
    let sample = live(s).app.remote.monitor.sample(id)?;
    let Activity::Live(Some(p)) = &sample.activity else {
        return None;
    };
    Some(
        ui::caption(process(p), k)
            .truncate()
            .shrink()
            .min_w(0.0)
            .key("remote-pinned-stats"),
    )
}

fn info(label: &str, value: El, k: &Kit) -> El {
    row()
        .w_full()
        .center_y()
        .justify_between()
        .gap(12.0)
        .min_h(32.0)
        .child(text(label).font(k.ty.ui).color(k.c.text_muted))
        .child(value.shrink().min_w(0.0))
}

fn machine_panel(name: &str, detail: &str, state: El, k: &Kit) -> El {
    let header = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(super::machine_identity(
            name,
            detail,
            crate::theme::section_title(),
            k,
        ))
        .child(state);
    col()
        .w_full()
        .gap(10.0)
        .pb(4.0)
        .key("remote-machine-details")
        .child(header)
}

fn ssh_details(s: &Workspace, k: &Kit, id: &str, c: &Checkout, machine_id: &str) -> El {
    use caelum_core::{
        application::Provider,
        remote::native::{Status, checkout_id, runner_project},
    };
    let l = live(s);
    let app = &l.app;
    let endpoint = app
        .remote
        .saved
        .ssh_machines
        .get(machine_id)
        .map(|machine| machine.display_address())
        .unwrap_or_default();
    let project = crate::checkouts::focused_project(l).filter(|p| checkout_id(p) == Some(id));
    let provider = match project {
        Some(p) if runner_project(p) => Provider::OpenCode,
        Some(_) => Provider::Codex,
        None => super::native::personal_provider(app, id),
    };
    let lane = super::native::personal_lane(app, id, Some(provider));
    let connection = l.native.status(&lane);
    let status = super::status::status_with(&app.remote, id, c, connection);
    let route = l.panels.route_id();
    let target = id.to_owned();
    let reconnect = move |s: &mut Workspace| {
        let l = live_mut(s);
        if l.panels.route_id() == route && super::inspection::owner(l) == Some(&target) {
            l.native.retry(&lane);
        }
    };
    let action = match connection {
        Some(Status::Connected) => Some(
            crate::quiet_button(&ui::REFRESH, "Reconnect over SSH")
                .on_press(reconnect)
                .build(k),
        ),
        Some(Status::Disconnected(_)) => Some(
            ui::Button::new("Reconnect")
                .variant(ButtonVariant::Neutral)
                .on_press(reconnect)
                .build(k),
        ),
        _ => None,
    };
    let header = row()
        .center_y()
        .gap(6.)
        .child(status.view(k))
        .children(action.map(|a| a.key("ssh-reconnect")));
    let path = c.root.as_deref().unwrap_or(&c.source.repository);
    let copy_key = crate::code_view::source_key(id, "ssh-copy-root");
    let copy = crate::copy_feedback::button(s, &copy_key, "Copy checkout path")
        .on_press_tx({
            let key = copy_key.clone();
            let path = path.to_owned();
            move |s: &mut Workspace, tx| {
                crate::copy_feedback::text(s, tx, key.clone(), path.clone())
            }
        })
        .build(k)
        .key(copy_key);
    machine_panel(c.title(), &endpoint, header, k)
        .child(super::ssh_stats::details(l, machine_id, k))
        .child(ui::divider(k))
        .child(info(
            "Checkout",
            row()
                .gap(4.0)
                .center_y()
                .child(
                    ui::metadata(path, k)
                        .color(k.c.text_base)
                        .truncate_middle()
                        .min_w(0.0)
                        .shrink()
                        .help_when_truncated(path),
                )
                .child(copy),
            k,
        ))
        .children(
            project
                .and_then(|p| crate::checkouts::branch_label(app, p))
                .map(|branch| {
                    info(
                        "Branch",
                        ui::metadata(branch, k)
                            .color(k.c.text_base)
                            .truncate_middle()
                            .help_when_truncated(branch)
                            .key("ssh-stats-branch"),
                        k,
                    )
                }),
        )
        .child(info(
            "Harness",
            text(provider.name())
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
            k,
        ))
}

pub(super) fn details(s: &Workspace, k: &Kit, id: &str, c: &Checkout) -> El {
    if let Some(machine_id) = c.ssh_machine_id() {
        return ssh_details(s, k, id, c, machine_id);
    }
    let r = &live(s).app.remote;
    let machine = c.machine().unwrap();
    let route = live(s).panels.route_id();
    let target = id.to_owned();
    let key = machine.key.clone();
    let owner = move |s: &Workspace| {
        let l = live(s);
        (l.panels.route_id() == route
            && super::inspection::owner(l) == Some(&target)
            && l.app.remote.saved.checkouts.get(&target)?.machine()?.key == key)
            .then(|| target.clone())
    };
    let refresh = crate::quiet_button(&ui::REFRESH, "Refresh machine stats")
        .on_press({
            let owner = owner.clone();
            move |s: &mut Workspace| {
                let Some(id) = owner(s) else { return };
                let l = live_mut(s);
                l.app.remote.monitor = Monitor::Off;
                l.app.refresh_remote(&id);
            }
        })
        .build(k)
        .key("remote-refresh-stats");
    let mut panel = machine_panel(
        &machine.name,
        &c.source.repository,
        row()
            .center_y()
            .gap(6.0)
            .child(super::machine_status(&machine.state, k))
            .child(refresh),
        k,
    )
    .child(ui::divider(k));
    let resume = matches!(machine.state.as_str(), "stopped" | "archived");
    let mut metrics = col().w_full().child(info(
        "Active thread",
        super::status::status(r, id, c).view(k),
        k,
    ));
    let sample = r.monitor.sample(id);
    if let Some(sample) = sample {
        if let (Some(cpu), Some(ram)) = (sample.vcpu, sample.memory_gb) {
            metrics = metrics.child(info(
                "Capacity",
                ui::metadata(format!("{cpu} vCPU · {ram} GB RAM"), k).color(k.c.text_base),
                k,
            ));
        }
        let (label, p) = match &sample.activity {
            Activity::Live(p) => ("Busy now", p.as_ref()),
            Activity::LastSample(p) => ("Last sample", p.as_ref()),
            Activity::Unavailable => ("Processes", None),
        };
        let value = if let Some(p) = p {
            let cpu = format!("{:.0}% CPU", p.cpu_percent);
            let usage = match p.memory_mb {
                Some(ram) => format!("{cpu} · {ram:.0} MB"),
                None => cpu,
            };
            row()
                .center_y()
                .gap(8.0)
                .child(
                    text(&p.name)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate()
                        .shrink()
                        .min_w(0.0)
                        .help_when_truncated(&p.name),
                )
                .child(ui::metadata(usage, k).color(k.c.text_base))
        } else {
            ui::caption("No process sample", k)
        };
        metrics = metrics.child(info(label, value, k));
    }
    panel = panel.child(metrics);
    if let Monitor::Failed { owner, error } = &r.monitor
        && owner == id
    {
        panel = panel.child(ui::notice("Couldn’t read machine stats", error, k).role("alert"));
    } else if sample.is_none() && matches!(c.phase, Phase::Ready { .. }) {
        panel = panel.child(super::loading("Reading machine stats…", k));
    }
    if !resume {
        let editable = live(s).app.can_set_vm_lifetime(id);
        let mut choices = ui::segmented_track()
            .w_full()
            .flex_wrap()
            .role("radiogroup")
            .label("Set auto-stop from now");
        for time in Lifetime::CHOICES {
            let active = c.lifetime == time;
            let segment = ui::segment(time.label(), active, k)
                .grow(1.0)
                .role("radio")
                .checked(active)
                .key(format!("set-vm-lifetime-{}", time.label()));
            choices = choices.child(if editable {
                let owner = owner.clone();
                segment.on_press(move |s: &mut Workspace| {
                    if let Some(id) = owner(s) {
                        live_mut(s).app.set_vm_lifetime(&id, time);
                    }
                })
            } else {
                segment.disabled(true).opacity(0.5)
            });
        }
        panel =
            panel.child(ui::divider(k)).child(
                col()
                    .w_full()
                    .gap(4.0)
                    .child(info(
                        "Auto-stop",
                        text(auto_stop(machine.auto_stop_unix))
                            .font(k.ty.ui_medium)
                            .color(k.c.text_base),
                        k,
                    ))
                    .child(choices.help(
                        "Set auto-stop from now. Active native turns renew the saved lifetime.",
                    )),
            );
    }
    if let Some(job) = r.lifetimes.get(id) {
        panel = panel.child(match job {
            Job::Failed(e) => ui::notice("Couldn’t update auto-stop", e, k).role("alert"),
            _ => super::loading("Updating auto-stop…", k),
        });
    }
    panel.child(ui::divider(k)).child(
        row()
            .w_full()
            .flex_wrap()
            .center_y()
            .gap(6.0)
            .child(
                ui::Button::new(if c.pinned_stats {
                    "Unpin stats"
                } else {
                    "Pin stats"
                })
                .variant(ButtonVariant::GhostMuted)
                .on_press({
                    let owner = owner.clone();
                    move |s: &mut Workspace| {
                        if let Some(id) = owner(s)
                            && let Some(c) = live_mut(s).app.remote.saved.checkouts.get_mut(&id)
                        {
                            c.pinned_stats = !c.pinned_stats;
                        }
                    }
                })
                .build(k)
                .key("remote-pin-stats"),
            )
            .child(rune::el().grow(1.0))
            .children((live(s).panels.screen == Screen::Remote).then(|| {
                ui::Button::new("Changes")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(|s: &mut Workspace| {
                        live_mut(s).panels.clear_routes();
                        super::open_changes(s);
                    })
                    .build(k)
            }))
            .child(
                ui::Button::new(if resume { "Resume" } else { "Stop machine" })
                    .variant(if resume {
                        ButtonVariant::Contrast
                    } else {
                        ButtonVariant::Neutral
                    })
                    .on_press(move |s: &mut Workspace| {
                        if let Some(id) = owner(s) {
                            live_mut(s).app.power_remote(&id, resume);
                        }
                    })
                    .build(k),
            ),
    )
}

fn auto_stop(deadline: Option<i64>) -> String {
    let Some(deadline) = deadline else {
        return "Off".into();
    };
    let left = deadline.saturating_sub(unix_now());
    if left <= 0 {
        return "Due now".into();
    }
    let mins = left.div_euclid(60) + i64::from(left % 60 != 0);
    match (mins / 60, mins % 60) {
        (0, m) => format!("in {m} min"),
        (h, 0) => format!("in {h} h"),
        (h, m) => format!("in {h} h {m} min"),
    }
}

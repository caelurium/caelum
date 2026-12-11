use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::remote::{Activity, Checkout, Job, Lifetime, Monitor, Phase, Process};
use rune::{El, Tx, col, icon, row, text};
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

fn info(label: &str, value: impl Into<String>, k: &Kit) -> El {
    row()
        .w_full()
        .center_y()
        .justify_between()
        .gap(12.0)
        .py(6.0)
        .child(ui::caption(label, k))
        .child(
            text(value.into())
                .font(k.ty.small_medium)
                .color(k.c.text_base)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
}

fn ssh_details(s: &Workspace, k: &Kit, id: &str, c: &Checkout) -> El {
    let l = live(s);
    let app = &l.app;
    let machine = c.machine().unwrap();
    let endpoint = c
        .ssh_machine_id()
        .and_then(|machine| app.remote.saved.ssh_machines.get(machine))
        .map(|machine| match machine.port {
            Some(port) => format!("{}:{port}", machine.destination),
            None => machine.destination.clone(),
        })
        .unwrap_or_default();
    let lane = crate::remote::native::personal_lane(app, id).unwrap_or_else(|| {
        if c.opencode_runner {
            format!("{id}/opencode")
        } else {
            id.to_owned()
        }
    });
    let status = super::status::status_with(&app.remote, id, c, l.native.status(&lane));
    let header = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(
            row()
                .size(30.0, 30.0)
                .center()
                .radius(7.0)
                .fill(k.c.layer_02)
                .child(icon(&ui::SERVER, 15.0).color(k.c.icon_accent)),
        )
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .gap(2.0)
                .child(
                    text(&machine.name)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate(),
                )
                .child(ui::caption(&endpoint, k).truncate()),
        );
    let reconnect = lane.clone();
    col()
        .w_full()
        .gap(10.0)
        .pb(4.0)
        .key("remote-machine-details")
        .child(header)
        .child(ui::divider(k))
        .child(status.view(k))
        .child(ui::divider(k))
        .child(
            row().w_full().justify_end().child(
                ui::Button::new("Reconnect")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(move |s: &mut Workspace| live_mut(s).native.retry(&reconnect))
                    .build(k)
                    .key("ssh-reconnect"),
            ),
        )
}

pub(super) fn details(s: &Workspace, k: &Kit, id: &str, c: &Checkout) -> El {
    if c.ssh_machine_id().is_some() {
        return ssh_details(s, k, id, c);
    }
    let r = &live(s).app.remote;
    let machine = c.machine().unwrap();
    let state_pill = row()
        .center_y()
        .gap(5.0)
        .px(7.0)
        .py(2.0)
        .radius(5.0)
        .fill(k.c.layer_02)
        .child(
            rune::el()
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(super::machine_dot_color(&machine.state, k))
                .a11y_hidden(),
        )
        .child(ui::caption(&machine.state, k));
    let header = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(
            row()
                .size(30.0, 30.0)
                .center()
                .radius(7.0)
                .fill(k.c.layer_02)
                .child(icon(&ui::SERVER, 15.0).color(k.c.icon_accent)),
        )
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .gap(2.0)
                .child(
                    text(&machine.name)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate(),
                )
                .child(ui::caption(&c.source.repository, k).truncate()),
        )
        .child(state_pill);
    let mut box_ = col()
        .w_full()
        .gap(10.0)
        .pb(4.0)
        .key("remote-machine-details")
        .child(header);
    let resume = matches!(machine.state.as_str(), "stopped" | "archived");
    let ttl = if resume {
        "Stopped".into()
    } else {
        machine.auto_stop_unix.map_or_else(
            || "Off".into(),
            |t| {
                let left = t.saturating_sub(unix_now());
                if left <= 0 {
                    "Due now".into()
                } else {
                    let mins = left.div_euclid(60) + i64::from(left % 60 != 0);
                    match (mins / 60, mins % 60) {
                        (0, m) => format!("in {m} min"),
                        (h, 0) => format!("in {h} h"),
                        (h, m) => format!("in {h} h {m} min"),
                    }
                }
            },
        )
    };
    let mut metrics = col()
        .w_full()
        .gap(0.0)
        .child(ui::divider(k))
        .child(info("Auto-stop", ttl, k))
        .child(ui::divider(k))
        .child(info(
            "Active thread",
            super::status::status(r, id, c).label,
            k,
        ));
    let sample = r.monitor.sample(id);
    if let Some(sample) = sample {
        if let (Some(cpu), Some(ram)) = (sample.vcpu, sample.memory_gb) {
            metrics = metrics.child(ui::divider(k)).child(info(
                "Capacity",
                format!("{cpu} vCPU · {ram} GB RAM"),
                k,
            ));
        }
        let (label, p) = match &sample.activity {
            Activity::Live(p) => ("Busy now", p.as_ref()),
            Activity::LastSample(p) => ("Last sample", p.as_ref()),
            Activity::Unavailable => ("Processes", None),
        };
        let value = p.map_or_else(
            || "No process sample".into(),
            |p| {
                let cpu = process(p);
                p.memory_mb
                    .map_or(cpu.clone(), |ram| format!("{cpu} · {ram:.0} MB RAM"))
            },
        );
        metrics = metrics.child(ui::divider(k)).child(info(label, value, k));
    }
    box_ = box_.child(metrics.child(ui::divider(k)));
    if let Monitor::Failed { owner, error } = &r.monitor
        && owner == id
    {
        box_ = box_.child(ui::notice("Couldn’t read machine stats", error, k).role("alert"));
    } else if sample.is_none() && matches!(c.phase, Phase::Ready { .. }) {
        box_ = box_.child(super::loading("Reading machine stats…", k));
    }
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
    if !resume {
        let editable = live(s).app.can_set_vm_lifetime(id);
        let mut choices = ui::segmented_track()
            .self_start()
            .flex_wrap()
            .role("radiogroup")
            .label("Set auto-stop from now");
        for time in Lifetime::CHOICES {
            let active = c.lifetime == time;
            let segment = ui::segment(time.label(), active, k)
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
        box_ = box_.child(
            col()
                .w_full()
                .gap(5.0)
                .child(
                    text("Set auto-stop from now")
                        .font(k.ty.small_medium)
                        .color(k.c.text_base),
                )
                .child(choices)
                .child(
                    ui::caption(
                        "Active native turns renew auto-stop using the saved lifetime.",
                        k,
                    )
                    .wrap(),
                ),
        );
    }
    if let Some(job) = r.lifetimes.get(id) {
        box_ = box_.child(match job {
            Job::Failed(e) => ui::notice("Couldn’t update auto-stop", e, k).role("alert"),
            _ => super::loading("Updating auto-stop…", k),
        });
    }
    box_.child(ui::divider(k)).child(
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
                crate::quiet_button(&ui::REFRESH, "Refresh machine stats")
                    .on_press({
                        let owner = owner.clone();
                        move |s: &mut Workspace| {
                            let Some(id) = owner(s) else { return };
                            let l = live_mut(s);
                            l.app.remote.monitor = Monitor::Off;
                            l.app.refresh_remote(&id);
                        }
                    })
                    .build(k),
            )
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

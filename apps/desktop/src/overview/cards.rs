use super::{LAPTOP, usage};
use crate::{
    Workspace,
    live::{Live, live},
    remote::ssh_stats::{self, Reading},
    ui,
};
use caelum_core::{
    application::Task,
    host_stats::HostHistory,
    remote::{Activity, Checkout, Monitor, SshMachine},
};
use rune::{El, ScrollSpec, TextStyle, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar};

#[cfg(test)]
mod tests;

const SINGLE_ROW_WIDTH: f32 = 520.0;

pub(super) fn view(s: &Workspace, pane_width: f32, compact: bool, k: &Kit) -> El {
    let card_width = if pane_width >= SINGLE_ROW_WIDTH {
        pane_width / 3.
    } else if pane_width >= 356. {
        pane_width / 2.
    } else {
        pane_width
    };
    let narrow_card = card_width < 300.;
    let activity = ui::inline_action(section_card("Activity", activity_card(s, compact, k), k), k)
        .key("overview-statistics")
        .label("Session statistics")
        .help("Open statistics")
        .on_press(crate::commands::open_stats);
    let machines =
        section_card("Machines", machines_card(s, card_width, k), k).key("overview-machines");
    let usage =
        section_card("Allowances", usage::card(s, narrow_card, k), k).key("overview-allowances");
    let gap = if compact { 8.0 } else { 12.0 };
    let cards = if pane_width >= SINGLE_ROW_WIDTH {
        row().equal_columns(3).children([activity, machines, usage])
    } else if pane_width >= 356.0 {
        col().child(activity).child(
            row()
                .w_full()
                .equal_columns(2)
                .gap(gap)
                .children([machines, usage]),
        )
    } else {
        col().children([activity, ui::divider(k), machines, ui::divider(k), usage])
    };
    cards.key("overview-cards").w_full().gap(gap)
}

fn section_card(title: &str, body: El, k: &Kit) -> El {
    col()
        .min_w(0.0)
        .gap(6.0)
        .px(8.0)
        .py(8.0)
        .radius(8.0)
        .child(
            text(title)
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .group_color(k.c.text_base),
        )
        .child(body)
}

fn activity_card(s: &Workspace, compact: bool, k: &Kit) -> El {
    let l = live(s);
    let hist = l.app.activity_histogram(l.feed.displayed_at());
    let peak = hist.days.iter().copied().max().unwrap_or(1).max(1) as f32;
    let max_bar = if compact { 50.0 } else { 72.0 };
    let mut bars = row()
        .w_full()
        .h(max_bar)
        .gap(if compact { 3.0 } else { 5.0 })
        .items_end();
    for (idx, count) in hist.days.iter().copied().enumerate() {
        let days_ago = 13 - idx;
        let when = match days_ago {
            0 => "Today".to_owned(),
            1 => "Yesterday".to_owned(),
            n => format!("{n} days ago"),
        };
        let label = format!(
            "{when} · {count} {}",
            if count == 1 { "session" } else { "sessions" }
        );
        let h = if count == 0 {
            4.0
        } else {
            (count as f32 / peak * max_bar).max(10.0)
        };
        let fill = if count == 0 {
            k.alpha(k.c.text_accent, 0.14)
        } else {
            k.alpha(k.c.text_accent, 0.85)
        };
        bars = bars.child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .justify_end()
                .child(el().w_full().h(h).radius(3.0).fill(fill))
                .role("img")
                .label(&label)
                .help(label),
        );
    }
    let delta = hist.delta_percent.map(|pct| {
        let sign = if pct >= 0 { "+" } else { "" };
        let tone = if pct >= 0 {
            k.c.success.fg
        } else {
            k.c.danger.fg
        };
        text(format!("{sign}{pct}%"))
            .font(k.ty.small_medium)
            .color(tone)
    });
    col()
        .key("overview-card-activity")
        .gap(10.0)
        .child(
            row()
                .w_full()
                .items_end()
                .flex_wrap()
                .gap(7.0)
                .child(
                    text(hist.total.to_string())
                        .font(TextStyle::new(20.0, 600.0))
                        .color(k.c.text_base),
                )
                .child(ui::caption("last 14 days", k))
                .children(delta),
        )
        .child(bars)
}

fn machines_card(s: &Workspace, width: f32, k: &Kit) -> El {
    let l = live(s);
    let compact = width < 300.;
    let mut rows = col()
        .key("overview-card-machines")
        .w_full()
        .gap(if compact { 6.0 } else { 10.0 });
    if let Some(host) = &l.app.services.host {
        let (row, usage) = host_row(&LAPTOP, host, width, k);
        rows = rows.child(row.help(format!("{} · {usage}", host.name)));
    } else {
        let name = if cfg!(target_os = "macos") {
            "Local Mac"
        } else {
            "Local machine"
        };
        rows = rows.child(machine_row(
            &LAPTOP,
            name,
            None,
            None,
            if l.app.services.busy(&Task::HostStats) {
                "Sampling…"
            } else {
                "—"
            },
            k,
        ));
    }
    let mut remotes: Vec<RemoteMachine> = l
        .app
        .remote
        .saved
        .checkouts
        .iter()
        .filter(|(id, checkout)| !checkout.is_personal(id))
        .map(|(id, checkout)| RemoteMachine::Boat(id.as_str(), checkout))
        .chain(
            l.app
                .remote
                .saved
                .ssh_machines
                .iter()
                .map(|(id, machine)| RemoteMachine::Ssh(id.as_str(), machine)),
        )
        .collect();
    remotes.sort_by(|a, b| a.label().cmp(b.label()));
    let remote_rows: Vec<El> = remotes
        .into_iter()
        .map(|remote| match remote {
            RemoteMachine::Boat(id, checkout) => boat_row(l, id, checkout, compact, k),
            RemoteMachine::Ssh(id, machine) => {
                let rect = rune::Live::new([0.; 4]);
                let row = ssh_row(l, id, machine, width, k).drawn_rect_into(&rect);
                l.overview
                    .frame
                    .borrow_mut()
                    .ssh_rows
                    .push((id.to_owned(), rect));
                row
            }
        })
        .collect();
    if remote_rows.is_empty() {
        rows = rows.child(
            ui::inline_action(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .py(4.0)
                    .radius(6.0)
                    .child(icon(&ui::SERVER, 13.0).color(k.c.icon_muted).a11y_hidden())
                    .child(
                        text("Add remote VM…")
                            .font(k.ty.small)
                            .color(k.c.text_muted)
                            .group_color(k.c.text_base)
                            .grow(1.0),
                    ),
                k,
            )
            .label("Add remote VM")
            .on_press(crate::remote::open_create),
        );
    } else if remote_rows.len() <= 2 {
        rows = rows.children(remote_rows);
    } else {
        let list = col()
            .key("overview-machines-remotes")
            .w_full()
            .min_h(0.0)
            .gap(if compact { 6.0 } else { 10.0 })
            .max_h(if compact { 56.0 } else { 60.0 })
            .children(remote_rows)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .scroll_bar(k);
        rows = rows.child(l.overview.frame.borrow_mut().ssh_viewport(list));
    }
    rows
}

enum RemoteMachine<'a> {
    Boat(&'a str, &'a Checkout),
    Ssh(&'a str, &'a SshMachine),
}

impl RemoteMachine<'_> {
    fn label(&self) -> &str {
        match self {
            Self::Boat(_, checkout) => checkout.title(),
            Self::Ssh(_, machine) => &machine.name,
        }
    }
}

fn boat_row(l: &Live, id: &str, checkout: &Checkout, compact: bool, k: &Kit) -> El {
    let sample = l.app.remote.monitor.sample(id);
    let state = checkout
        .machine()
        .map(|m| m.state.as_str())
        .unwrap_or("setup");
    let capacity = sample
        .and_then(|s| s.memory_gb)
        .map(|gb| format!("{gb} GB"));
    let reading = sample.and_then(|s| match (&l.app.remote.monitor, &s.activity) {
        (Monitor::Showing { .. }, Activity::Live(Some(p))) => Some(("Now", p)),
        (_, Activity::Live(Some(p)) | Activity::LastSample(Some(p))) => Some(("Last", p)),
        _ => None,
    });
    let right = reading.map_or_else(
        || state.to_owned(),
        |(when, p)| format!("{when} {:.0}%", p.cpu_percent),
    );
    let mut help = format!("{} · {state}", checkout.title());
    if let Some(capacity) = &capacity {
        help.push_str(&format!(" · {capacity} RAM"));
    }
    if let Some((when, p)) = reading {
        help.push_str(&format!("\n{when}: {} · {:.0}% CPU", p.name, p.cpu_percent));
        if let Some(mb) = p.memory_mb {
            help.push_str(&format!(" · {mb:.0} MB RAM"));
        }
    }
    let target = id.to_owned();
    remote_button(
        machine_row(
            &ui::SERVER,
            checkout.title(),
            capacity.as_deref().filter(|_| !compact),
            None,
            &right,
            k,
        ),
        format!("overview-boat-{id}"),
        format!("Open VM {}", checkout.title()),
        help,
        k,
        move |s: &mut Workspace| crate::remote::select(s, &target),
    )
}

fn host_row(glyph: &'static rune::Icon, host: &HostHistory, width: f32, k: &Kit) -> (El, String) {
    let mem = format!("{:.0}/{:.0} GB", host.used_gb, host.total_gb);
    let cpu = format!("{:.0}%", host.cpu_percent);
    let row = machine_row(
        glyph,
        &host.name,
        (width >= 240.).then_some(mem.as_str()),
        (width >= 300.).then(|| ui::cpu_history(host, k)),
        &cpu,
        k,
    );
    (row, format!("{mem} RAM · {cpu} CPU"))
}

fn ssh_row(l: &Live, id: &str, machine: &SshMachine, width: f32, k: &Kit) -> El {
    let address = machine.display_address();
    let identity = format!("{} · SSH · {address}", machine.name);
    let (row, help) = match ssh_stats::reading(l, id) {
        Some(Reading::Live(host)) => {
            let (row, usage) = host_row(&ui::SERVER, host, width, k);
            (row, format!("{identity}\n{usage}"))
        }
        reading => {
            let (status, help) = match reading {
                Some(Reading::Failed(error)) => ("Unavailable", format!("{identity}\n{error}")),
                Some(Reading::Sampling) => ("Sampling…", identity),
                _ => ("SSH", identity),
            };
            (
                machine_row(
                    &ui::SERVER,
                    &machine.name,
                    (width >= 300.).then_some(address.as_str()),
                    None,
                    status,
                    k,
                ),
                help,
            )
        }
    };
    let owner = id.to_owned();
    remote_button(
        row,
        format!("overview-ssh-{id}"),
        format!("Open SSH machine {}", machine.name),
        help,
        k,
        move |s: &mut Workspace| crate::remote::open_ssh_stats(s, &owner),
    )
}

fn remote_button(
    row: El,
    key: String,
    label: String,
    help: String,
    k: &Kit,
    press: impl Fn(&mut Workspace) + 'static,
) -> El {
    ui::inline_action(row.radius(6.0).py(2.0), k)
        .key(key)
        .label(label)
        .description(&help)
        .help(help)
        .on_press(press)
}

fn machine_row(
    glyph: &'static rune::Icon,
    name: &str,
    detail: Option<&str>,
    history: Option<El>,
    right: &str,
    k: &Kit,
) -> El {
    row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            icon(glyph, 13.0)
                .color(k.c.icon_muted)
                .group_color(k.c.icon_base)
                .a11y_hidden(),
        )
        .child(
            text(name)
                .font(k.ty.ui)
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .children(detail.map(|value| {
            text(value)
                .font(k.ty.small)
                .color(k.c.text_muted)
                .max_w(120.0)
                .min_w(0.0)
                .truncate()
        }))
        .children(history)
        .child(
            row()
                .min_w(30.0)
                .justify_end()
                .child(text(right).font(k.ty.small_medium).color(k.c.text_muted)),
        )
}

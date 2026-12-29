//! Shared personal-host detail for Settings and the checkout picker.
mod controls;

use super::{active, active_mut, checkout, in_picker};
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    remote::{machine_identity, ssh_stats},
    settings, ui,
};
use caelum_core::remote::SshMachine;
use rune::{El, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit};

pub(super) fn folder_row(label: El, focused: bool, k: &Kit) -> El {
    k.interactive(
        row()
            .w_full()
            .px(8.)
            .center_y()
            .radius(k.radius.md)
            .fill(if focused {
                k.c.hover
            } else {
                rune::Color::TRANSPARENT
            })
            .child(icon(&ui::FOLDER, 14.).color(k.c.icon_muted).a11y_hidden())
            .child(
                label
                    .color(k.c.text_base)
                    .min_w(0.)
                    .grow(1.)
                    .truncate_middle(),
            ),
    )
    .role("button")
    .focusable(true)
    .focus_ring(1.5, -1.5, k.c.border_focus)
}

fn header(l: &Live, k: &Kit, id: &str, machine: &SshMachine) -> El {
    let picker = in_picker(l);
    let stats = active(l).show_stats;
    let identity = machine_identity(
        &machine.name,
        &machine.display_address(),
        if picker {
            crate::theme::page_title()
        } else {
            crate::theme::section_title()
        },
        k,
    );
    let header = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .children((!picker).then(|| {
            crate::quiet_button(&ui::BACK, "All SSH machines")
                .on_press(super::back)
                .build(k)
                .key("ssh-back")
        }))
        .child(identity)
        .child(
            ui::Button::new("Machine stats")
                .variant(ButtonVariant::GhostMuted)
                .on_press(|s: &mut Workspace| {
                    let state = active_mut(live_mut(s));
                    state.show_stats = !state.show_stats;
                })
                .build(k)
                .gap(4.)
                .px(8.)
                .child(ui::disclosure(stats, k))
                .expanded(stats)
                .key("ssh-show-stats"),
        );
    if picker {
        return header;
    }
    let edit = id.to_owned();
    let forget = id.to_owned();
    header
        .child(
            ui::Button::new("Edit")
                .variant(ButtonVariant::Neutral)
                .on_press(move |s: &mut Workspace| super::start_edit(s, &edit))
                .build(k)
                .key("ssh-edit-machine"),
        )
        .child(
            ui::Button::new("Forget…")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |s: &mut Workspace| super::start_forget(s, &forget))
                .build(k)
                .key("ssh-forget-machine"),
        )
}

pub(super) fn folders(s: &Workspace, k: &Kit, id: &str) -> El {
    let l = live(s);
    let Some(machine) = l.app.remote.saved.ssh_machines.get(id) else {
        return ui::caption("Saved SSH machine removed.", k);
    };
    let p = active(l);
    let picker = in_picker(l);
    let view = col()
        .w_full()
        .gap(if picker { 16.0 } else { 10.0 })
        .child(header(l, k, id, machine))
        .children(p.show_stats.then(|| ssh_stats::details(l, id, k)));
    let harness = controls::harness(&l.app, p, id, k);
    let path = controls::path(p, id, k);
    let view = if picker {
        view.child(ui::divider(k)).child(harness).child(path)
    } else {
        view.child(settings::group("Checkout", [harness, path.py(10.)], k))
    };
    let view = view
        .children(p.browser(id).map(|browser| browser.view(k)))
        .children(p.create.error.as_ref().map(|error| {
            ui::notice("Couldn’t create the SSH checkout", error, k)
                .role("alert")
                .key("ssh-create-error")
        }))
        .children(
            p.error
                .as_ref()
                .map(|error| ui::notice("Couldn’t open the SSH checkout", error, k).role("alert")),
        );
    let Some(rows) = checkout::saved(l, id, p.provider, k) else {
        return view;
    };
    if picker {
        view.child(ui::divider(k))
            .child(
                text("Saved checkouts")
                    .font(crate::theme::row_title(k))
                    .color(k.c.text_base),
            )
            .child(rows)
    } else {
        view.child(settings::group("Saved checkouts", [rows], k))
    }
}

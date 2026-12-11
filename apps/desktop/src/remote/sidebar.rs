use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::remote::Job;
use rune::{El, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit};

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

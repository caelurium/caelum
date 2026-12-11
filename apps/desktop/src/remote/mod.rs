mod changes;
mod checkout;
mod conversation;
mod create;
mod handoff;
mod inspection;
mod launcher;
pub(crate) mod native;
mod personal;
mod picker;
mod scene;
mod setup;
mod sidebar;
mod stats;
mod status;
mod threads;
mod transcript;

pub(crate) use changes::{inspector, open as open_changes, select as select_changes};
pub(crate) use checkout::enter_new;
pub(crate) use checkout::launch_source_for;
pub(crate) use checkout::open_session_row;
pub(crate) use checkout::{screen, select, sync};
pub(crate) use conversation::focus;
pub(crate) use conversation::{draft_editor, draft_editor_mut, send as send_draft};
pub(crate) use create::button as create_button;
pub(crate) use create::open as open_create;
pub(crate) use handoff::begin_home;
pub(crate) use handoff::open as handoff;
pub(crate) use inspection::Inspection;
pub(crate) use inspection::clear as close_inspection;
pub(crate) use inspection::inspect_remote as inspect_machine;
pub(crate) use inspection::machine;
pub(crate) use launcher::{group as launcher_group, ssh_group as launcher_ssh_group};
pub(crate) use personal::open_machine as open_ssh_machine;
pub(crate) use personal::open_machine_for as open_ssh_machine_for;
pub(crate) use picker::{open, picker};
pub(crate) use scene::scene;
pub(crate) use sidebar::{finish_removals, removal, request_removal};
pub(crate) use threads::new_boat_conversation;
pub(crate) use threads::start as new_session;
pub(crate) use threads::start_displayed as new_thread;

use crate::{
    Workspace,
    live::{live, live_mut},
    settings::heading,
    ui,
};
use caelum_core::remote::Connection;
use rune::{El, TextEdit, col, row};
use rune_kit::Kit;

#[derive(Default)]
pub(crate) struct State {
    open_when_ready: Option<(String, checkout::Open)>,
    key: TextEdit,
    form: picker::Form,
    pub(crate) setup: Setup,
    personal: personal::State,
    ssh_picker: Box<personal::State>,
    folders: create::Folders,
    restored: bool,
    editors: std::collections::HashMap<String, conversation::Editors>,
    mounted: Option<(String, setup::Dock)>,
    review: changes::Panel,
    checked_deadlines: std::collections::HashSet<(caelum_core::remote::MachineId, i64)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Setup {
    Create,
    #[default]
    Pick,
    Choose,
    Ssh,
    Handoff,
}

impl Setup {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Create => "Create VM",
            Self::Pick | Self::Choose => "Open on remote machine",
            Self::Ssh => "Open SSH checkout",
            Self::Handoff => "Continue on VM",
        }
    }

    fn open(self, l: &mut crate::live::Live) {
        l.remote.setup = self;
        crate::panels::open_page(l, crate::panels::Screen::VmSetup);
    }
}

pub(crate) fn close_setup(l: &mut crate::live::Live) {
    l.app.dismiss_vm_handoff();
    l.app.remote.picker = None;
}

pub(crate) fn setup_page(s: &Workspace, k: &Kit) -> El {
    let body = match live(s).remote.setup {
        Setup::Create => create::view(s, k),
        Setup::Pick => picker(s, k),
        Setup::Choose => picker::choose_view(s, k),
        Setup::Ssh => personal::folder_picker(s, k),
        Setup::Handoff => handoff::view(s, k),
    };
    col()
        .w_full()
        .h_full()
        .min_w(0.)
        .min_h(0.)
        .child(body.max_w(680.).self_center())
}

fn machine_dot_color(state: &str, k: &Kit) -> rune::Color {
    match state {
        "running" | "ready" | "active" | "idle" => k.c.success.icon,
        "creating" | "starting" | "cloning" | "resuming" | "stopping" => k.c.warning.icon,
        _ => k.c.icon_muted,
    }
}

fn loading(label: &str, k: &Kit) -> El {
    col()
        .w_full()
        .padding(12.0)
        .child(ui::busy_text(label, k.ty.ui, k).role("status"))
}

pub(crate) fn pinned_for_project(s: &Workspace, k: &Kit, project: &str) -> Option<El> {
    let id = caelum_core::remote::native::checkout_id(project)?;
    stats::pinned(s, k, id, live(s).app.remote.saved.checkouts.get(id)?)
}

pub(crate) fn settings(s: &Workspace, k: &Kit) -> El {
    let mut view = col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.0)
                .child(heading("Remote machines", "", k).grow(1.0).min_w(0.0))
                .children(
                    (!live(s).panels.has_route(crate::panels::Screen::VmSetup))
                        .then(|| create_button(k).key("settings-create-vm")),
                ),
        )
        .child(personal::settings(s, k))
        .child(ui::divider(k))
        .child(connection(s, k));
    if let Some(list) = &live(s).app.remote.inventory {
        let mut machines = col().w_full().gap(0.0);
        if list.machines.is_empty() {
            machines = machines.child(
                row()
                    .w_full()
                    .py(10.0)
                    .child(ui::caption("No machines yet", k)),
            );
        } else {
            for (index, machine) in list.machines.iter().enumerate() {
                if index > 0 {
                    machines = machines.child(ui::divider(k));
                }
                machines = machines.child(
                    row()
                        .w_full()
                        .min_h(44.0)
                        .py(8.0)
                        .gap(10.0)
                        .center_y()
                        .child(
                            rune::el()
                                .size(6.0, 6.0)
                                .radius(3.0)
                                .fill(machine_dot_color(&machine.state, k)),
                        )
                        .child(
                            col()
                                .min_w(0.0)
                                .grow(1.0)
                                .gap(1.0)
                                .child(
                                    rune::text(&machine.name)
                                        .font(k.ty.ui_medium)
                                        .color(k.c.text_base)
                                        .truncate(),
                                )
                                .child(ui::caption(&machine.key.id, k).truncate()),
                        )
                        .child(
                            row()
                                .px(8.0)
                                .py(3.0)
                                .radius(5.0)
                                .fill(ui::tonal_fill(k))
                                .child(ui::caption(&machine.state, k)),
                        ),
                );
            }
        }
        view = view
            .child(ui::divider(k))
            .child(
                rune::text("Connected machines")
                    .font(k.ty.small_medium)
                    .color(k.c.text_muted),
            )
            .child(machines);
    }
    view
}

fn connection(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let remote = &l.app.remote;
    let busy = matches!(remote.connection, Connection::Loading(_));
    let mut view = col().w_full().gap(8.0);
    let connected = remote.inventory.is_some();
    let status_pill = connected.then(|| {
        row()
            .center_y()
            .gap(5.0)
            .px(8.0)
            .py(3.0)
            .radius(5.0)
            .fill(k.c.success.bg)
            .child(rune::el().size(6.0, 6.0).radius(3.0).fill(k.c.success.icon))
            .child(
                rune::text("Connected")
                    .font(k.ty.small)
                    .color(k.c.success.fg),
            )
    });
    let mut card = col().w_full().gap(10.0).child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(rune::text("Boat").font(k.ty.ui_medium).color(k.c.text_base))
            .children(status_pill)
            .child(rune::el().grow(1.0))
            .child(
                crate::quiet_button(&ui::REFRESH, "Refresh Boat machines")
                    .disabled(busy)
                    .on_press(|s: &mut Workspace| {
                        let l = live_mut(s);
                        l.app.list_machines();
                        l.schedule();
                    })
                    .build(k)
                    .key("refresh-boat-machines"),
            )
            .children(connected.then(|| {
                ui::Button::new("Disconnect")
                    .variant(rune_kit::ButtonVariant::GhostMuted)
                    .disabled(busy)
                    .on_press(|s: &mut Workspace| {
                        let l = live_mut(s);
                        l.app.disconnect_boat();
                        l.schedule();
                    })
                    .build(k)
            })),
    );
    card = card.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                ui::field(
                    &l.remote.key,
                    "Boat API key",
                    if connected {
                        "Replace Boat API key…"
                    } else {
                        "Boat API key"
                    },
                    k,
                )
                .secure()
                .grow(1.0)
                .min_w(0.0)
                .key("boat-api-key")
                .on_edit(|s: &mut Workspace| &mut live_mut(s).remote.key),
            )
            .child(
                ui::Button::new(if connected {
                    "Update key"
                } else {
                    "Connect Boat"
                })
                .variant(if connected {
                    rune_kit::ButtonVariant::Neutral
                } else {
                    rune_kit::ButtonVariant::Contrast
                })
                .disabled(busy || l.remote.key.text.trim().is_empty())
                .on_press(|s: &mut Workspace| {
                    let l = live_mut(s);
                    let mut editor = std::mem::take(&mut l.remote.key);
                    l.app.connect_boat(std::mem::take(&mut editor.text));
                    l.schedule();
                })
                .build(k)
                .key("connect-boat"),
            ),
    );
    view = view.child(card);
    if busy {
        view = view.child(loading("Connecting to Boat…", k));
    }
    if let Connection::Failed(error) = &remote.connection {
        view = view.child(ui::notice("Couldn’t connect to Boat", error, k).role("alert"));
    }
    view
}

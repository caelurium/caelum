mod changes;
mod checkout;
mod conversation;
mod create;
mod handoff;
mod inspection;
mod launcher;
pub(crate) mod native;
mod picker;
mod scene;
mod setup;
mod sidebar;
mod stats;
mod status;
mod threads;
mod transcript;

pub(crate) use changes::{inspector, open as open_changes};
pub(crate) use checkout::enter_new;
pub(crate) use checkout::launch_source_for;
pub(crate) use checkout::open_session_row;
pub(crate) use checkout::{screen, select, sync};
pub(crate) use conversation::focus;
pub(crate) use conversation::{draft_editor, draft_editor_mut, send as send_draft};
pub(crate) use create::button as create_button;
pub(crate) use create::open as open_create;
pub(crate) use handoff::open as handoff;
pub(crate) use inspection::Inspection;
pub(crate) use inspection::clear as close_inspection;
pub(crate) use inspection::inspect_remote as inspect_machine;
pub(crate) use inspection::machine;
pub(crate) use launcher::group as launcher_group;
pub(crate) use picker::{open, picker};
pub(crate) use scene::scene;
pub(crate) use sidebar::{finish_removals, removal, request_removal, section as sidebar};
pub(crate) use threads::new_boat_conversation;
pub(crate) use threads::start as new_session;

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
    folders: create::Folders,
    restored: bool,
    editors: std::collections::HashMap<String, conversation::Editors>,
    mounted: Option<(String, setup::Dock)>,
    review: changes::Panel,
    checked_deadlines: std::collections::HashSet<(caelum_core::remote::MachineId, i64)>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Setup {
    Create,
    #[default]
    Pick,
    Handoff,
}

impl Setup {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Create => "Create VM",
            Self::Pick => "Open on remote machine",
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
        Setup::Handoff => handoff::view(s, k),
    };
    col()
        .w_full()
        .h_full()
        .min_w(0.)
        .min_h(0.)
        .child(body.max_w(680.))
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
                .child(
                    heading("Remote machines", "Create and manage your Boat VMs.", k)
                        .grow(1.0)
                        .min_w(0.0),
                )
                .children(
                    (!live(s).panels.has_route(crate::panels::Screen::VmSetup))
                        .then(|| create_button(k).key("settings-create-vm")),
                ),
        )
        .child(connection(s, k));
    if let Some(list) = &live(s).app.remote.inventory {
        let mut machines = col().w_full().gap(6.0);
        if list.machines.is_empty() {
            machines = machines.child(
                row()
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .radius(8.0)
                    .fill(k.c.layer_01)
                    .border(1.0, k.c.border_base)
                    .child(ui::caption("Connected · No machines yet", k)),
            );
        } else {
            for machine in &list.machines {
                machines = machines.child(
                    row()
                        .w_full()
                        .min_h(40.0)
                        .px(12.0)
                        .py(8.0)
                        .gap(10.0)
                        .center_y()
                        .radius(8.0)
                        .fill(k.c.layer_01)
                        .border(1.0, k.c.border_base)
                        .child(
                            rune::el()
                                .size(6.0, 6.0)
                                .radius(3.0)
                                .fill(machine_dot_color(&machine.state, k)),
                        )
                        .child(
                            rune::text(&machine.name)
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base)
                                .truncate()
                                .min_w(0.0)
                                .grow(1.0),
                        )
                        .child(
                            row()
                                .px(8.0)
                                .py(2.0)
                                .radius(4.0)
                                .fill(k.c.layer_02)
                                .child(ui::caption(&machine.state, k)),
                        ),
                );
            }
        }
        view = view
            .child(ui::divider(k))
            .child(ui::caption("Connected machines", k))
            .child(machines);
    }
    view
}

fn connection(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let remote = &l.app.remote;
    let busy = matches!(remote.connection, Connection::Loading(_));
    let mut view = col()
        .w_full()
        .gap(8.0)
        .child(
            ui::field(&l.remote.key, "Boat API key", "Boat API key", k)
                .secure()
                .key("boat-api-key")
                .on_edit(|s: &mut Workspace| &mut live_mut(s).remote.key),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    ui::Button::new("Connect Boat")
                        .disabled(busy || l.remote.key.text.trim().is_empty())
                        .on_press(|s: &mut Workspace| {
                            let l = live_mut(s);
                            let mut editor = std::mem::take(&mut l.remote.key);
                            l.app.connect_boat(std::mem::take(&mut editor.text));
                            l.schedule();
                        })
                        .build(k)
                        .key("connect-boat"),
                )
                .child(
                    ui::Button::new("Refresh")
                        .icon(&ui::REFRESH)
                        .disabled(busy)
                        .on_press(|s: &mut Workspace| {
                            let l = live_mut(s);
                            l.app.list_machines();
                            l.schedule();
                        })
                        .build(k),
                )
                .child(rune::el().grow(1.0))
                .children(remote.inventory.as_ref().map(|_| {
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
    if busy {
        view = view.child(loading("Connecting to Boat…", k));
    }
    if let Connection::Failed(error) = &remote.connection {
        view = view.child(ui::notice("Couldn’t connect to Boat", error, k).role("alert"));
    }
    view
}

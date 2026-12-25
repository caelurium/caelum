mod changes;
mod checkout;
mod conversation;
mod create;
mod handoff;
mod inspection;
mod launcher;
pub(crate) mod login;
pub(crate) mod native;
mod personal;
mod picker;
mod scene;
mod setup;
mod sidebar;
pub(crate) mod ssh_stats;
mod stats;
mod status;
mod threads;
mod transcript;
pub(crate) use transcript::{line_key, thread_rows};

pub(crate) use changes::{inspector, open as open_changes, select as select_changes};
pub(crate) use checkout::enter_new;
pub(crate) use checkout::launch_source_for;
pub(crate) use checkout::open_session_row;
pub(crate) use checkout::{select, sync};
pub(crate) use conversation::draft_error;
pub(crate) use conversation::{
    browse_button, changed as draft_changed, has_draft, setup_dock, turn_context,
};
pub(crate) use create::button as create_button;
pub(crate) use create::open as open_create;
pub(crate) use handoff::begin_home;
pub(crate) use handoff::open as handoff;
pub(crate) use inspection::Inspection;
pub(crate) use inspection::clear as close_inspection;
pub(crate) use inspection::inspect_remote as inspect_machine;
pub(crate) use inspection::machine;
pub(crate) use launcher::{group as launcher_group, ssh_group as launcher_ssh_group};
pub(crate) use personal::dismiss_ssh_browser;
pub(crate) use personal::matching_ssh_machines;
pub(crate) use personal::open_machine as open_ssh_machine;
pub(crate) use personal::open_stats as open_ssh_stats;
pub(crate) use personal::show_machine_list;
pub(crate) use personal::show_match as show_ssh_match;
pub(crate) use personal::ssh_machines;
pub(crate) use personal::switching as ssh_target;
pub(crate) use picker::{open, picker};
pub(crate) use scene::scene;
pub(crate) use sidebar::{finish_removals, removal, request_removal};
pub(crate) use status::thread_activity;
pub(crate) use threads::new_boat_conversation;
pub(crate) use threads::start as new_session;
pub(crate) use threads::start_displayed as new_thread;

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    settings::{group_heading, group_rows, heading},
    ui,
};
use caelum_core::remote::Connection;
use rune::{El, TextEdit, col, row};
use rune_kit::Kit;

#[derive(Default)]
pub(crate) struct State {
    open_when_ready: Option<(String, checkout::Open)>,
    key: TextEdit,
    pub(crate) changing_boat: bool,
    browser_sign_in: bool,
    form: picker::Form,
    pub(crate) setup: Setup,
    personal: personal::State,
    ssh_picker: Box<personal::State>,
    pub(crate) ssh_switch: Option<ssh_target::Pending>,
    ssh_stats: std::collections::HashMap<String, ssh_stats::Watch>,
    folders: create::Folders,
    restored: bool,
    editors: std::collections::HashMap<String, conversation::Editors>,
    mounted: Option<(String, setup::Dock)>,
    review: changes::Panel,
    checked_deadlines: std::collections::HashSet<(caelum_core::remote::MachineId, i64)>,
    pub(crate) login: login::State,
}

impl State {
    pub(crate) fn reading(&self, owner: &str) -> Option<rune::ScrollPos> {
        self.editors
            .get(owner)
            .map(|editor| editor.reading.current())
    }

    pub(crate) fn reading_place(&self, owner: &str) -> Option<&crate::live::Place> {
        self.mounted.as_ref().filter(|(key, _)| key == owner)?;
        Some(&self.editors.get(owner)?.reading)
    }

    pub(crate) fn reading_place_mut(&mut self, owner: &str) -> Option<&mut crate::live::Place> {
        Some(&mut self.editors.get_mut(owner)?.reading)
    }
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
        .pt(
            if live(s).window_width.get() >= crate::split::COMPACT_WIDTH {
                24.
            } else {
                8.
            },
        )
        .child(body.max_w(680.).self_center())
}

fn machine_dot_color(state: &str, k: &Kit) -> rune::Color {
    match state {
        "running" | "ready" | "active" | "idle" => k.c.success.icon,
        "creating" | "starting" | "cloning" | "resuming" | "stopping" => k.c.warning.icon,
        "failed" | "error" => k.c.danger.icon,
        _ => k.c.icon_muted,
    }
}

pub(crate) fn shared_ssh_name(l: &Live, id: &str, name: &str) -> bool {
    l.app
        .remote
        .saved
        .ssh_machines
        .iter()
        .any(|(other, machine)| other != id && machine.name.eq_ignore_ascii_case(name))
}

fn machine_identity(name: &str, address: &str, title: rune::TextStyle, k: &Kit) -> El {
    col()
        .min_w(0.0)
        .grow(1.0)
        .gap(2.0)
        .child(
            rune::text(name)
                .font(title)
                .color(k.c.text_base)
                .truncate()
                .help_when_truncated(name),
        )
        .children((!address.is_empty() && address != name).then(|| {
            ui::metadata(address, k)
                .truncate_middle()
                .help_when_truncated(address)
        }))
}

fn machine_status(state: &str, k: &Kit) -> El {
    status(state, machine_dot_color(state, k), k)
}

fn status(state: &str, color: rune::Color, k: &Kit) -> El {
    row()
        .role("status")
        .label(state)
        .center_y()
        .gap(6.0)
        .child(
            rune::el()
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(color)
                .a11y_hidden(),
        )
        .child(ui::caption(state, k))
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
    let view = col()
        .w_full()
        .gap(16.0)
        .child(heading(crate::settings::Page::Remote, k));
    if let Some(machine) = personal::machine_settings(s, k) {
        return view.child(machine);
    }
    view.child(personal::list(s, k)).child(boat(s, k, true))
}

fn boat_machines(l: &Live, k: &Kit) -> Option<El> {
    let list = l.app.remote.inventory.as_ref()?;
    let mut machines = col().w_full().role("list").label("Boat machines");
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
                    .min_h(56.0)
                    .py(10.0)
                    .gap(10.0)
                    .center_y()
                    .child(machine_identity(
                        &machine.name,
                        &machine.key.id,
                        crate::theme::row_title(k),
                        k,
                    ))
                    .child(machine_status(&machine.state, k)),
            );
        }
    }
    Some(machines)
}

fn connect(s: &mut Workspace) {
    let l = live_mut(s);
    if matches!(l.app.remote.connection, Connection::Loading(_)) {
        return;
    }
    let mut key = std::mem::take(&mut l.remote.key);
    l.remote.browser_sign_in = key.text.trim().is_empty();
    l.remote.changing_boat = false;
    l.app.connect_boat(std::mem::take(&mut key.text));
    l.schedule();
}

fn connection(s: &Workspace, k: &Kit) -> El {
    boat(s, k, false)
}

fn boat(s: &Workspace, k: &Kit, settings: bool) -> El {
    let l = live(s);
    let remote = &l.app.remote;
    let busy = matches!(remote.connection, Connection::Loading(_));
    let connected = remote.inventory.is_some();
    let failed = matches!(remote.connection, Connection::Failed(_));
    let editing = l.remote.changing_boat;
    let mut view = col().w_full().gap(10.0).child(
        row()
            .w_full()
            .flex_wrap()
            .justify_between()
            .gap(8.0)
            .center_y()
            .child(
                row()
                    .center_y()
                    .flex_wrap()
                    .gap(8.0)
                    .child(if settings {
                        group_heading("Boat", k)
                    } else {
                        rune::text("Boat")
                            .font(crate::theme::section_title())
                            .color(k.c.text_base)
                    })
                    .children(
                        remote
                            .inventory
                            .as_ref()
                            .filter(|_| !failed)
                            .map(|inventory| {
                                let label = inventory.account_label.as_ref().map_or_else(
                                    || "Connected".to_owned(),
                                    |name| format!("Connected as {name}"),
                                );
                                status(&label, k.c.success.icon, k)
                                    .max_w(240.)
                                    .key("boat-connected")
                            }),
                    ),
            )
            .child(
                row()
                    .center_y()
                    .flex_wrap()
                    .gap(6.0)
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
                        ui::Button::new(if editing { "Cancel" } else { "Change…" })
                            .variant(rune_kit::ButtonVariant::GhostMuted)
                            .disabled(busy)
                            .on_press(|s: &mut Workspace| {
                                let remote = &mut live_mut(s).remote;
                                remote.changing_boat = !remote.changing_boat;
                                remote.key = TextEdit::default();
                            })
                            .build(k)
                            .key("change-boat")
                    }))
                    .children(connected.then(|| {
                        ui::Button::new("Disconnect")
                            .variant(rune_kit::ButtonVariant::GhostMuted)
                            .disabled(busy)
                            .on_press(|s: &mut Workspace| {
                                let l = live_mut(s);
                                l.remote.changing_boat = false;
                                l.remote.key = TextEdit::default();
                                l.app.disconnect_boat();
                                l.schedule();
                            })
                            .build(k)
                    }))
                    .children(
                        (!l.panels.has_route(crate::panels::Screen::VmSetup))
                            .then(|| create_button(k).key("settings-create-vm")),
                    ),
            ),
    );
    let sign_in = ((!connected || editing) && !l.remote.browser_sign_in).then(|| {
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                ui::field(&l.remote.key, "Boat API key", "Boat API key (optional)", k)
                    .secure()
                    .grow(1.0)
                    .min_w(0.0)
                    .key("boat-api-key")
                    .on_input_key(|s: &mut Workspace, ev, _| {
                        if ev.key != rune::Key::Enter {
                            return false;
                        }
                        connect(s);
                        true
                    })
                    .on_edit(|s: &mut Workspace| &mut live_mut(s).remote.key),
            )
            .child(
                ui::Button::new(if l.remote.key.text.trim().is_empty() {
                    "Sign in with Boat"
                } else if connected {
                    "Update key"
                } else {
                    "Connect Boat"
                })
                .variant(if connected {
                    rune_kit::ButtonVariant::Neutral
                } else {
                    rune_kit::ButtonVariant::Contrast
                })
                .disabled(busy)
                .on_press(connect)
                .build(k)
                .key("connect-boat"),
            )
    });
    if settings && (sign_in.is_some() || connected) {
        let rows = sign_in
            .into_iter()
            .map(|row| row.py(10.))
            .chain(boat_machines(l, k));
        view = view.child(group_rows(rows, k));
    } else {
        view = view.children(sign_in);
    }
    if busy {
        view = view.child(loading(
            if l.remote.browser_sign_in {
                "Finish signing in to Boat in your browser…"
            } else {
                "Connecting to Boat…"
            },
            k,
        ));
    }
    if let Connection::Failed(error) = &remote.connection {
        view = view.child(ui::notice("Couldn’t connect to Boat", error, k).role("alert"));
    }
    view
}

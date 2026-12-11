//! Personal SSH destinations. Caelum stores only the endpoint, checkout path
//! and the local session links; authentication stays with OpenSSH.
use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    settings::Page,
    ui,
};
use caelum_core::{
    application::Provider,
    remote::{SshMachine, native::SessionIntent},
};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};

mod browse;
mod scene;

pub(crate) use scene::scene;

#[derive(Default)]
pub(crate) struct State {
    view: View,
    error: Option<String>,
    path: TextEdit,
    provider: Provider,
    browse: browse::State,
}

#[derive(Default)]
enum View {
    #[default]
    List,
    Detail(String),
    Form(Box<Form>),
    Forget(String),
}

#[derive(Default)]
struct Form {
    id: Option<String>,
    name: TextEdit,
    destination: TextEdit,
    port: TextEdit,
}

impl View {
    fn machine_id(&self) -> Option<&str> {
        match self {
            Self::Detail(id) | Self::Forget(id) => Some(id),
            Self::Form(form) => form.id.as_deref(),
            Self::List => None,
        }
    }

    fn form(machine: Option<(&str, &SshMachine)>) -> Self {
        let mut form = Box::<Form>::default();
        if let Some((id, machine)) = machine {
            form.id = Some(id.to_owned());
            form.name.replace_text(&machine.name);
            form.destination.replace_text(&machine.destination);
            form.port.replace_text(
                machine
                    .port
                    .map(|port| port.to_string())
                    .unwrap_or_default(),
            );
            form.name.focused = true;
        } else {
            form.destination.focused = true;
        }
        Self::Form(form)
    }
}

pub(crate) fn open_machine(s: &mut Workspace, id: &str) {
    if !live(s).app.remote.saved.ssh_machines.contains_key(id) {
        return;
    }
    select(s, id);
    let l = live_mut(s);
    if l.panels.overlay() == Some(Screen::Settings) {
        l.panels.settings_page = Page::Remote;
        l.panels.settings_menu = None;
    } else {
        super::Setup::Ssh.open(l);
    }
    l.panels.focus_route("ssh-checkout-path");
}

pub(super) fn folder_picker(s: &Workspace, k: &Kit) -> El {
    let Some(id) = live(s).remote.personal.view.machine_id() else {
        return col();
    };
    col()
        .w_full()
        .min_h(0.)
        .shrink()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(folders(s, k, id))
        .scroll_bar(k)
}

pub(crate) fn settings(s: &Workspace, k: &Kit) -> El {
    let p = &live(s).remote.personal;
    match &p.view {
        View::Form(draft) => form(s, k, draft),
        View::Forget(id) => forget(s, k, id),
        View::Detail(id) if live(s).app.remote.saved.ssh_machines.contains_key(id) => {
            detail(s, k, id)
        }
        View::Detail(_) | View::List => list(s, k),
    }
}

fn list(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let mut rows = col().w_full().gap(0.0);
    if l.app.remote.saved.ssh_machines.is_empty() {
        rows = rows.child(
            row()
                .w_full()
                .py(10.0)
                .child(ui::caption("No SSH machines yet", k)),
        );
    } else {
        for (index, (id, machine)) in l.app.remote.saved.ssh_machines.iter().enumerate() {
            if index > 0 {
                rows = rows.child(ui::divider(k));
            }
            let owner = id.clone();
            let endpoint = endpoint(machine);
            rows = rows.child(
                k.interactive(
                    row()
                        .w_full()
                        .min_h(44.0)
                        .py(8.0)
                        .gap(10.0)
                        .center_y()
                        .child(icon(&ui::SERVER, 14.0).color(k.c.icon_muted))
                        .child(
                            col()
                                .min_w(0.0)
                                .grow(1.0)
                                .gap(1.0)
                                .child(
                                    text(&machine.name)
                                        .font(k.ty.ui_medium)
                                        .color(k.c.text_base)
                                        .truncate(),
                                )
                                .child(ui::caption(&endpoint, k).truncate().help(&endpoint)),
                        )
                        .child(icon(&glyphs::CARET_RIGHT, 12.0).color(k.c.icon_muted)),
                )
                .role("button")
                .label(format!("Open SSH machine {}", machine.name))
                .description(&endpoint)
                .focusable(true)
                .focus_ring(1.5, 0.0, k.c.border_focus)
                .key(format!("ssh-machine-{id}"))
                .on_press(move |s: &mut Workspace| select(s, &owner)),
            );
        }
    }
    col()
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text("SSH machines")
                        .font(k.ty.small_medium)
                        .color(k.c.text_muted),
                )
                .child(rune::el().grow(1.0))
                .child(
                    ui::Button::new("Add SSH machine…")
                        .icon(&crate::PLUS)
                        .variant(ButtonVariant::Neutral)
                        .on_press(start_add)
                        .build(k)
                        .key("add-ssh-machine"),
                ),
        )
        .child(rows)
        .children(
            l.remote
                .personal
                .error
                .as_ref()
                .map(|error| ui::notice("Couldn’t use this SSH machine", error, k).role("alert")),
        )
}

fn detail(s: &Workspace, k: &Kit, id: &str) -> El {
    let edit_owner = id.to_owned();
    let forget_owner = id.to_owned();
    col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    ui::Button::new("All SSH machines")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(back)
                        .build(k)
                        .key("ssh-back"),
                )
                .child(rune::el().grow(1.0))
                .child(
                    ui::Button::new("Edit")
                        .variant(ButtonVariant::Neutral)
                        .on_press(move |s: &mut Workspace| start_edit(s, &edit_owner))
                        .build(k)
                        .key("ssh-edit-machine"),
                )
                .child(
                    ui::Button::new("Forget…")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(move |s: &mut Workspace| start_forget(s, &forget_owner))
                        .build(k)
                        .key("ssh-forget-machine"),
                ),
        )
        .child(folders(s, k, id))
}

fn folders(s: &Workspace, k: &Kit, id: &str) -> El {
    let l = live(s);
    let Some(machine) = l.app.remote.saved.ssh_machines.get(id) else {
        return ui::caption("Saved SSH machine removed.", k);
    };
    let endpoint = endpoint(machine);
    let owner = id.to_owned();
    let enter_owner = owner.clone();
    let browse_owner = owner.clone();
    let browsing = l.remote.personal.browse.is_open(id);
    let pending = l.remote.personal.browse.pending(id);
    let mut view = col()
        .w_full()
        .gap(10.0)
        .child(
            col()
                .w_full()
                .gap(2.0)
                .child(
                    text(&machine.name)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                )
                .child(ui::caption(&endpoint, k).selectable(true).help(&endpoint)),
        )
        .child(ui::divider(k))
        .child(harness(s, k))
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(ui::caption("Remote Git root", k))
                .child(
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap(8.0)
                        .center_y()
                        .child(
                            ui::field(
                                &l.remote.personal.path,
                                "Remote Git root",
                                "/home/you/project",
                                k,
                            )
                            .grow(1.0)
                            .min_w(160.0)
                            .key("ssh-checkout-path")
                            .help(l.remote.personal.path.text.clone())
                            .on_edit(|s: &mut Workspace| &mut live_mut(s).remote.personal.path)
                            .on_input_change(|s: &mut Workspace, _| browse::path_edited(s))
                            .on_input_key(
                                move |s: &mut Workspace, event, _| {
                                    if event.key == Key::Enter {
                                        open_current(s, &enter_owner);
                                        true
                                    } else {
                                        false
                                    }
                                },
                            ),
                        )
                        .child(
                            ui::Button::new(if browsing { "Close" } else { "Browse…" })
                                .variant(ButtonVariant::Neutral)
                                .on_press(move |s: &mut Workspace| browse::toggle(s, &browse_owner))
                                .build(k)
                                .key("ssh-browse"),
                        )
                        .child(
                            ui::Button::new("Open checkout")
                                .variant(ButtonVariant::Contrast)
                                .disabled(pending || l.remote.personal.path.text.trim().is_empty())
                                .on_press(move |s: &mut Workspace| open_current(s, &owner))
                                .build(k)
                                .key("ssh-open-checkout"),
                        ),
                ),
        )
        .children(browse::view(s, k, id));
    view = view.children(
        l.remote
            .personal
            .error
            .as_ref()
            .map(|error| ui::notice("Couldn’t open the SSH checkout", error, k).role("alert")),
    );
    let checkouts: Vec<_> = l
        .app
        .remote
        .saved
        .checkouts
        .iter()
        .filter(|(_, checkout)| checkout.ssh_machine_id() == Some(id))
        .collect();
    if !checkouts.is_empty() {
        let mut rows = col().w_full().gap(0.0);
        for (index, (checkout_id, checkout)) in checkouts.into_iter().enumerate() {
            if index > 0 {
                rows = rows.child(ui::divider(k));
            }
            let root = checkout
                .root
                .as_deref()
                .unwrap_or(&checkout.source.repository);
            let provider = crate::remote::native::personal_provider(&l.app, checkout_id);
            let owner = checkout_id.clone();
            rows = rows.child(
                k.interactive(
                    row()
                        .w_full()
                        .min_h(40.0)
                        .py(7.0)
                        .gap(10.0)
                        .center_y()
                        .child(icon(&ui::FOLDER, 14.0).color(k.c.icon_muted))
                        .child(
                            col()
                                .min_w(0.0)
                                .grow(1.0)
                                .gap(1.0)
                                .child(
                                    text(root)
                                        .font(k.ty.ui_medium)
                                        .color(k.c.text_base)
                                        .truncate()
                                        .help(root),
                                )
                                .child(ui::caption(provider.name(), k)),
                        )
                        .child(icon(&glyphs::CARET_RIGHT, 12.0).color(k.c.icon_muted)),
                )
                .role("button")
                .label(format!("Open {root} with {}", provider.name()))
                .description(root)
                .focusable(true)
                .focus_ring(1.5, 0.0, k.c.border_focus)
                .key(format!("ssh-checkout-{checkout_id}"))
                .on_press(move |s: &mut Workspace| open_saved(s, &owner)),
            );
        }
        view = view
            .child(ui::divider(k))
            .child(
                text("Saved checkouts")
                    .font(k.ty.small_medium)
                    .color(k.c.text_muted),
            )
            .child(rows);
    }
    view
}

fn form(s: &Workspace, k: &Kit, personal: &Form) -> El {
    let l = live(s);
    let editing = personal.id.is_some();
    col()
        .w_full()
        .gap(10.0)
        .child(
            text(if editing {
                "Edit SSH machine"
            } else {
                "Add SSH machine"
            })
            .font(k.ty.ui_medium)
            .color(k.c.text_base),
        )
        .child(
            col().w_full().gap(4.0).child(ui::caption("Name", k)).child(
                ui::field(&personal.name, "Name", "Defaults to the host", k)
                    .key("ssh-machine-name")
                    .on_edit(|s: &mut Workspace| &mut live_mut(s).remote.personal.form_mut().name)
                    .on_input_key(save_on_enter),
            ),
        )
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(ui::caption("Host or SSH alias", k))
                        .child(
                            ui::field(
                                &personal.destination,
                                "Host or SSH alias",
                                "devbox or user@host",
                                k,
                            )
                            .key("ssh-machine-host")
                            .on_edit(|s: &mut Workspace| {
                                &mut live_mut(s).remote.personal.form_mut().destination
                            })
                            .on_input_key(save_on_enter),
                        ),
                )
                .child(
                    col().w(96.0).gap(4.0).child(ui::caption("Port", k)).child(
                        ui::field(&personal.port, "Port", "22", k)
                            .key("ssh-machine-port")
                            .on_edit(|s: &mut Workspace| {
                                &mut live_mut(s).remote.personal.form_mut().port
                            })
                            .on_input_key(save_on_enter),
                    ),
                ),
        )
        .children(
            l.remote
                .personal
                .error
                .as_ref()
                .map(|error| ui::notice("Couldn’t save the SSH machine", error, k).role("alert")),
        )
        .child(ui::divider(k))
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(6.0)
                .child(
                    ui::Button::new("Cancel")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(cancel)
                        .build(k)
                        .key("ssh-cancel-machine"),
                )
                .child(
                    ui::Button::new("Save machine")
                        .variant(ButtonVariant::Contrast)
                        .on_press(save)
                        .build(k)
                        .key("ssh-save-machine"),
                ),
        )
}

fn forget(s: &Workspace, k: &Kit, id: &str) -> El {
    let l = live(s);
    let Some(machine) = l.app.remote.saved.ssh_machines.get(id) else {
        return list(s, k);
    };
    let owner = id.to_owned();
    col()
        .w_full()
        .gap(12.0)
        .child(
            text(format!("Forget {}?", machine.name))
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        )
        .child(ui::caption(endpoint(machine), k).selectable(true))
        .child(
            ui::caption(
                "Caelum removes the saved endpoint, its checkout paths, and the drafts and session links for those checkouts on this computer. Files, Git history and provider sessions on the host are not touched.",
                k,
            )
            .color(k.c.text_base),
        )
        .children(
            l.remote
                .personal
                .error
                .as_ref()
                .map(|error| ui::notice("Couldn’t forget the SSH machine", error, k).role("alert")),
        )
        .child(ui::divider(k))
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(6.0)
                .child(
                    ui::Button::new("Cancel")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(cancel)
                        .build(k)
                        .key("ssh-cancel-forget"),
                )
                .child(
                    ui::Button::new("Forget machine")
                        .variant(ButtonVariant::Danger)
                        .on_press(move |s: &mut Workspace| forget_machine(s, &owner))
                        .build(k)
                        .key("ssh-confirm-forget"),
                ),
        )
}

fn harness(s: &Workspace, k: &Kit) -> El {
    let selected = live(s).remote.personal.provider;
    let mut track = ui::segmented_track().role("radiogroup").label("Harness");
    for provider in [Provider::Codex, Provider::OpenCode] {
        track = track.child(
            ui::segment(provider.name(), selected == provider, k)
                .role("radio")
                .checked(selected == provider)
                .key(format!("ssh-harness-{}", provider.as_str()))
                .on_press(move |s: &mut Workspace| live_mut(s).remote.personal.provider = provider),
        );
    }
    row()
        .w_full()
        .flex_wrap()
        .gap(6.0)
        .center_y()
        .child(ui::caption("Harness", k))
        .child(track)
}

fn endpoint(machine: &SshMachine) -> String {
    machine.port.map_or_else(
        || machine.destination.clone(),
        |port| format!("{} · port {port}", machine.destination),
    )
}

fn select(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let p = &mut l.remote.personal;
    if p.view.machine_id() != Some(id) {
        // The picker defaults to Codex for a new path. Saved checkouts remember their own provider.
        p.provider = Provider::Codex;
    }
    p.show(View::Detail(id.to_owned()));
}

fn start_add(s: &mut Workspace) {
    live_mut(s).remote.personal.show(View::form(None));
}

fn start_edit(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let Some(machine) = l.app.remote.saved.ssh_machines.get(id) else {
        return;
    };
    l.remote.personal.show(View::form(Some((id, machine))));
}

fn cancel(s: &mut Workspace) {
    let p = &mut live_mut(s).remote.personal;
    let view = p
        .view
        .machine_id()
        .map_or(View::List, |id| View::Detail(id.to_owned()));
    p.show(view);
}

fn back(s: &mut Workspace) {
    live_mut(s).remote.personal.show(View::List);
}

fn start_forget(s: &mut Workspace, id: &str) {
    live_mut(s)
        .remote
        .personal
        .show(View::Forget(id.to_owned()));
}

fn save_on_enter(s: &mut Workspace, event: &KeyEvent, _: &mut Tx) -> bool {
    if event.key != Key::Enter {
        return false;
    }
    save(s);
    true
}

fn save(s: &mut Workspace) {
    let l = live_mut(s);
    let View::Form(form) = &l.remote.personal.view else {
        return;
    };
    let name = form.name.text.trim();
    let destination = form.destination.text.trim();
    let port = match form.port.text.trim() {
        "" => None,
        value => match value.parse::<u16>() {
            Ok(0) | Err(_) => {
                l.remote.personal.error = Some("Enter a port from 1 to 65535.".into());
                return;
            }
            Ok(port) => Some(port),
        },
    };
    if destination.is_empty() {
        l.remote.personal.error = Some("Enter an SSH host, alias, or IP address.".into());
        return;
    }
    let name = if name.is_empty() { destination } else { name };
    match l
        .app
        .save_ssh_machine(form.id.as_deref(), name, destination, port)
    {
        Ok(id) => {
            l.remote.personal.show(View::Detail(id));
            l.panels.focus_route("ssh-checkout-path");
        }
        Err(error) => l.remote.personal.error = Some(error),
    }
}

fn forget_machine(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let home = l.app.home.generation();
    match l.app.forget_ssh_machine(id) {
        Ok(()) => {
            if l.app.home.generation() != home {
                l.home.editor = TextEdit::new("");
            }
            l.remote.personal.show(View::List);
        }
        Err(error) => l.remote.personal.error = Some(error),
    }
}

fn open_current(s: &mut Workspace, machine_id: &str) {
    let l = live(s);
    if l.remote.personal.browse.pending(machine_id) {
        return;
    }
    let root = l.remote.personal.path.text.trim_start().to_owned();
    let provider = l.remote.personal.provider;
    if root.is_empty() {
        live_mut(s).remote.personal.error =
            Some("Enter the absolute Git checkout directory on the host.".into());
        return;
    }
    open_checkout(s, machine_id, &root, provider, SessionIntent::New);
}

fn open_saved(s: &mut Workspace, checkout_id: &str) {
    let l = live(s);
    let Some(checkout) = l.app.remote.saved.checkouts.get(checkout_id) else {
        return;
    };
    let Some(machine_id) = checkout.ssh_machine_id().map(str::to_owned) else {
        return;
    };
    let root = checkout
        .root
        .as_ref()
        .unwrap_or(&checkout.source.repository)
        .clone();
    let provider = crate::remote::native::personal_provider(&l.app, checkout_id);
    open_checkout(s, &machine_id, &root, provider, SessionIntent::Reopen);
}

fn open_checkout(
    s: &mut Workspace,
    machine_id: &str,
    root: &str,
    provider: Provider,
    intent: SessionIntent,
) {
    let registered = live_mut(s)
        .app
        .register_ssh_checkout(machine_id, root, provider);
    match registered {
        Ok(checkout)
            if live(s).panels.overlay() == Some(Screen::VmSetup)
                && live(s).remote.setup == super::Setup::Ssh
                && live(s).panels.screen == Screen::Home =>
        {
            let l = live_mut(s);
            let lane = super::native::personal_lane(&l.app, &checkout, Some(provider));
            let project = caelum_core::remote::native::project_key(&lane);
            crate::home::select_destination(l, Some(&project));
        }
        Ok(checkout) => {
            if !crate::remote::native::open_ssh_checkout(s, &checkout, provider, intent) {
                live_mut(s).remote.personal.error =
                    Some("The SSH checkout could not be opened.".into());
            } else {
                live_mut(s).remote.personal.error = None;
            }
        }
        Err(error) => live_mut(s).remote.personal.error = Some(error),
    }
}

impl State {
    fn show(&mut self, view: View) {
        self.browse.close();
        if self.view.machine_id() != view.machine_id() {
            self.path.clear();
        }
        self.view = view;
        self.error = None;
    }

    fn form_mut(&mut self) -> &mut Form {
        match &mut self.view {
            View::Form(form) => form,
            _ => unreachable!("SSH machine form is mounted"),
        }
    }
}

pub(super) fn poll(l: &mut crate::live::Live) -> bool {
    browse::poll(l)
}

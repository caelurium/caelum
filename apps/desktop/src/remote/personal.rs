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
use rune::{El, Key, TextEdit, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, glyphs};

mod scene;

pub(crate) use scene::scene;

#[derive(Default)]
pub(crate) struct State {
    form: Option<Form>,
    detail: Option<String>,
    forget: Option<String>,
    error: Option<String>,
    path: TextEdit,
    path_machine: Option<String>,
    provider: Provider,
}

struct Form {
    id: Option<String>,
    name: TextEdit,
    destination: TextEdit,
    port: TextEdit,
}

impl Form {
    fn new(id: Option<String>, machine: Option<&SshMachine>) -> Self {
        let mut form = Self {
            id,
            name: TextEdit::default(),
            destination: TextEdit::default(),
            port: TextEdit::default(),
        };
        if let Some(machine) = machine {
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
        form
    }
}

pub(crate) fn open_machine(s: &mut Workspace, id: &str) {
    if !live(s).app.remote.saved.ssh_machines.contains_key(id) {
        return;
    }
    let already = {
        let l = live_mut(s);
        l.panels.settings_page = Page::Remote;
        l.panels.settings_menu = None;
        l.panels.overlay() == Some(Screen::Settings)
    };
    select(s, id);
    if !already {
        crate::panels::show(s, Screen::Settings);
    }
}

pub(crate) fn settings(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let p = &l.remote.personal;
    if p.form.is_some() {
        return form(s, k);
    }
    if let Some(id) = p
        .forget
        .as_deref()
        .filter(|id| l.app.remote.saved.ssh_machines.contains_key(*id))
    {
        return forget(s, k, id);
    }
    if let Some(id) = p
        .detail
        .as_deref()
        .filter(|id| l.app.remote.saved.ssh_machines.contains_key(*id))
    {
        return detail(s, k, id);
    }
    list(s, k)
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
    let l = live(s);
    let Some(machine) = l.app.remote.saved.ssh_machines.get(id) else {
        return list(s, k);
    };
    let endpoint = endpoint(machine);
    let owner = id.to_owned();
    let enter_owner = owner.clone();
    let edit_owner = owner.clone();
    let forget_owner = owner.clone();
    let mut view = col()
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
                            .min_w(0.0)
                            .key("ssh-checkout-path")
                            .on_edit(|s: &mut Workspace| &mut live_mut(s).remote.personal.path)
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
                            ui::Button::new("Open checkout")
                                .variant(ButtonVariant::Contrast)
                                .disabled(l.remote.personal.path.text.trim().is_empty())
                                .on_press(move |s: &mut Workspace| open_current(s, &owner))
                                .build(k)
                                .key("ssh-open-checkout"),
                        ),
                ),
        );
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

fn form(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(personal) = l.remote.personal.form.as_ref() else {
        return list(s, k);
    };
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
                    .on_edit(|s: &mut Workspace| {
                        &mut live_mut(s)
                            .remote
                            .personal
                            .form
                            .as_mut()
                            .expect("mounted SSH machine form")
                            .name
                    })
                    .on_input_key(|s: &mut Workspace, event, _| {
                        if event.key == Key::Enter {
                            save(s);
                            true
                        } else {
                            false
                        }
                    }),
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
                                &mut live_mut(s)
                                    .remote
                                    .personal
                                    .form
                                    .as_mut()
                                    .expect("mounted SSH machine form")
                                    .destination
                            })
                            .on_input_key(
                                |s: &mut Workspace, event, _| {
                                    if event.key == Key::Enter {
                                        save(s);
                                        true
                                    } else {
                                        false
                                    }
                                },
                            ),
                        ),
                )
                .child(
                    col().w(96.0).gap(4.0).child(ui::caption("Port", k)).child(
                        ui::field(&personal.port, "Port", "22", k)
                            .key("ssh-machine-port")
                            .on_edit(|s: &mut Workspace| {
                                &mut live_mut(s)
                                    .remote
                                    .personal
                                    .form
                                    .as_mut()
                                    .expect("mounted SSH machine form")
                                    .port
                            })
                            .on_input_key(|s: &mut Workspace, event, _| {
                                if event.key == Key::Enter {
                                    save(s);
                                    true
                                } else {
                                    false
                                }
                            }),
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
                        .on_press(cancel_form)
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
                        .on_press(cancel_forget)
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
    let provider = crate::remote::native::personal_provider(&l.app, id);
    let p = &mut l.remote.personal;
    let first = p.path_machine.as_deref() != Some(id);
    if first {
        p.provider = provider;
    }
    p.form = None;
    p.detail = Some(id.to_owned());
    p.forget = None;
    p.error = None;
    p.sync_host(Some(id));
}

fn start_add(s: &mut Workspace) {
    let l = live_mut(s);
    let p = &mut l.remote.personal;
    p.detail = None;
    p.forget = None;
    p.error = None;
    p.sync_host(None);
    p.form = Some(Form::new(None, None));
}

fn start_edit(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let Some(machine) = l.app.remote.saved.ssh_machines.get(id).cloned() else {
        return;
    };
    let p = &mut l.remote.personal;
    p.detail = Some(id.to_owned());
    p.forget = None;
    p.error = None;
    p.form = Some(Form::new(Some(id.to_owned()), Some(&machine)));
}

fn cancel_form(s: &mut Workspace) {
    let l = live_mut(s);
    let p = &mut l.remote.personal;
    let id = p.form.as_ref().and_then(|form| form.id.clone());
    p.form = None;
    p.error = None;
    p.detail = id;
}

fn back(s: &mut Workspace) {
    let l = live_mut(s);
    let p = &mut l.remote.personal;
    p.detail = None;
    p.forget = None;
    p.error = None;
    p.sync_host(None);
}

fn start_forget(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let p = &mut l.remote.personal;
    p.detail = Some(id.to_owned());
    p.form = None;
    p.forget = Some(id.to_owned());
    p.error = None;
}

fn cancel_forget(s: &mut Workspace) {
    let p = &mut live_mut(s).remote.personal;
    p.forget = None;
    p.error = None;
}

fn save(s: &mut Workspace) {
    let l = live_mut(s);
    let Some(form) = l.remote.personal.form.as_ref() else {
        return;
    };
    let id = form.id.clone();
    let mut name = form.name.text.trim().to_owned();
    let destination = form.destination.text.trim().to_owned();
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
    if name.is_empty() {
        name.clone_from(&destination);
    }
    match l
        .app
        .save_ssh_machine(id.as_deref(), &name, &destination, port)
    {
        Ok(id) => {
            let p = &mut l.remote.personal;
            p.form = None;
            p.detail = Some(id.clone());
            p.error = None;
            p.sync_host(Some(&id));
        }
        Err(error) => l.remote.personal.error = Some(error),
    }
}

fn forget_machine(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    match l.app.forget_ssh_machine(id) {
        Ok(()) => {
            let p = &mut l.remote.personal;
            p.detail = None;
            p.forget = None;
            p.error = None;
            p.sync_host(None);
        }
        Err(error) => l.remote.personal.error = Some(error),
    }
}

fn open_current(s: &mut Workspace, machine_id: &str) {
    let l = live(s);
    let root = l.remote.personal.path.text.trim().to_owned();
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
    let root = checkout.root.clone().unwrap_or_default();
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
    fn sync_host(&mut self, id: Option<&str>) {
        if self.path_machine.as_deref() != id {
            self.path_machine = id.map(str::to_owned);
            self.path.clear();
        }
    }
}

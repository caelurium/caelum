//! Personal SSH destinations. Caelum stores only the endpoint, checkout path
//! and the local session links; authentication stays with OpenSSH.
use crate::{
    Workspace,
    composer::chrome::Draft,
    live::{Live, live, live_mut},
    panels::Screen,
    settings::{Page, group, group_heading, group_rows},
    ui,
};
use caelum_core::{
    application::{Provider, Workspace as Application},
    remote::SshMachine,
};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};

mod browse;
mod checkout;
mod create;
mod detail;
mod scene;
mod search;
pub(crate) mod switching;
#[cfg(test)]
mod test_support;

pub(crate) use browse::dismiss as dismiss_ssh_browser;
pub(super) use checkout::{checkout_root, machine_checkouts};
use detail::folders;
pub(crate) use scene::scene;
pub(crate) use search::{matching_ssh_machines, ssh_machines};

#[derive(Default)]
pub(crate) struct State {
    view: View,
    show_stats: bool,
    error: Option<String>,
    path: TextEdit,
    /// Only a deliberate harness choice overrides a checkout's saved provider.
    provider: Option<Provider>,
    browser: Option<browse::Browser>,
    /// The exact local project this host flow may seed a checkout from. It is
    /// captured when the host is opened and never re-derived later.
    source: Option<create::Source>,
    /// A fallback folder choice belongs to the composer that requested it.
    owner: Option<Draft>,
    create: create::State,
}

// Settings can be pushed above a project-bound picker. Its host, path and
// harness must never become the target of the picker revealed by Back.
fn in_picker(l: &Live) -> bool {
    matches!(Surface::current(l), Some(Surface::Setup(_)))
}

fn active(l: &Live) -> &State {
    if in_picker(l) {
        &l.remote.ssh_picker
    } else {
        &l.remote.personal
    }
}

fn active_mut(l: &mut Live) -> &mut State {
    if in_picker(l) {
        &mut l.remote.ssh_picker
    } else {
        &mut l.remote.personal
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Surface {
    Settings(Option<u64>),
    Setup(Option<u64>),
}

impl Surface {
    fn current(l: &Live) -> Option<Self> {
        match l.panels.overlay() {
            Some(Screen::VmSetup) if l.remote.setup == super::Setup::Ssh => {
                Some(Self::Setup(l.panels.route_id()))
            }
            Some(Screen::Settings) if l.panels.settings_page == Page::Remote => {
                Some(Self::Settings(l.panels.route_id()))
            }
            _ => None,
        }
    }
}

/// Directory reads and checkout preparation belong to one route and saved endpoint.
struct Target {
    machine_id: String,
    machine: SshMachine,
    surface: Surface,
}

impl Target {
    fn capture(l: &Live, id: &str) -> Option<Self> {
        if active(l).view.machine_id() != Some(id) {
            return None;
        }
        Some(Self {
            surface: Surface::current(l)?,
            machine: l.app.remote.saved.ssh_machines.get(id)?.clone(),
            machine_id: id.to_owned(),
        })
    }

    fn matches(&self, surface: Option<Surface>, view: &View, app: &Application) -> bool {
        surface == Some(self.surface)
            && view.machine_id() == Some(self.machine_id.as_str())
            && app.remote.saved.ssh_machines.get(&self.machine_id) == Some(&self.machine)
    }
}

pub(super) fn stats_owner(l: &Live) -> Option<&str> {
    if matches!(Surface::current(l)?, Surface::Settings(_))
        && !l.panels.settings_search.text.trim().is_empty()
    {
        return None;
    }
    let state = active(l);
    match &state.view {
        View::Detail(id) if state.show_stats => Some(id),
        _ => None,
    }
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
    let l = live(s);
    let project =
        if l.panels.overlay() == Some(Screen::VmSetup) && l.remote.setup == super::Setup::Choose {
            l.remote.form.project.clone()
        } else {
            None
        };
    open_machine_for(live_mut(s), id, project.as_deref(), None);
}

pub(crate) fn show_match(s: &mut Workspace, id: &str, checkout: Option<&str>) {
    open_machine(s, id);
    let l = live_mut(s);
    if let Some(key) = checkout
        && active(l).view.machine_id() == Some(id)
        && l.app
            .remote
            .saved
            .checkouts
            .get(key)
            .and_then(|c| c.ssh_machine_id())
            == Some(id)
    {
        // Reveal the match without connecting or replacing the typed folder.
        l.panels.reveal_route(format!("ssh-checkout-{key}"));
    }
}

/// Only a project chooser or a project-bound composer supplies a source.
fn open_machine_for(l: &mut Live, id: &str, project: Option<&str>, owner: Option<&Draft>) {
    if !l.app.remote.saved.ssh_machines.contains_key(id) {
        return;
    }
    if l.panels.overlay() == Some(Screen::Settings) {
        l.panels.settings_page = Page::Remote;
        l.panels.settings_menu = None;
        if !matches!(&l.remote.personal.view, View::Detail(current) if current == id) {
            l.remote.personal.select(id);
        }
    } else {
        super::Setup::Ssh.open(l);
        l.remote.ssh_picker.select(id);
        l.remote.ssh_picker.owner = match owner {
            Some(Draft::Session(_)) => owner.cloned(),
            _ if l.panels.screen == Screen::Home => Draft::current(l),
            _ => None,
        };
        l.remote.ssh_picker.source = project
            .filter(|path| caelum_core::remote::native::checkout_id(path).is_none())
            .map(|path| create::Source {
                path: path.to_owned(),
                label: crate::checkouts::checkout_label(&l.app, path),
            });
    }
    l.panels.focus_route("ssh-checkout-path");
}

pub(super) fn folder_picker(s: &Workspace, k: &Kit) -> El {
    let Some(id) = live(s).remote.ssh_picker.view.machine_id() else {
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

pub(crate) fn show_machine_list(l: &mut Live) {
    l.panels.settings_page = Page::Remote;
    l.remote.personal.show(View::List);
}

pub(super) fn machine_settings(s: &Workspace, k: &Kit) -> Option<El> {
    let l = live(s);
    match &l.remote.personal.view {
        View::Form(draft) => Some(form(s, k, draft)),
        View::Forget(id) => Some(forget(s, k, id, l.app.remote.saved.ssh_machines.get(id)?)),
        View::Detail(id) if l.app.remote.saved.ssh_machines.contains_key(id) => {
            Some(folders(s, k, id))
        }
        View::Detail(_) | View::List => None,
    }
}

pub(super) fn list(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let mut rows = Vec::new();
    if l.app.remote.saved.ssh_machines.is_empty() {
        rows.push(
            row()
                .w_full()
                .py(10.0)
                .child(ui::caption("No SSH machines yet", k)),
        );
    } else {
        for (id, machine) in ssh_machines(l) {
            let owner = id.clone();
            let endpoint = machine.display_address();
            rows.push(
                k.interactive(
                    row()
                        .w_full()
                        .min_h(56.0)
                        .py(10.0)
                        .px(8.0)
                        .radius(k.radius.md)
                        .hover_group()
                        .gap(10.0)
                        .center_y()
                        .child(super::machine_identity(
                            &machine.name,
                            &endpoint,
                            crate::theme::row_title(k),
                            k,
                        ))
                        .child(
                            icon(&glyphs::CARET_RIGHT, 12.0)
                                .color(k.c.icon_muted)
                                .group_color(k.c.icon_base)
                                .a11y_hidden(),
                        ),
                )
                .role("button")
                .label(format!("Open SSH machine {}", machine.name))
                .description(&endpoint)
                .focusable(true)
                .focus_ring(1.5, -1.5, k.c.border_focus)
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
                .flex_wrap()
                .gap(8.0)
                .child(group_heading("SSH machines", k))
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
        .child(
            group_rows(rows, k)
                .focus_group()
                .role("list")
                .label("SSH machines"),
        )
        .children(
            l.remote
                .personal
                .error
                .as_ref()
                .map(|error| ui::notice("Couldn’t use this SSH machine", error, k).role("alert")),
        )
}

fn form(s: &Workspace, k: &Kit, personal: &Form) -> El {
    let l = live(s);
    let editing = personal.id.is_some();
    let title = if editing {
        "Edit SSH machine"
    } else {
        "Add SSH machine"
    };
    let name = col()
        .w_full()
        .py(10.)
        .gap(4.0)
        .child(ui::caption("Name", k))
        .child(
            ui::field(&personal.name, "Name", "Defaults to the host", k)
                .key("ssh-machine-name")
                .on_edit(|s: &mut Workspace| &mut live_mut(s).remote.personal.form_mut().name)
                .on_input_key(save_on_enter),
        );
    let address = row()
        .w_full()
        .py(10.)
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
                    .on_edit(|s: &mut Workspace| &mut live_mut(s).remote.personal.form_mut().port)
                    .on_input_key(save_on_enter),
            ),
        );
    col()
        .w_full()
        .gap(10.0)
        .child(group(title, [name, address], k))
        .children(
            l.remote
                .personal
                .error
                .as_ref()
                .map(|error| ui::notice("Couldn’t save the SSH machine", error, k).role("alert")),
        )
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

fn forget(s: &Workspace, k: &Kit, id: &str, machine: &SshMachine) -> El {
    let l = live(s);
    let owner = id.to_owned();
    col()
        .w_full()
        .gap(12.0)
        .child(
            text(format!("Forget {}?", machine.name))
                .font(crate::theme::section_title())
                .color(k.c.text_base)
                .wrap(),
        )
        .child(ui::metadata(machine.display_address(), k).wrap().selectable(true))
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

fn select(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    l.remote.personal.select(id);
    l.panels.focus_route("ssh-checkout-path");
}

fn start_add(s: &mut Workspace) {
    let l = live_mut(s);
    l.remote.personal.show(View::form(None));
    l.panels.focus_route("ssh-machine-host");
}

fn start_edit(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let Some(machine) = l.app.remote.saved.ssh_machines.get(id) else {
        return;
    };
    l.remote.personal.show(View::form(Some((id, machine))));
    l.panels.focus_route("ssh-machine-name");
}

fn cancel(s: &mut Workspace) {
    let l = live_mut(s);
    let p = &mut l.remote.personal;
    l.panels.focus_route(match &p.view {
        View::Forget(_) => "ssh-forget-machine",
        View::Form(form) if form.id.is_some() => "ssh-edit-machine",
        _ => "add-ssh-machine",
    });
    let view = p
        .view
        .machine_id()
        .map_or(View::List, |id| View::Detail(id.to_owned()));
    p.show(view);
}

fn back(s: &mut Workspace) {
    let l = live_mut(s);
    if let Some(id) = l.remote.personal.view.machine_id() {
        l.panels.reveal_route(format!("ssh-machine-{id}"));
    }
    l.remote.personal.show(View::List);
}

fn start_forget(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    l.remote.personal.show(View::Forget(id.to_owned()));
    l.panels.focus_route("ssh-cancel-forget");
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
            l.panels.focus_route("add-ssh-machine");
        }
        Err(error) => l.remote.personal.error = Some(error),
    }
}

impl State {
    fn select(&mut self, id: &str) {
        self.provider = None;
        self.path.clear();
        self.show(View::Detail(id.to_owned()));
    }

    fn reset_checkout(&mut self) {
        self.browser = None;
        self.create.cancel();
        self.error = None;
    }

    fn show(&mut self, view: View) {
        self.reset_checkout();
        self.show_stats = false;
        self.source = None;
        self.owner = None;
        if self.view.machine_id() != view.machine_id() {
            self.path.clear();
        }
        self.view = view;
    }

    fn form_mut(&mut self) -> &mut Form {
        match &mut self.view {
            View::Form(form) => form,
            _ => unreachable!("SSH machine form is mounted"),
        }
    }
}

pub(super) fn poll(l: &mut Live) -> bool {
    let surface = Surface::current(l);
    let (visible, hidden) = if matches!(surface, Some(Surface::Setup(_))) {
        (&mut *l.remote.ssh_picker, &mut l.remote.personal)
    } else {
        (&mut l.remote.personal, &mut *l.remote.ssh_picker)
    };
    hidden.browser = None;
    if hidden.create.pending() {
        hidden.create.cancel();
    }
    let browse = browse::poll(visible, surface, &l.app);
    let create = create::poll(l, surface);
    let target = switching::poll(l);
    browse || create || target
}

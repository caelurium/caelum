use crate::{
    Workspace,
    live::{live, live_mut},
    panels::Screen,
    ui,
};
use caelum_core::remote::Connection;
use rune::{El, FileDialogOptions, ScrollSpec, Tx, col};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

#[derive(Default)]
pub(super) struct Folders {
    generation: u64,
    error: Option<String>,
    source_after_connect: Option<String>,
}

impl Folders {
    // A dismissed native dialog must not select a folder for a later create flow.
    fn reset(&mut self) -> u64 {
        self.generation += 1;
        self.error = None;
        self.source_after_connect = None;
        self.generation
    }
}

pub(crate) fn button(k: &Kit) -> El {
    ui::Button::new("Create VM…")
        .icon(&ui::SERVER)
        .variant(ButtonVariant::Contrast)
        .on_press(open)
        .build(k)
        .key("open-create-vm")
}

pub(crate) fn open(s: &mut Workspace) {
    let l = live_mut(s);
    l.app.dismiss_vm_handoff();
    l.remote.form = super::picker::Form::for_entry(l);
    super::Setup::Create.open(l);
    l.remote.folders.reset();
    l.app.remote.picker = None;
    if l.app.remote.inventory.is_some() {
        if let Some(path) = super::checkout::launch_source(l) {
            l.app.remote_picker(path.to_owned());
        }
    } else {
        l.remote.folders.source_after_connect =
            super::checkout::launch_source(l).map(str::to_owned);
        if matches!(l.app.remote.connection, Connection::Idle) {
            // A saved credential can be used even before Settings has been visited.
            l.app.list_machines();
        }
    }
}

pub(super) fn connected(l: &mut crate::live::Live) -> bool {
    if l.panels.overlay() == Some(Screen::VmSetup)
        && l.remote.setup == super::Setup::Create
        && l.app.remote.inventory.is_some()
        && l.app.remote.picker.is_none()
        && let Some(path) = l.remote.folders.source_after_connect.take()
    {
        l.app.remote_picker(path);
        return true;
    }
    false
}

pub(crate) fn view(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    if l.app.remote.inventory.is_none() {
        return super::connection(s, k);
    }
    if l.app.remote.picker.is_none() {
        return projects(s, k);
    }
    super::picker(s, k)
}

pub(super) fn change_button(k: &Kit) -> El {
    ui::Button::new("Change project…")
        .variant(ButtonVariant::GhostMuted)
        .on_press(|s: &mut Workspace| {
            let l = live_mut(s);
            l.app.remote.picker = None;
            l.remote.form.reset_project();
            l.remote.folders.reset();
        })
        .build(k)
        .key("change-vm-project")
}

fn projects(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let mut items = col().w_full().gap(4.0);
    for project in l
        .app
        .projects
        .iter()
        .filter(|p| caelum_core::remote::native::checkout_id(&p.path).is_none())
    {
        let path = project.path.clone();
        items = items.child(
            ui::choice(&project.name, &path, false, k)
                .key(crate::code_view::source_key(&path, "vm-project"))
                .on_press(move |s: &mut Workspace| live_mut(s).app.remote_picker(path.clone())),
        );
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(12.0)
        .child(ui::section(
            "Choose a project",
            "Choose a local checkout with a GitHub origin.",
            k,
        ))
        .children(
            l.app
                .projects
                .is_empty()
                .then(|| ui::caption("Open a project folder to get started.", k)),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(items)
                .scroll_bar(k),
        )
        .children(
            l.remote
                .folders
                .error
                .as_ref()
                .map(|e| ui::notice("Couldn’t open the project folder", e, k).role("alert")),
        )
        .child(ui::divider(k))
        .child(
            rune::row().w_full().justify_end().child(
                ui::Button::new("Open project folder…")
                    .icon(&ui::FOLDER)
                    .variant(ButtonVariant::Outline)
                    .on_press_tx(browse)
                    .build(k)
                    .key("browse-vm-project"),
            ),
        )
}

fn browse(s: &mut Workspace, tx: &mut Tx) {
    let generation = live_mut(s).remote.folders.reset();
    tx.open_folder(
        FileDialogOptions {
            title: "Choose a project for the VM".into(),
            ..Default::default()
        },
        move |s: &mut Workspace, result, _| {
            let l = live_mut(s);
            if l.remote.folders.generation != generation
                || l.panels.overlay() != Some(Screen::VmSetup)
                || l.remote.setup != super::Setup::Create
                || l.app.remote.picker.is_some()
            {
                return;
            }
            match result {
                Ok(Some(path)) => l.app.remote_picker(path.to_string_lossy().into_owned()),
                Ok(None) => {}
                Err(error) => l.remote.folders.error = Some(error.to_string()),
            }
        },
    );
}

//! Inline remote folder browser for saved personal SSH machines. The SSH work
//! stays in caelum-core; this module only keeps the transient picker state.
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    remote::Setup,
    settings::Page,
    ui,
};
#[cfg(not(test))]
use caelum_core::remote::native::{SshDirectoryRequest as Request, browse_ssh_directory};
use caelum_core::remote::{SshMachine, native::SshDirectory};
use rune::{El, ScrollSpec, Waker, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Surface {
    Settings(Option<u64>),
    Setup(Option<u64>),
}

impl Surface {
    pub(super) fn current(l: &Live) -> Option<Self> {
        match l.panels.overlay() {
            Some(Screen::VmSetup) if l.remote.setup == Setup::Ssh => {
                Some(Self::Setup(l.panels.route_id()))
            }
            Some(Screen::Settings) if l.panels.settings_page == Page::Remote => {
                Some(Self::Settings(l.panels.route_id()))
            }
            _ => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct State {
    browser: Option<Browser>,
}

struct Browser {
    machine_id: String,
    machine: SshMachine,
    surface: Surface,
    phase: Phase,
    /// The path field text this browser is allowed to replace. Any manual edit
    /// closes the browser before a result can land.
    expected: String,
}

enum Phase {
    Loading {
        request: Request,
        requested: Option<String>,
    },
    Ready(SshDirectory),
    Failed {
        requested: Option<String>,
        error: String,
        retry: bool,
    },
}

#[cfg(test)]
struct Request(Option<Result<SshDirectory, String>>);

#[cfg(test)]
impl Request {
    fn try_recv(&mut self) -> Option<Result<SshDirectory, String>> {
        self.0.take()
    }
}

impl State {
    pub(super) fn close(&mut self) -> bool {
        self.browser.take().is_some()
    }

    pub(super) fn is_open(&self, machine_id: &str) -> bool {
        self.browser
            .as_ref()
            .is_some_and(|browser| browser.machine_id == machine_id)
    }

    pub(super) fn pending(&self, machine_id: &str) -> bool {
        self.browser.as_ref().is_some_and(|browser| {
            browser.machine_id == machine_id && matches!(browser.phase, Phase::Loading { .. })
        })
    }

    fn open(
        &mut self,
        machine_id: &str,
        machine: SshMachine,
        field: String,
        surface: Surface,
        wake: Option<Waker>,
    ) {
        self.close();
        let phase = match start_directory(&field) {
            Ok(directory) => start_phase(machine.clone(), directory, wake),
            Err(error) => Phase::Failed {
                requested: None,
                error,
                retry: false,
            },
        };
        self.browser = Some(Browser {
            machine_id: machine_id.to_owned(),
            machine,
            surface,
            phase,
            expected: field,
        });
    }
}

fn start_phase(machine: SshMachine, directory: Option<String>, wake: Option<Waker>) -> Phase {
    match request(machine, directory.clone(), wake) {
        Ok(request) => Phase::Loading {
            request,
            requested: directory,
        },
        Err(error) => Phase::Failed {
            requested: directory,
            error,
            retry: true,
        },
    }
}

fn start_directory(field: &str) -> Result<Option<String>, String> {
    let path = field.trim_start();
    if path.is_empty() {
        Ok(None)
    } else if path.starts_with('/') {
        Ok(Some(path.to_owned()))
    } else {
        Err(
            "Browse needs an absolute path starting with /. Edit the path, then try Browse again."
                .into(),
        )
    }
}

#[cfg(not(test))]
fn request(
    machine: SshMachine,
    directory: Option<String>,
    wake: Option<Waker>,
) -> Result<Request, String> {
    let wake = wake.ok_or("Folder browsing needs the desktop runtime.")?;
    browse_ssh_directory(machine, directory, move || wake())
}

#[cfg(test)]
fn request(_: SshMachine, _: Option<String>, _: Option<Waker>) -> Result<Request, String> {
    Ok(Request(None))
}

pub(super) fn toggle(s: &mut Workspace, machine_id: &str) {
    let l = live_mut(s);
    if l.remote.personal.browse.is_open(machine_id) {
        l.remote.personal.browse.close();
        return;
    }
    let Some(machine) = l.app.remote.saved.ssh_machines.get(machine_id).cloned() else {
        return;
    };
    let Some(surface) = Surface::current(l) else {
        return;
    };
    let field = l.remote.personal.path.text.clone();
    let wake = l.waker();
    l.remote
        .personal
        .browse
        .open(machine_id, machine, field, surface, wake);
}

fn navigate(s: &mut Workspace, machine_id: &str, directory: Option<String>) {
    let l = live_mut(s);
    let wake = l.waker();
    if let Some(browser) = l
        .remote
        .personal
        .browse
        .browser
        .as_mut()
        .filter(|b| b.machine_id == machine_id && !matches!(b.phase, Phase::Loading { .. }))
    {
        browser.phase = start_phase(browser.machine.clone(), directory, wake);
    }
}

pub(super) fn path_edited(s: &mut Workspace) {
    live_mut(s).remote.personal.browse.close();
}

pub(super) fn poll(l: &mut Live) -> bool {
    let surface = Surface::current(l);
    let personal = &mut l.remote.personal;
    let Some(browser) = personal.browse.browser.as_mut() else {
        return false;
    };
    if surface != Some(browser.surface)
        || personal.view.machine_id() != Some(browser.machine_id.as_str())
        || l.app.remote.saved.ssh_machines.get(&browser.machine_id) != Some(&browser.machine)
        || personal.path.text != browser.expected
    {
        return personal.browse.close();
    }
    let Phase::Loading { request, requested } = &mut browser.phase else {
        return false;
    };
    let Some(result) = request.try_recv() else {
        return false;
    };
    browser.phase = match result {
        Ok(directory) => {
            personal.path.replace_text(&directory.path);
            browser.expected.clone_from(&directory.path);
            Phase::Ready(directory)
        }
        Err(error) => Phase::Failed {
            requested: requested.take(),
            error,
            retry: true,
        },
    };
    true
}

pub(super) fn view(s: &Workspace, k: &Kit, machine_id: &str) -> Option<El> {
    let browser = live(s)
        .remote
        .personal
        .browse
        .browser
        .as_ref()
        .filter(|browser| browser.machine_id == machine_id)?;
    Some(panel(browser, k))
}

fn panel(browser: &Browser, k: &Kit) -> El {
    let mut body = col().w_full().min_w(0.0).gap(0.0);
    match &browser.phase {
        Phase::Loading { .. } => {
            body = body.child(
                ui::busy_text("Reading folders…", k.ty.small, k)
                    .role("status")
                    .key("ssh-browse-loading"),
            );
        }
        Phase::Failed {
            error,
            retry: can_retry,
            requested,
        } => {
            let owner = browser.machine_id.clone();
            let directory = requested.clone();
            body = body.child(
                col()
                    .w_full()
                    .gap(4.0)
                    .role("alert")
                    .key("ssh-browse-error")
                    .child(
                        text("Couldn’t read this folder")
                            .font(k.ty.small_medium)
                            .color(k.c.danger.fg),
                    )
                    .child(ui::caption(error, k).selectable(true))
                    .children(can_retry.then(|| {
                        row().w_full().justify_end().child(
                            ui::Button::new("Retry")
                                .variant(ButtonVariant::Neutral)
                                .on_press(move |s: &mut Workspace| {
                                    navigate(s, &owner, directory.clone())
                                })
                                .build(k)
                                .key("ssh-browse-retry"),
                        )
                    })),
            );
        }
        Phase::Ready(listing) => {
            let mut rows = col().w_full().gap(0.0);
            let mut first = true;
            if let Some(parent) = parent(&listing.path) {
                let owner = browser.machine_id.clone();
                rows = rows.child(
                    k.interactive(
                        row()
                            .w_full()
                            .min_h(32.0)
                            .py(4.0)
                            .gap(8.0)
                            .center_y()
                            .child(text("..").font(k.ty.ui_medium).color(k.c.text_muted)),
                    )
                    .role("button")
                    .label("Parent folder")
                    .description(&parent)
                    .help(&parent)
                    .focusable(true)
                    .focus_ring(1.5, 0.0, k.c.border_focus)
                    .key("ssh-browse-up")
                    .on_press(move |s: &mut Workspace| navigate(s, &owner, Some(parent.clone()))),
                );
                first = false;
            }
            if listing.folders.is_empty() {
                rows = rows.child(
                    ui::caption("No subfolders", k)
                        .role("status")
                        .key("ssh-browse-empty"),
                );
            } else {
                if !first {
                    rows = rows.child(ui::divider(k));
                }
                for (index, name) in listing.folders.iter().enumerate() {
                    if index > 0 {
                        rows = rows.child(ui::divider(k));
                    }
                    let owner = browser.machine_id.clone();
                    let path = join(&listing.path, name);
                    rows = rows.child(
                        k.interactive(
                            row()
                                .w_full()
                                .min_h(32.0)
                                .py(4.0)
                                .gap(8.0)
                                .center_y()
                                .child(
                                    text(name)
                                        .font(k.ty.ui)
                                        .color(k.c.text_base)
                                        .truncate()
                                        .help(&path),
                                ),
                        )
                        .role("button")
                        .label(format!("Open folder {name}"))
                        .description(&path)
                        .help(&path)
                        .focusable(true)
                        .focus_ring(1.5, 0.0, k.c.border_focus)
                        .key(format!("ssh-browse-dir-{name}"))
                        .on_press(move |s: &mut Workspace| navigate(s, &owner, Some(path.clone()))),
                    );
                }
            }
            body = body.child(
                col()
                    .w_full()
                    .min_h(0.0)
                    .max_h(176.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .key("ssh-browse-list")
                    .child(rows)
                    .scroll_bar(k),
            );
            if listing.truncated {
                body = body.child(
                    ui::caption("Showing the first folders.", k).key("ssh-browse-truncated"),
                );
            }
        }
    }
    body
}

fn join(path: &str, name: &str) -> String {
    if path.ends_with('/') {
        format!("{path}{name}")
    } else {
        format!("{path}/{name}")
    }
}

fn parent(path: &str) -> Option<String> {
    let path = path.trim_end_matches('/');
    if path.is_empty() {
        return None;
    }
    let split = path.rfind('/')?;
    Some(if split == 0 {
        "/".into()
    } else {
        path[..split].to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Workspace,
        live::{live, live_mut},
        panels::Screen,
        settings::Page,
        tests::{advance, click, design_runtime, element, fill, key, reveal},
    };
    use caelum_core::{
        application::Command,
        remote::{Connection, native::SshDirectory},
    };
    use rune::{Key, Mods, Runtime};

    fn settings_runtime() -> Runtime<Workspace> {
        let mut rt = design_runtime("", (800., 620.));
        rt.update(|s, _| {
            let l = live_mut(s);
            l.app.projects.clear();
            l.app.active_project = None;
            l.app.remote.inventory = None;
            l.app.remote.connection = Connection::SignedOut;
            l.panels.settings_page = Page::Remote;
        });
        rt.update(|s, _| crate::panels::show(s, Screen::Settings));
        advance(&mut rt, 0.2);
        rt
    }

    fn personal_runtime(scene: &str) -> Runtime<Workspace> {
        let mut rt = design_runtime("", (800., 620.));
        rt.update(|s, _| crate::remote::scene(s, scene));
        advance(&mut rt, 0.2);
        rt
    }

    fn machine_for(rt: &Runtime<Workspace>, name: &str) -> String {
        live(&rt.state)
            .app
            .remote
            .saved
            .ssh_machines
            .iter()
            .find(|(_, machine)| machine.name == name)
            .map(|(id, _)| id.clone())
            .unwrap_or_else(|| panic!("missing SSH machine {name}"))
    }

    fn add_host(rt: &mut Runtime<Workspace>, name: &str, host: &str) -> String {
        click(rt, "add-ssh-machine");
        fill(rt, "ssh-machine-name", name);
        fill(rt, "ssh-machine-host", host);
        click(rt, "ssh-save-machine");
        advance(rt, 0.2);
        machine_for(rt, name)
    }

    fn path_text(rt: &Runtime<Workspace>) -> String {
        live(&rt.state).remote.personal.path.text.clone()
    }

    fn checkout_count(rt: &Runtime<Workspace>) -> usize {
        live(&rt.state).app.remote.saved.checkouts.len()
    }

    fn deliver(rt: &mut Runtime<Workspace>, result: Result<SshDirectory, String>) -> bool {
        let mut accepted = false;
        rt.update(|s, _| {
            let Some(browser) = live_mut(s).remote.personal.browse.browser.as_mut() else {
                return;
            };
            let Phase::Loading { request, .. } = &mut browser.phase else {
                return;
            };
            request.0 = Some(result);
            accepted = true;
        });
        advance(rt, 0.15);
        accepted
    }

    fn listing(path: &str, folders: &[&str], truncated: bool) -> Result<SshDirectory, String> {
        Ok(SshDirectory {
            path: path.into(),
            folders: folders.iter().map(|folder| (*folder).to_owned()).collect(),
            truncated,
        })
    }

    fn requested(rt: &Runtime<Workspace>) -> Option<String> {
        let browser = live(&rt.state).remote.personal.browse.browser.as_ref()?;
        match &browser.phase {
            Phase::Loading { requested, .. } | Phase::Failed { requested, .. } => requested.clone(),
            Phase::Ready(_) => None,
        }
    }

    fn browse_label(rt: &Runtime<Workspace>) -> String {
        element(rt, "ssh-browse").label.unwrap_or_default()
    }

    fn browse_is_open(rt: &Runtime<Workspace>) -> bool {
        live(&rt.state).remote.personal.browse.browser.is_some()
    }

    fn assert_visible(rt: &mut Runtime<Workspace>, key: &str) {
        reveal(rt, key);
        let e = element(rt, key);
        assert!(e.visible[3] >= e.rect[3] - 1.0, "{key}: {e:?}");
        assert!(e.visible[3] >= 24.0, "{key}: {e:?}");
    }

    fn assert_no_work(rt: &mut Runtime<Workspace>) {
        assert!(
            live_mut(&mut rt.state)
                .app
                .commands()
                .iter()
                .all(|(_, command)| !matches!(
                    command,
                    Command::Start(..) | Command::Send(..) | Command::Remote(_)
                ))
        );
    }

    #[test]
    fn parent_and_join_keep_spaces_and_root_paths() {
        assert_eq!(parent("/srv/team project"), Some("/srv".into()));
        assert_eq!(parent("/srv"), Some("/".into()));
        assert_eq!(parent("/"), None);
        assert_eq!(join("/", "workspace"), "/workspace");
        assert_eq!(
            join("/srv/team project", "space dir"),
            "/srv/team project/space dir"
        );
        assert_eq!(
            join("/srv/team project", "trailing "),
            "/srv/team project/trailing "
        );
        assert_eq!(
            join("/srv", "quoted ' and \" name"),
            "/srv/quoted ' and \" name"
        );
        assert_eq!(
            start_directory("  /srv/team project/trailing "),
            Ok(Some("/srv/team project/trailing ".into()))
        );
    }

    #[test]
    fn fresh_ssh_host_browses_outside_home_and_opens_a_folder_with_spaces() {
        let mut rt = settings_runtime();
        add_host(&mut rt, "Workbench", "dev@workbench");
        assert!(live(&rt.state).app.remote.saved.checkouts.is_empty());

        for key in ["ssh-checkout-path", "ssh-browse", "ssh-create-checkout"] {
            assert_visible(&mut rt, key);
        }
        assert_eq!(browse_label(&rt), "Browse…");
        let browse = element(&rt, "ssh-browse");
        assert_eq!(browse.label.as_deref(), Some("Browse…"));
        assert!(browse.focusable);

        click(&mut rt, "ssh-browse");
        advance(&mut rt, 0.1);
        assert_eq!(browse_label(&rt), "Close");
        assert!(rt.find("ssh-browse-loading").is_some());
        assert_eq!(requested(&rt), None);

        click(&mut rt, "ssh-create-checkout");
        advance(&mut rt, 0.1);
        assert_eq!(checkout_count(&rt), 0);
        click(&mut rt, "ssh-checkout-path");
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.1);
        assert_eq!(checkout_count(&rt), 0);

        assert!(deliver(
            &mut rt,
            listing("/home/dev", &["apps", "project one"], false)
        ));
        assert_eq!(path_text(&rt), "/home/dev");
        assert_eq!(checkout_count(&rt), 0);
        assert!(rt.find("ssh-browse-dir-project one").is_some());
        for key in ["ssh-checkout-path", "ssh-browse", "ssh-open-checkout"] {
            assert_visible(&mut rt, key);
        }

        click(&mut rt, "ssh-browse-dir-project one");
        assert_eq!(path_text(&rt), "/home/dev");
        click(&mut rt, "ssh-open-checkout");
        advance(&mut rt, 0.1);
        assert_eq!(checkout_count(&rt), 0);
        assert!(deliver(
            &mut rt,
            listing("/home/dev/project one", &[], false)
        ));
        assert_eq!(path_text(&rt), "/home/dev/project one");
        assert_eq!(
            element(&rt, "ssh-browse-empty").text.as_deref(),
            Some("No subfolders")
        );
        assert!(rt.find("ssh-browse-up").is_some());
        assert_eq!(checkout_count(&rt), 0);
        assert_no_work(&mut rt);

        click(&mut rt, "ssh-browse-up");
        assert_eq!(requested(&rt), Some("/home/dev".into()));
        assert!(deliver(
            &mut rt,
            listing("/home/dev", &["apps", "project one"], false)
        ));
        assert_eq!(path_text(&rt), "/home/dev");
        click(&mut rt, "ssh-browse-dir-project one");
        assert!(deliver(
            &mut rt,
            listing("/home/dev/project one", &[], false)
        ));
        assert_eq!(path_text(&rt), "/home/dev/project one");

        click(&mut rt, "ssh-open-checkout");
        advance(&mut rt, 0.3);
        let l = live(&rt.state);
        assert_eq!(checkout_count(&rt), 1);
        assert!(
            l.app
                .remote
                .saved
                .checkouts
                .values()
                .any(|checkout| { checkout.root.as_deref() == Some("/home/dev/project one") })
        );
    }

    #[test]
    fn browse_starts_at_typed_path_and_keeps_manual_checkouts_on_cancel_retry_and_error() {
        let mut rt = personal_runtime("ssh-machine-detail");
        let machine = machine_for(&rt, "build-box");
        let saved = live(&rt.state)
            .app
            .remote
            .saved
            .checkouts
            .iter()
            .find(|(_, checkout)| checkout.ssh_machine_id() == Some(machine.as_str()))
            .map(|(id, _)| id.clone())
            .expect("fixture checkout");
        let saved_count = checkout_count(&rt);

        fill(&mut rt, "ssh-checkout-path", "/srv/team project");
        click(&mut rt, "ssh-browse");
        assert_eq!(browse_label(&rt), "Close");
        assert_eq!(requested(&rt), Some("/srv/team project".into()));
        click(&mut rt, "ssh-browse");
        assert_eq!(browse_label(&rt), "Browse…");
        assert_eq!(path_text(&rt), "/srv/team project");
        assert!(!deliver(&mut rt, listing("/wrong", &[], false)));
        assert_eq!(path_text(&rt), "/srv/team project");
        assert!(rt.find(&format!("ssh-checkout-{saved}")).is_some());

        click(&mut rt, "ssh-browse");
        assert_eq!(requested(&rt), Some("/srv/team project".into()));
        assert!(deliver(
            &mut rt,
            listing("/srv/team project", &["space dir"], false)
        ));
        click(&mut rt, "ssh-browse-dir-space dir");
        assert_eq!(requested(&rt), Some("/srv/team project/space dir".into()));
        assert_eq!(path_text(&rt), "/srv/team project");
        assert!(deliver(
            &mut rt,
            Err("Could not list the remote folder: Permission denied.".into())
        ));
        assert_eq!(path_text(&rt), "/srv/team project");
        assert!(rt.find("ssh-browse-error").is_some());
        assert!(rt.find("ssh-browse-retry").is_some());
        assert_eq!(requested(&rt), Some("/srv/team project/space dir".into()));
        assert_eq!(checkout_count(&rt), saved_count);

        click(&mut rt, "ssh-browse-retry");
        assert_eq!(requested(&rt), Some("/srv/team project/space dir".into()));
        assert!(deliver(
            &mut rt,
            listing("/srv/team project/space dir", &[], false)
        ));
        assert_eq!(path_text(&rt), "/srv/team project/space dir");
        assert_eq!(
            element(&rt, "ssh-browse-empty").text.as_deref(),
            Some("No subfolders")
        );
        assert_eq!(checkout_count(&rt), saved_count);

        click(&mut rt, "ssh-open-checkout");
        advance(&mut rt, 0.3);
        assert_eq!(checkout_count(&rt), saved_count + 1);
        let l = live(&rt.state);
        assert!(l.app.remote.saved.checkouts.values().any(|checkout| {
            checkout.ssh_machine_id() == Some(machine.as_str())
                && checkout.root.as_deref() == Some("/srv/team project/space dir")
        }));
        assert!(l.app.remote.saved.checkouts.contains_key(&saved));
    }

    #[test]
    fn manual_open_preserves_a_trailing_space_in_the_folder_name() {
        let mut rt = personal_runtime("ssh-machine-detail");
        let machine = machine_for(&rt, "build-box");
        fill(
            &mut rt,
            "ssh-checkout-path",
            "  /srv/team project/trailing ",
        );
        click(&mut rt, "ssh-open-checkout");
        advance(&mut rt, 0.3);
        assert!(
            live(&rt.state)
                .app
                .remote
                .saved
                .checkouts
                .values()
                .any(|checkout| {
                    checkout.ssh_machine_id() == Some(machine.as_str())
                        && checkout.root.as_deref() == Some("/srv/team project/trailing ")
                })
        );
    }

    #[test]
    fn stale_browse_results_never_rewrite_a_typed_path_after_edit_or_leaving() {
        let mut rt = settings_runtime();
        add_host(&mut rt, "Workbench", "dev@workbench");

        fill(&mut rt, "ssh-checkout-path", "/srv/typed folder");
        click(&mut rt, "ssh-browse");
        assert_eq!(requested(&rt), Some("/srv/typed folder".into()));
        fill(&mut rt, "ssh-checkout-path", "/srv/typed folder two");
        assert_eq!(browse_label(&rt), "Browse…");
        assert!(!deliver(&mut rt, listing("/srv/stale", &["wrong"], false)));
        assert_eq!(path_text(&rt), "/srv/typed folder two");

        click(&mut rt, "ssh-browse");
        assert_eq!(requested(&rt), Some("/srv/typed folder two".into()));
        click(&mut rt, "settings-appearance");
        advance(&mut rt, 0.1);
        assert!(!browse_is_open(&rt));
        assert!(!deliver(
            &mut rt,
            listing("/srv/stale page", &["wrong"], false)
        ));
        click(&mut rt, "settings-remote machines");
        advance(&mut rt, 0.2);
        assert_eq!(path_text(&rt), "/srv/typed folder two");

        click(&mut rt, "ssh-browse");
        assert_eq!(requested(&rt), Some("/srv/typed folder two".into()));
        reveal(&mut rt, "ssh-edit-machine");
        click(&mut rt, "ssh-edit-machine");
        advance(&mut rt, 0.1);
        assert!(!browse_is_open(&rt));
        assert!(!deliver(
            &mut rt,
            listing("/srv/stale endpoint", &["wrong"], false)
        ));
        fill(&mut rt, "ssh-machine-host", "dev@edited-workbench");
        click(&mut rt, "ssh-save-machine");
        advance(&mut rt, 0.2);
        assert_eq!(path_text(&rt), "/srv/typed folder two");
        assert!(!deliver(
            &mut rt,
            listing("/srv/stale saved", &["wrong"], false)
        ));
        assert_eq!(path_text(&rt), "/srv/typed folder two");
        assert_eq!(checkout_count(&rt), 0);

        click(&mut rt, "ssh-browse");
        assert_eq!(requested(&rt), Some("/srv/typed folder two".into()));
        reveal(&mut rt, "workspace-back");
        click(&mut rt, "workspace-back");
        advance(&mut rt, 0.2);
        assert!(!deliver(
            &mut rt,
            listing("/srv/stale left", &["wrong"], false)
        ));
        assert_eq!(checkout_count(&rt), 0);

        rt.update(|s, _| {
            let l = live_mut(s);
            l.panels.settings_page = Page::Remote;
            crate::settings::open(l);
        });
        advance(&mut rt, 0.2);
        assert_eq!(path_text(&rt), "/srv/typed folder two");
    }
}

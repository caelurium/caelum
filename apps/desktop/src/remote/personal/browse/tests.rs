use super::super::{
    active, active_mut,
    test_support::{assert_visible, checkout_count, machine_for, runtime},
};
use super::{Phase, join, parent, start_directory};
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

fn add_host(rt: &mut Runtime<Workspace>, name: &str, host: &str) {
    click(rt, "add-ssh-machine");
    fill(rt, "ssh-machine-name", name);
    fill(rt, "ssh-machine-host", host);
    click(rt, "ssh-save-machine");
    advance(rt, 0.2);
}

fn path_text(rt: &Runtime<Workspace>) -> &str {
    &active(live(&rt.state)).path.text
}

fn deliver(rt: &mut Runtime<Workspace>, result: Result<SshDirectory, String>) -> bool {
    let mut accepted = false;
    rt.update(|s, _| {
        let Some(browser) = active_mut(live_mut(s)).browser.as_mut() else {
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
    let browser = active(live(&rt.state)).browser.as_ref()?;
    match &browser.phase {
        Phase::Loading { requested, .. } | Phase::Failed { requested, .. } => requested.clone(),
        Phase::Ready(_) => None,
    }
}

fn browse_label(rt: &Runtime<Workspace>) -> String {
    element(rt, "ssh-browse").label.unwrap_or_default()
}

fn browse_is_open(rt: &Runtime<Workspace>) -> bool {
    active(live(&rt.state)).browser.is_some()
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
    assert!(rt.find("ssh-browse-search").is_none());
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
fn large_folder_search_is_local_and_enter_only_browses_the_selected_folder() {
    let mut rt = runtime("ssh-machine-detail");
    let saved = checkout_count(&rt);
    click(&mut rt, "ssh-browse");
    let dir = SshDirectory {
        path: "/".into(),
        folders: (0..500).map(|i| format!("Project {i}")).collect(),
        truncated: true,
    };
    assert!(deliver(&mut rt, Ok(dir)));
    assert!(rt.find("ssh-browse-dir-Project 499").is_none());
    assert!(rt.find("ssh-browse-up").is_none());
    assert!(rt.find("ssh-browse-truncated").is_some());
    click(&mut rt, "ssh-browse-search");
    key(&mut rt, Key::Up, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "ssh-browse-dir-Project 499").visible[3] >= 31.);
    fill(&mut rt, "ssh-browse-search", "missing");
    key(&mut rt, Key::Enter, Mods::default());
    assert!(rt.find("ssh-browse-empty").is_some());
    click(&mut rt, "ssh-browse-search-clear");
    assert!(element(&rt, "ssh-browse-search").focused);
    assert!(element(&rt, "ssh-browse-dir-Project 0").visible[3] >= 31.);
    fill(&mut rt, "ssh-browse-search", "49 PROJECT");
    assert!(rt.find("ssh-browse-dir-Project 0").is_none());
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(requested(&rt).as_deref(), Some("/Project 149"));
    assert_eq!(path_text(&rt), "/");
    assert!(deliver(
        &mut rt,
        listing(
            "/Project 149",
            &["api", "bin", "cli", "docs", "src", "web"],
            false
        )
    ));
    assert_eq!(path_text(&rt), "/Project 149");
    assert_eq!(element(&rt, "ssh-browse-search").text.as_deref(), Some(""));
    assert!(rt.find("ssh-browse-dir-api").is_some());
    assert_eq!(checkout_count(&rt), saved);
    assert_no_work(&mut rt);
}

#[test]
fn escape_closes_the_folder_browser_before_leaving_the_machine() {
    let mut rt = runtime("ssh-folders");
    fill(&mut rt, "ssh-browse-search", "desktop");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(!browse_is_open(&rt));
    assert!(element(&rt, "ssh-checkout-path").focused);
    assert_eq!(path_text(&rt), "/srv/projects");
}

#[test]
fn browse_starts_at_typed_path_and_keeps_manual_checkouts_on_cancel_retry_and_error() {
    let mut rt = runtime("ssh-machine-detail");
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
    let mut rt = runtime("ssh-machine-detail");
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

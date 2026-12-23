use super::*;
use crate::{
    live::{live, live_mut},
    panels::Screen,
};
use caelum_core::{
    application::{Attachment, Command, Provider, Scope},
    remote::Host,
};

fn ssh_scene(rt: &mut Runtime<Workspace>) {
    rt.update(|s, _| crate::remote::scene(s, "ssh-machines"));
    advance(rt, 0.2);
}

pub(super) fn machine_for(rt: &Runtime<Workspace>, machine: &str) -> String {
    live(&rt.state)
        .app
        .remote
        .saved
        .ssh_machines
        .iter()
        .find(|(_, saved)| saved.name == machine)
        .map(|(id, _)| id.clone())
        .unwrap_or_else(|| panic!("missing SSH machine {machine}"))
}

fn checkout_for(rt: &Runtime<Workspace>, machine: &str) -> String {
    let id = machine_for(rt, machine);
    let l = live(&rt.state);
    l.app
        .remote
        .saved
        .checkouts
        .iter()
        .find(|(_, checkout)| checkout.ssh_machine_id() == Some(id.as_str()))
        .map(|(id, _)| id.clone())
        .unwrap_or_else(|| panic!("missing checkout for {machine}"))
}

fn fixture(rt: &mut Runtime<Workspace>, id: &str, offline: bool) {
    rt.update(|s, _| {
        let l = live_mut(s);
        l.fixture = true;
        let target = l.app.remote.saved.checkouts[id].native_target().unwrap();
        l.native.fixture(id, target, offline);
    });
}

fn assert_no_boat_work(rt: &mut Runtime<Workspace>) {
    let commands = live_mut(&mut rt.state).app.commands();
    assert!(
        commands
            .iter()
            .all(|(_, command)| !matches!(command, Command::Remote(_))),
        "{commands:?}"
    );
}

#[test]
fn home_can_target_a_newly_saved_ssh_machine_and_send_its_draft() {
    let app = spec();
    let mut rt = Runtime::new(
        crate::home::workspace(None),
        app.view,
        (800., 620.),
        Env::new(true, 1.0),
    );
    rt.poll = app.poll;
    rt.on_key = app.on_key;
    advance(&mut rt, 0.3);
    fill(&mut rt, "home-draft", "Read the remote checkout");
    let attachment = Attachment::new("notes.md".into(), "Saved context".into(), None, false);
    live_mut(&mut rt.state)
        .app
        .home
        .draft
        .attachments
        .push(attachment.clone());
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-remote machines");
    click(&mut rt, "add-ssh-machine");
    fill(&mut rt, "ssh-machine-name", "Workbench");
    fill(&mut rt, "ssh-machine-host", "dev@workbench");
    click(&mut rt, "ssh-save-machine");
    let machine = machine_for(&rt, "Workbench");
    click(&mut rt, "workspace-back");

    click(&mut rt, "composer-target");
    click(&mut rt, &format!("target-ssh-{machine}"));
    fill(&mut rt, "ssh-checkout-path", "/srv/work");
    click(&mut rt, "ssh-open-checkout");
    let id = checkout_for(&rt, "Workbench");
    let project = caelum_core::remote::native::project_key(&id);
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Home);
    assert!(l.panels.overlay().is_none());
    assert_eq!(l.home.editor.text, "Read the remote checkout");
    assert_eq!(l.app.home.draft.attachments, [attachment]);
    assert_eq!(l.app.home.draft.project.as_deref(), Some(project.as_str()));
    assert!(l.app.sessions.is_empty());
    assert!(l.app.projects.is_empty());
    let pending = live_mut(&mut rt.state).app.commands();
    assert!(pending.iter().all(|(_, command)| !matches!(
        command,
        Command::Start(..) | Command::Send(..) | Command::Remote(_)
    )));

    click(&mut rt, "home-send");
    let l = live_mut(&mut rt.state);
    let index = l.app.selected.expect("Send opens the SSH session");
    assert_eq!(l.app.sessions[index].scope.project, project);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert!(l.app.commands().iter().any(|(_, command)| matches!(
        command, Command::Start(scope, _) if scope.project == project && scope.provider == Provider::Codex
    )));
}

#[test]
fn new_session_lists_a_saved_host_without_a_checkout_and_opens_its_folder_picker() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    rt.update(|s, _| {
        live_mut(s)
            .app
            .save_ssh_machine(None, "Devbox", "dev@devbox.test", Some(2222))
            .unwrap();
    });
    let devbox = machine_for(&rt, "Devbox");
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.leave_conversation();
        l.app.active_project = None;
        l.app.selected = None;
        crate::panels::open_launcher(s);
    });
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert!(l.app.projects.is_empty());
    assert!(l.app.remote.inventory.is_none());
    assert!(matches!(
        l.app.remote.connection,
        caelum_core::remote::Connection::SignedOut
    ));
    assert!(rt.find(&format!("launch-ssh-{devbox}")).is_some());

    fill(&mut rt, "launch-search", "DEVBOX.TEST:2222");
    advance(&mut rt, 0.2);
    let row = format!("launch-ssh-{devbox}");
    assert!(rt.find(&row).is_some());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.panels.overlay(), Some(Screen::VmSetup));
    assert!(rt.find("ssh-checkout-path").is_some());
    assert!(rt.find("ssh-create-checkout").is_some());

    fill(&mut rt, "ssh-checkout-path", "/srv/devbox");
    click(&mut rt, "ssh-open-checkout");
    advance(&mut rt, 0.2);
    let id = checkout_for(&rt, "Devbox");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    let index = l.app.selected.expect("personal native session");
    assert_eq!(
        l.app.sessions[index].scope.project,
        caelum_core::remote::native::project_key(&id)
    );
    assert_eq!(l.app.sessions[index].scope.provider, Provider::Codex);
    assert!(
        l.app.sessions[index]
            .scope
            .project
            .starts_with("ssh://checkout/")
    );
    assert!(rt.find(&format!("live-session-{index}")).is_none());
    assert!(element(&rt, &format!("live-draft-{index}")).focused);
    assert_eq!(
        element(&rt, "sidebar-project-name").text.as_deref(),
        Some("Devbox")
    );
    let target = element(&rt, "composer-target");
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.path.starts_with(&target.path)
                && e.text.as_deref() == Some("SSH · Devbox")
                && !e.text_cut)
    );
    assert_no_boat_work(&mut rt);
}

#[test]
fn project_picker_skips_saved_hosts_in_search_and_keyboard_navigation() {
    let mut rt = design_runtime("project-destinations", (800., 620.));
    let machine = machine_for(&rt, "build-box");
    click(&mut rt, "open-launcher");
    assert!(rt.find("launch-ssh-machines").is_none());
    fill(&mut rt, "launch-search", "build-box /srv/caelum");
    assert!(rt.find("launcher-empty").is_some());
    key(&mut rt, Key::Enter, Mods::default());
    assert!(rt.find("project-picker").is_some());
    click(&mut rt, "launch-search-clear");

    click(
        &mut rt,
        &crate::code_view::source_key("/projects/caelum", "disclosure"),
    );
    assert!(element(&rt, "launcher-projects-scroll").scroll_axes[1]);
    click(&mut rt, "launch-search");
    key(&mut rt, Key::Up, Mods::default());
    assert!(element(&rt, "launch-general").fill.a > 0.);
    key(&mut rt, Key::Up, Mods::default());
    advance(&mut rt, 0.2);
    let row = element(&rt, &launch_key("/projects/website"));
    assert!(row.visible[3] >= row.rect[3] - 1.0, "{row:?}");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(
        live(&rt.state).app.active_project.as_deref(),
        Some("/projects/website")
    );
    click(&mut rt, "composer-target");
    assert!(rt.find(&format!("target-ssh-{machine}")).is_some());
}

#[test]
fn new_session_opens_the_host_found_by_its_checkout() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let laptop = machine_for(&rt, "laptop");
    let checkout = checkout_for(&rt, "laptop");
    show_launcher(&mut rt);
    fill(&mut rt, "launch-search", "OpenCode /home/dev/webshop");
    advance(&mut rt, 0.2);
    let row = element(&rt, &format!("launch-ssh-{laptop}"));
    assert_eq!(
        row.description.as_deref(),
        Some("/home/dev/webshop · OpenCode · work-laptop")
    );
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, &format!("ssh-checkout-{checkout}")).focused);
    assert!(
        live(&rt.state)
            .app
            .active_project
            .as_deref()
            .is_none_or(|path| !path.starts_with("ssh://"))
    );
}

#[test]
fn matching_identically_named_hosts_shows_the_endpoint_and_reveals_the_exact_branch() {
    let mut rt = design_runtime("project-destinations", (800., 620.));
    let checkout = checkout_for(&rt, "build-box");
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let other = app
            .save_ssh_machine(None, "build-box", "ci@another-host", None)
            .unwrap();
        app.register_ssh_checkout(&other, "/srv/caelum", Provider::Codex)
            .unwrap();
    });
    show_launcher(&mut rt);
    fill(&mut rt, "launch-search", "build-box /srv/caelum");
    for endpoint in ["ci@another-host", "dev@build-box.local"] {
        assert!(rt.elements().iter().any(|e| {
            !e.exiting
                && e.visible[2] > 0.
                && e.text.as_deref().is_some_and(|t| t.starts_with(endpoint))
        }));
    }
    fill(&mut rt, "launch-search", "build-box feat/desktop");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    let row = element(&rt, &format!("ssh-checkout-{checkout}"));
    assert!(row.focused && row.focus_visible);
    assert_eq!(
        row.description.as_deref(),
        Some("/srv/caelum · feat/desktop")
    );
    assert!(rt.elements().iter().any(|e| e.path.starts_with(&row.path)
        && e.text.as_deref() == Some("feat/desktop")
        && !e.text_cut));
}

#[test]
fn deleting_from_the_archive_identifies_the_background_session_owner() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-archive"));
    advance(&mut rt, 0.2);
    let app = &live(&rt.state).app;
    let index = app.last_archived().unwrap();
    let key = app.sessions[index].key().unwrap();
    assert_ne!(app.selected, Some(index));
    assert_eq!(
        element(&rt, "archive-toast").label.as_deref(),
        Some("Session archived on build-box")
    );
    click(&mut rt, "dismiss-archive");
    click(&mut rt, "thread-group-recent");
    click(&mut rt, "toggle-archived");
    assert_eq!(element(&rt, "thread-group-archived").expanded, Some(true));
    close_session(&mut rt, index);
    assert_eq!(
        element(&rt, "delete-session-dialog").label.as_deref(),
        Some("Delete “Check the desktop build” on build-box?")
    );
    assert!(
        element(&rt, "delete-session-description")
            .text
            .unwrap()
            .contains("OpenCode history")
    );
    click(&mut rt, "confirm-delete-session");
    let app = &mut live_mut(&mut rt.state).app;
    assert_eq!(app.selected, Some(0));
    assert!(
        app.commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::DeleteSession(owner) if owner == &key))
    );
}

#[test]
fn duplicate_host_names_and_long_titles_identify_the_exact_archive_owner() {
    let mut rt = design_runtime("", (800., 620.));
    let title = "Verify that a long session title still identifies the owning machine before permanent deletion";
    rt.update(|s, _| {
        crate::remote::scene(s, "ssh-delete");
        let app = &mut live_mut(s).app;
        app.save_ssh_machine(None, "build-box", "ci@another-host", None)
            .unwrap();
        let archived = app.sessions.iter_mut().find(|s| s.archived()).unwrap();
        archived.title = title.into();
    });
    advance(&mut rt, 0.2);
    let description = element(&rt, "delete-session-description").text.unwrap();
    assert!(description.contains(title));
    assert!(description.contains("build-box (dev@build-box.local)"));
    assert!(!description.contains("another-host"));
    let action = element(&rt, "confirm-delete-session");
    assert!(action.visible[3] >= action.rect[3] - 1.);
    rt.update(|s, _| {
        let sessions = &mut live_mut(s).app.sessions;
        sessions.iter_mut().find(|s| s.archived()).unwrap().title = title.repeat(32);
    });
    advance(&mut rt, 0.3);
    let action = element(&rt, "confirm-delete-session");
    assert!(action.visible[3] >= action.rect[3] - 1. && action.rect[1] + action.rect[3] < 620.);
    assert!(element(&rt, "delete-session-description").rect[3] > 620.);
    click(&mut rt, "cancel-delete-session");
    assert!(
        !live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .any(|(_, c)| matches!(c, Command::DeleteSession(_)))
    );
}

#[test]
fn sidebar_shows_the_host_but_keeps_the_login_and_checkout_on_hover() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-worktree"));
    let machine = machine_for(&rt, "build-box");
    let index = live(&rt.state).app.selected.unwrap();
    let key = format!("live-session-{index}");
    rt.update(|s, _| {
        s.sidebar.set_width(200.);
        live_mut(s)
            .app
            .save_ssh_machine(Some(&machine), "dev@builder", "dev@builder", Some(2222))
            .unwrap();
    });
    advance(&mut rt, 0.3);
    let row = element(&rt, &key);
    let label = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&row.path) && e.text.as_deref() == Some("builder"))
        .unwrap();
    assert!(!label.text_cut);
    let [x, y, w, h] = label.rect;
    rt.pointer_move(x + w / 2., y + h / 2.);
    advance(&mut rt, 1.);
    let (help, bounds) = rt.help_tooltip().unwrap();
    assert!(bounds[0] >= row.rect[0] + row.rect[2]);
    assert!(
        help.contains("dev@builder:2222") && help.contains("/srv/caelum") && help.contains("main")
    );
    assert!(element(&rt, &format!("session-actions-{index}")).rect[0] >= x + w);

    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "dev@builder main");
    let result = element(&rt, &key);
    for label in ["builder", "caelum"] {
        assert!(rt.elements().iter().any(|e| {
            e.path.starts_with(&result.path) && e.text.as_deref() == Some(label) && !e.text_cut
        }));
    }
}

#[test]
fn working_ssh_sessions_keep_the_host_visible_beside_the_status() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| {
        crate::remote::scene(s, "ssh-worktree");
        let app = &mut live_mut(s).app;
        let index = app.selected.unwrap();
        app.sessions[index].conversation.set_working(true);
    });
    advance(&mut rt, 0.2);
    let index = live(&rt.state).app.selected.unwrap();
    let row = element(&rt, &format!("live-session-{index}"));
    for label in ["build-box", "Working…"] {
        assert!(
            rt.elements().iter().any(|e| {
                e.path.starts_with(&row.path)
                    && e.text.as_deref() == Some(label)
                    && e.visible[2] >= e.rect[2] - 1.
            }),
            "missing {label}"
        );
    }
    assert!(row.description.unwrap().contains("/srv/caelum"));
    let tab = element(&rt, &format!("t-local-{index}"));
    rt.pointer_move(tab.rect[0] + 40., tab.rect[1] + 14.);
    advance(&mut rt, 1.);
    let preview = tabs::preview_text(&rt);
    assert!(
        preview.contains("caelum · SSH build-box · /srv/caelum · main · Codex"),
        "{preview}"
    );
    assert!(preview.contains("Working…"), "{preview}");
}

#[test]
fn retrying_opencode_on_ssh_refreshes_only_that_host_without_sending_the_draft() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "ssh-opencode-v1"));
    advance(&mut rt, 0.2);
    let l = live_mut(&mut rt.state);
    let index = l.app.selected.unwrap();
    let scope = l.app.sessions[index].scope.clone();
    assert_eq!(scope.provider, Provider::OpenCode);
    assert!(scope.project.starts_with("ssh://checkout/"));
    l.app.commands();
    fill(
        &mut rt,
        &format!("live-draft-{index}"),
        "Keep this unsent draft",
    );
    let action = format!("provider-notice-action-{index}");
    assert_eq!(element(&rt, &action).label.as_deref(), Some("Retry"));
    click(&mut rt, &action);
    advance(&mut rt, 0.2);
    assert!(rt.find(&format!("provider-notice-{index}")).is_none());
    let l = live_mut(&mut rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.selected, Some(index));
    assert_eq!(l.drafts[index].text, "Keep this unsent draft");
    let commands = l.app.commands();
    assert!(
        commands
            .iter()
            .any(|(_, c)| matches!(c, Command::List(s) if s == &scope)),
        "{commands:?}"
    );
    assert!(
        commands
            .iter()
            .any(|(_, c)| matches!(c, Command::Choices(s) if s == &scope)),
        "{commands:?}"
    );
    assert!(
        commands.iter().all(|(_, c)| matches!(c,
            Command::List(s) | Command::ListArchived(s) | Command::Choices(s) | Command::Commands(s)
                if s == &scope
        )),
        "{commands:?}"
    );
}

#[test]
fn home_can_select_an_offline_opencode_folder_and_switch_back_to_local() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let host = machine_for(&rt, "laptop");
    let checkout = checkout_for(&rt, "laptop");
    let lane = format!("{checkout}/opencode");
    rt.update(|s, _| {
        let l = live_mut(s);
        let target = l.app.remote.saved.checkouts[&checkout]
            .native_target()
            .unwrap();
        l.native.fixture(&lane, target, true);
        l.app.set_installed_providers(vec![]);
    });
    click(&mut rt, "workspace-back");
    click(&mut rt, "nav-home");
    fill(&mut rt, "home-draft", "Keep working offline");
    click(&mut rt, "home-destination-trigger");
    assert!(rt.find("launch-general").is_some());
    assert!(rt.find("launch-ssh-machines").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    click(&mut rt, "composer-target");
    click(&mut rt, &format!("target-ssh-{host}"));
    click(&mut rt, &format!("ssh-checkout-{checkout}"));

    let l = live(&rt.state);
    assert_eq!(
        l.app.home_scope().unwrap(),
        Scope {
            project: caelum_core::remote::native::project_key(&lane),
            provider: Provider::OpenCode,
        }
    );
    assert!(rt.find("native-workspace-reconnect").is_some());
    click(&mut rt, "home-send");
    assert_eq!(live(&rt.state).panels.screen, Screen::Home);
    assert_eq!(live(&rt.state).home.editor.text, "Keep working offline");

    click(&mut rt, "composer-target");
    click(&mut rt, "target-local");
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Home);
    assert!(l.app.home.draft.project.is_none());
    assert_eq!(l.home.editor.text, "Keep working offline");
    assert!(rt.find("native-workspace-reconnect").is_none());
    assert_no_boat_work(&mut rt);
}

#[test]
fn saved_host_with_folders_still_opens_the_folder_picker_without_duplicate_rows() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let build = machine_for(&rt, "build-box");
    let checkout = checkout_for(&rt, "build-box");
    rt.update(|s, _| crate::panels::open_launcher(s));
    advance(&mut rt, 0.2);
    let row = format!("launch-ssh-{build}");
    assert!(rt.find(&row).is_some());
    assert!(rt.find(&format!("launch-ssh-{checkout}")).is_none());

    reveal(&mut rt, &row);
    click(&mut rt, &row);
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::VmSetup));
    assert!(rt.find("ssh-checkout-path").is_some());
    assert!(rt.find(&format!("ssh-checkout-{checkout}")).is_some());

    click(&mut rt, "ssh-harness-opencode");
    fill(&mut rt, "ssh-checkout-path", "/srv/caelum-two");
    click(&mut rt, "ssh-open-checkout");
    advance(&mut rt, 0.2);
    let new_checkout = live(&rt.state)
        .app
        .remote
        .saved
        .checkouts
        .iter()
        .find(|(_, checkout)| {
            checkout.ssh_machine_id() == Some(build.as_str())
                && checkout.root.as_deref() == Some("/srv/caelum-two")
        })
        .map(|(id, _)| id.clone())
        .expect("second folder on the saved host");
    let app = &live(&rt.state).app;
    let session = &app.sessions[app.selected.expect("new OpenCode session")];
    assert_eq!(session.scope.provider, Provider::OpenCode);
    assert_eq!(
        session.scope.project,
        caelum_core::remote::native::project_key(&format!("{new_checkout}/opencode"))
    );
    assert_eq!(
        live(&rt.state)
            .app
            .remote
            .saved
            .checkouts
            .values()
            .filter(|checkout| checkout.ssh_machine_id() == Some(build.as_str()))
            .count(),
        2
    );
    assert_no_boat_work(&mut rt);

    rt.update(|s, _| crate::panels::open_launcher(s));
    advance(&mut rt, 0.2);
    assert!(rt.find(&row).is_some());
    assert!(rt.find(&format!("launch-ssh-{new_checkout}")).is_none());
}

#[test]
fn offline_personal_drafts_reopen_in_the_native_editor_and_never_fall_back() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let id = checkout_for(&rt, "build-box");
    fixture(&mut rt, &id, true);
    rt.update(|s, _| crate::remote::select(s, &id));
    advance(&mut rt, 0.2);
    let index = live(&rt.state).app.selected.expect("personal session");
    let editor = format!("live-draft-{index}");
    fill(&mut rt, &editor, "Keep this offline draft");

    crate::remote::select(&mut rt.state, &id);
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.selected, Some(index));
    assert_eq!(l.app.sessions[index].draft, "Keep this offline draft");
    assert_eq!(l.drafts[index].text, "Keep this offline draft");
    assert!(rt.elements().iter().any(|element| {
        element.key.as_deref() == Some("native-workspace-status")
            && element
                .label
                .as_deref()
                .is_some_and(|label| label.contains("disconnected"))
    }));

    click(&mut rt, "send");
    let app = &mut live_mut(&mut rt.state).app;
    assert_eq!(app.sessions[index].draft, "Keep this offline draft");
    assert!(app.commands().iter().all(|(_, command)| !matches!(
        command,
        Command::Start(..) | Command::Send(..) | Command::Remote(_) | Command::Open(_)
    )));

    let host = machine_for(&rt, "build-box");
    click(&mut rt, "composer-target");
    click(&mut rt, &format!("target-ssh-{host}"));
    assert!(rt.find(&format!("ssh-checkout-{id}")).is_some());
    fill(&mut rt, "ssh-checkout-path", "/srv/another");
    click(&mut rt, "ssh-open-checkout");
    let app = &live(&rt.state).app;
    assert_ne!(app.selected, Some(index));
    assert_eq!(app.sessions[index].draft, "Keep this offline draft");
}

#[test]
fn typing_a_saved_ssh_path_reopens_its_provider_session_and_draft() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let host = machine_for(&rt, "laptop");
    let id = checkout_for(&rt, "laptop");
    let app = &mut live_mut(&mut rt.state).app;
    let index = app.new_session(Scope {
        project: caelum_core::remote::native::project_key(&format!("{id}/opencode")),
        provider: Provider::OpenCode,
    });
    app.sessions[index].draft = "Keep this OpenCode draft".into();
    let sessions = app.sessions.len();
    advance(&mut rt, 0.2);
    rt.update(|s, _| {
        crate::panels::show(s, Screen::Settings);
        crate::remote::open_ssh_machine(s, &host);
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "ssh-checkout-path", "/home/dev/webshop/");
    assert!(element(&rt, "ssh-harness-opencode").item_selected);
    click(&mut rt, "ssh-open-checkout");
    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(index));
    assert_eq!(l.app.sessions.len(), sessions);
    assert_eq!(l.drafts[index].text, "Keep this OpenCode draft");
    assert_eq!(
        l.app.personal_provider(&id),
        Some(caelum_core::remote::VmProvider::OpenCode)
    );

    rt.update(|s, _| crate::remote::open_ssh_machine(s, &host));
    advance(&mut rt, 0.2);
    click(&mut rt, "ssh-harness-codex");
    let row = format!("ssh-checkout-{id}");
    assert_eq!(
        element(&rt, &row).label.as_deref(),
        Some("Open /home/dev/webshop with Codex")
    );
    click(&mut rt, &row);
    let app = &live(&rt.state).app;
    assert_eq!(
        app.sessions[app.selected.unwrap()].scope.provider,
        Provider::Codex
    );
    assert_eq!(app.sessions[index].draft, "Keep this OpenCode draft");
}

#[test]
fn personal_reopen_uses_the_last_selected_provider_and_draft() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let id = checkout_for(&rt, "build-box");
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app
            .remote
            .saved
            .checkouts
            .get_mut(&id)
            .unwrap()
            .opencode_runner = true;
        let codex = l.app.new_session(Scope {
            project: caelum_core::remote::native::project_key(&id),
            provider: Provider::Codex,
        });
        l.app.sessions[codex].draft = "codex draft".into();
        let opencode = l.app.new_session(Scope {
            project: caelum_core::remote::native::project_key(&format!("{id}/opencode")),
            provider: Provider::OpenCode,
        });
        l.app.sessions[opencode].draft = "opencode draft".into();
        l.app.select(codex);
    });
    fixture(&mut rt, &id, true);

    rt.update(|s, _| crate::remote::select(s, &id));
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    let index = l.app.selected.expect("reopened personal session");
    assert_eq!(l.app.sessions[index].scope.provider, Provider::Codex);
    assert_eq!(l.app.sessions[index].draft, "codex draft");

    rt.update(|s, _| {
        let l = live_mut(s);
        let opencode = l
            .app
            .sessions
            .iter()
            .position(|session| session.scope.provider == Provider::OpenCode)
            .unwrap();
        l.app.select(opencode);
    });
    rt.update(|s, _| crate::remote::select(s, &id));
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    let index = l.app.selected.expect("reopened personal session");
    assert_eq!(l.app.sessions[index].scope.provider, Provider::OpenCode);
    assert_eq!(l.app.sessions[index].draft, "opencode draft");
}

#[test]
fn restoring_a_selected_ssh_checkout_reopens_the_native_draft() {
    let mut saved = caelum_core::application::Workspace::default();
    let host = saved
        .save_ssh_machine(None, "Builder", "builder", None)
        .unwrap();
    let id = saved
        .register_ssh_checkout(&host, "/srv/build", Provider::OpenCode)
        .unwrap();
    let project = caelum_core::remote::native::project_key(&format!("{id}/opencode"));
    let slot = saved.new_session(Scope {
        project: project.clone(),
        provider: Provider::OpenCode,
    });
    saved.sessions[slot].draft = "Resume here".into();
    saved.select_remote(&id);

    let mut state = crate::home::workspace(None);
    let l = live_mut(&mut state);
    l.fixture = true;
    l.app = saved;
    let spec = spec();
    let mut rt = Runtime::new(state, spec.view, (800., 620.), Env::new(true, 1.0));
    rt.poll = spec.poll;
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.selected, Some(slot));
    assert_eq!(l.app.sessions[slot].scope.project, project);
    assert_eq!(l.drafts[slot].text, "Resume here");
    assert_no_boat_work(&mut rt);
}

#[test]
fn choosing_a_saved_host_focuses_the_new_checkout_with_a_split_open() {
    let mut rt = design_runtime("", (1280., 1000.));
    ssh_scene(&mut rt);
    click(&mut rt, "workspace-back");
    rt.update(|s, _| crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical));
    let host = machine_for(&rt, "laptop");
    let id = checkout_for(&rt, "laptop");
    advance(&mut rt, 0.2);
    assert_eq!(crate::split::composer_target(live(&rt.state)), Some(1));
    rt.update(|s, _| crate::panels::show(s, Screen::Settings));
    advance(&mut rt, 0.2);
    click(&mut rt, &format!("ssh-machine-{host}"));
    click(&mut rt, &format!("ssh-checkout-{id}"));
    let l = live(&rt.state);
    let opened = l.app.selected.expect("selected SSH session");
    assert_eq!(crate::split::composer_target(l), Some(opened));
    assert!(l.app.sessions[opened].scope.project.starts_with("ssh://"));
    assert!(l.drafts[opened].focused);
}

#[test]
fn an_incomplete_saved_checkout_recovers_its_root_without_a_managed_chat() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let id = checkout_for(&rt, "build-box");
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.remote.saved.checkouts.get_mut(&id).unwrap().root = None;
        crate::remote::select(s, &id);
    });
    advance(&mut rt, 0.2);
    let count = live(&rt.state).app.remote.saved.checkouts.len();
    assert!(rt.find("send").is_none());
    click(&mut rt, "ssh-choose-checkout");
    click(&mut rt, &format!("ssh-checkout-{id}"));
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(l.app.remote.saved.checkouts.len(), count);
    assert_eq!(
        l.app.remote.saved.checkouts[&id].root.as_deref(),
        Some("/srv/caelum")
    );
    assert_no_boat_work(&mut rt);
}

#[test]
fn personal_labels_use_the_host_and_checkout_folder_in_the_heading_and_overview() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let id = checkout_for(&rt, "build-box");
    fixture(&mut rt, &id, true);
    rt.update(|s, _| crate::remote::select(s, &id));
    advance(&mut rt, 0.2);

    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|element| element.text)
        .collect();
    assert!(
        texts.iter().any(|text| text.contains("build-box")),
        "{texts:?}"
    );
    assert!(
        texts.iter().all(|text| text != "build-box / build-box"),
        "{texts:?}"
    );

    rt.update(|s, _| crate::panels::show(s, Screen::Overview));
    advance(&mut rt, 0.2);
    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|element| !element.exiting)
        .filter_map(|element| element.text)
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| text.contains("build-box") && text.contains("caelum")),
        "{texts:?}"
    );
    assert!(
        texts.iter().all(|text| !text.contains(&id)),
        "internal checkout ID leaked: {texts:?}"
    );
}

#[test]
fn personal_sessions_stay_in_the_thread_feed_without_boat_controls() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let id = checkout_for(&rt, "build-box");
    fixture(&mut rt, &id, true);
    rt.update(|s, _| crate::remote::select(s, &id));
    advance(&mut rt, 0.2);

    let index = live(&rt.state)
        .app
        .selected
        .expect("personal native session");
    assert_no_boat_work(&mut rt);
    let l = live(&rt.state);
    assert_eq!(l.panels.screen, Screen::Conversation);
    assert_eq!(
        l.app.sessions[index].scope.project,
        caelum_core::remote::native::project_key(&id)
    );
    let row = element(&rt, &format!("live-session-{index}"));
    let description = row.description.unwrap();
    assert!(description.contains("dev@build-box.local:2222"));
    assert!(description.contains("/srv/caelum"));
    assert!(rt.elements().iter().any(|e| {
        e.path.starts_with(&row.path) && e.text.as_deref() == Some("build-box") && !e.text_cut
    }));
    assert!(rt.elements().iter().all(|e| {
        !e.path.starts_with(&row.path)
            || !e
                .text
                .as_deref()
                .is_some_and(|text| text.contains("dev@build-box.local"))
    }));
    assert!(rt.find(&format!("remove-remote-{id}")).is_none());

    let checkout = &l.app.remote.saved.checkouts[&id];
    let machine = checkout.machine().unwrap();
    assert_eq!(machine.key.host, Host::Ssh);
    assert_ne!(machine.key.id, "vm-example");
    assert!(!l.app.remote.saved.checkouts.values().any(|checkout| {
        checkout.ssh_machine_id().is_some()
            && checkout.opencode_runner
            && checkout.thread.provider == caelum_core::remote::VmProvider::Pi
    }));
    assert!(!l.app.remote.jobs.contains_key(&id));
}

#[test]
fn personal_machine_details_show_connection_controls_without_boat_stats() {
    let mut rt = design_runtime("", (800., 620.));
    ssh_scene(&mut rt);
    let id = checkout_for(&rt, "build-box");
    fixture(&mut rt, &id, true);
    rt.update(|s, _| {
        crate::remote::select(s, &id);
    });
    advance(&mut rt, 0.2);
    rt.update(|s, _| {
        crate::remote::inspect_machine(live_mut(s), &id);
    });
    advance(&mut rt, 0.2);
    assert!(rt.find("ssh-reconnect").is_some());
    let copy = crate::code_view::source_key(&id, "ssh-copy-root");
    click(&mut rt, &copy);
    assert_eq!(element(&rt, &copy).label.as_deref(), Some("Copied"));
    assert_no_boat_work(&mut rt);
    assert!(rt.elements().iter().all(|element| {
        element.exiting
            || !matches!(
                element.text.as_deref(),
                Some("Auto-stop" | "Pin stats" | "Stop machine" | "Resume")
            )
    }));
}

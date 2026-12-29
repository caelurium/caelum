use super::super::checkout::local_cwd;
use super::*;
use crate::split::{ActivePane, SecondaryPane};
use std::path::Path;

fn checkout(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "caelum-terminal-guard-{}-{name}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn app(project: &Path) -> Application {
    let mut app = Application::default();
    app.projects.push(caelum_protocol::ProjectInfo {
        name: "fixture".into(),
        path: project.to_string_lossy().into_owned(),
    });
    app
}

#[test]
fn a_stale_console_cannot_run_in_the_previous_conversations_checkout() {
    let mut state = crate::evaluation::design();
    let previous = checkout("previous");
    let previous = previous.to_str().unwrap();
    let l = live_mut(&mut state);
    l.app.projects.push(caelum_protocol::ProjectInfo {
        name: "Previous checkout".into(),
        path: previous.into(),
    });
    l.app.active_project = Some(previous.into());
    l.panels.screen = Screen::Home;
    l.panels.terminal.show_for_test();
    for owner in [Some("boat://checkout/example"), None] {
        live_mut(&mut state).app.home.draft.project = owner.map(str::to_owned);
        new_terminal(&mut state, previous.into(), &mut Tx::default());
        assert_eq!(live(&state).panels.terminals.tabs_for(previous).count(), 0);
    }
    live_mut(&mut state).app.leave_conversation();
    live_mut(&mut state).panels.screen = Screen::Conversation;
    new_terminal(&mut state, previous.into(), &mut Tx::default());
    assert_eq!(live(&state).panels.terminals.tabs_for(previous).count(), 0);
    std::fs::remove_dir(previous).unwrap();
}

#[test]
fn local_commands_never_run_at_a_vm_project_key() {
    let app = Application::default();
    assert!(local_cwd(&app, Some("boat://checkout/machine/project")).is_err());
}

#[test]
fn local_commands_require_an_open_checkout() {
    let app = Application::default();
    assert!(local_cwd(&app, Some("/tmp/caelum-not-open")).is_err());
    assert!(local_cwd(&app, None).is_err());
}

#[test]
fn local_commands_reject_a_checkout_that_disappeared() {
    let path = checkout("disappeared");
    let app = app(&path);
    std::fs::remove_dir_all(&path).unwrap();
    assert!(local_cwd(&app, Some(path.to_str().unwrap())).is_err());
}

#[test]
fn local_commands_accept_an_open_checkout_on_disk() {
    let path = checkout("open");
    let app = app(&path);
    assert_eq!(
        local_cwd(&app, Some(path.to_str().unwrap())).unwrap(),
        path.to_string_lossy()
    );
}

#[test]
fn handler_rechecks_before_each_run() {
    let path = checkout("recheck");
    let app = app(&path);
    assert!(local_cwd(&app, Some(path.to_str().unwrap())).is_ok());
    // The active checkout can change between drawing the prompt and Enter.
    assert!(local_cwd(&app, Some("boat://checkout/machine/project")).is_err());
}

#[test]
fn remote_screen_owns_its_selected_checkout_without_an_active_project() {
    let mut state = Workspace::live(None);
    let l = live_mut(&mut state);
    l.app.remote.saved.selected = Some("machine".into());
    l.panels.screen = Screen::Conversation;
    l.panels.terminal.show_for_test();
    let owner = "boat://checkout/machine";
    let id = l
        .panels
        .terminals
        .fixture(owner, "Terminal 1", 40, 8, b"$ ");
    assert!(terminal_visible(l, owner, id));
    assert_eq!(
        terminal_owner(l).as_deref(),
        Some("boat://checkout/machine")
    );
    assert!(spawn_target(l, "boat://checkout/machine").is_err());
    l.app.remote.saved.selected = Some("other".into());
    assert!(!terminal_visible(l, owner, id));
}

#[test]
fn remote_screen_without_a_selection_never_falls_back_to_a_local_checkout() {
    let mut state = Workspace::live(None);
    let l = live_mut(&mut state);
    l.app.active_project = Some("/projects/local".into());
    l.app.remote.saved.selected = None;
    l.panels.screen = Screen::Conversation;
    assert_eq!(terminal_owner(l), None);
    assert!(availability(l, None).is_err());
}

#[test]
fn a_runner_lane_is_pinned_to_its_base_checkout() {
    let mut state = Workspace::live(None);
    let l = live_mut(&mut state);
    l.app.active_project = Some("boat://checkout/machine/opencode".into());
    l.panels.screen = Screen::Files;
    assert_eq!(
        terminal_owner(l).as_deref(),
        Some("boat://checkout/machine")
    );
    assert!(spawn_target(l, "boat://checkout/machine").is_err());
}

#[test]
fn home_vm_destination_wins_over_the_previous_conversation_checkout() {
    let mut state = Workspace::live(None);
    let l = live_mut(&mut state);
    l.app.active_project = Some("/projects/local".into());
    l.app.home.draft.project = Some("boat://checkout/machine".into());
    l.panels.screen = Screen::Home;
    assert_eq!(
        terminal_owner(l).as_deref(),
        Some("boat://checkout/machine")
    );
    assert!(spawn_target(l, "boat://checkout/machine").is_err());
}

#[test]
fn home_general_has_no_terminal_owner() {
    let mut state = Workspace::live(None);
    let l = live_mut(&mut state);
    l.app.active_project = Some("/projects/local".into());
    l.app.home.draft.project = None;
    l.panels.screen = Screen::Home;
    assert_eq!(terminal_owner(l), None);
    assert!(availability(l, None).is_err());
}

#[test]
fn a_repository_terminal_follows_only_its_own_writable_binding() {
    use caelum_core::application::{Access, Binding, Provider, Scope};
    let mut state = Workspace::live(None);
    let l = state.live.as_mut().unwrap();
    let scope = Scope {
        project: "/primary".into(),
        provider: Provider::Codex,
    };
    let index = l.app.new_session(scope.clone());
    l.panels.screen = Screen::Conversation;
    let member = "/secondary";
    l.app.sessions[index].projects = Some(vec![Binding {
        worktree: member.into(),
        access: Access::Write,
    }]);
    l.panels.terminal.repository = Some((index, member.into()));
    assert_eq!(terminal_owner(l).as_deref(), Some(member));
    let other = l.app.new_background_session(scope);
    l.app.select(other);
    assert_eq!(terminal_owner(l).as_deref(), Some("/primary"));
    l.app.select(index);
    l.app.sessions[index].projects.as_mut().unwrap()[0].access = Access::Read;
    assert_eq!(terminal_owner(l).as_deref(), Some("/primary"));
    assert!(!current_owner(l, member));
}

#[test]
fn conversation_follows_the_focused_secondary_checkout() {
    let mut state = Workspace::live(None);
    let l = state.live.as_mut().unwrap();
    l.app.active_project = Some("/projects/primary".into());
    let primary = l.app.new_session(caelum_core::application::Scope {
        project: "/projects/primary".into(),
        provider: caelum_core::application::Provider::Codex,
    });
    l.app.select(primary);
    let secondary = l.app.new_session(caelum_core::application::Scope {
        project: "/projects/secondary".into(),
        provider: caelum_core::application::Provider::Codex,
    });
    l.split.deck = vec![SecondaryPane::Session(secondary)];
    l.split.active = ActivePane::Secondary;
    l.panels.screen = Screen::Conversation;
    assert_eq!(terminal_owner(l).as_deref(), Some("/projects/secondary"));
}

#[test]
fn a_general_session_never_borrows_the_previous_project_checkout() {
    let mut state = Workspace::live(None);
    let l = state.live.as_mut().unwrap();
    l.app.active_project = Some("/projects/local".into());
    let index = l.app.new_session(caelum_core::application::Scope {
        project: "/projects/local".into(),
        provider: caelum_core::application::Provider::Codex,
    });
    l.app.sessions[index].unbound = true;
    l.app.select(index);
    l.panels.screen = Screen::Conversation;
    assert_eq!(terminal_owner(l), None);
    assert!(availability(l, None).is_err());
}

#[test]
fn a_pending_open_is_dropped_when_the_displayed_owner_changes() {
    let mut state = Workspace::live(None);
    {
        let l = state.live.as_mut().unwrap();
        l.app.active_project = Some("/projects/local".into());
        l.app.home.draft.project = Some("/projects/local".into());
        l.panels.screen = Screen::Home;
        l.panels.terminal.show_for_test();
        l.panels.terminal.pending = Some("boat://checkout/machine".into());
    }
    let l = state.live.as_mut().unwrap();
    assert!(poll_open(l, &mut Tx::default()));
    assert_eq!(l.panels.terminal.pending, None);
    assert_eq!(l.panels.terminals.tabs_for("/projects/local").count(), 0);
}

#[test]
fn a_pending_vm_open_waits_only_for_the_signed_in_owners_ready_lane() {
    let mut state = crate::evaluation::design();
    crate::remote::scene(&mut state, "remote-changes");
    let owner = "boat://checkout/checkout-example";
    {
        let l = state.live.as_mut().unwrap();
        l.panels.screen = Screen::Conversation;
        l.panels.terminal.show_for_test();
        assert!(
            connecting(l, owner),
            "a ready checkout from the signed-in account may wait for its lane"
        );
        l.app.remote.inventory.as_mut().unwrap().account = "another-account".into();
        assert!(
            !connecting(l, owner),
            "a ready VM from another account must not show Connecting"
        );
        l.panels.terminal.pending = Some(owner.into());
    }
    let l = state.live.as_mut().unwrap();
    assert!(poll_open(l, &mut Tx::default()));
    assert_eq!(
        l.panels.terminal.pending, None,
        "changing the account drops the stale pending request"
    );
    assert_eq!(l.panels.terminals.tabs_for(owner).count(), 0);
}

#[test]
fn a_pending_open_never_spawns_once_the_pane_is_hidden() {
    let mut state = Workspace::live(None);
    {
        let l = state.live.as_mut().unwrap();
        l.app.active_project = Some("/projects/local".into());
        l.panels.screen = Screen::Files;
        l.panels.terminal.show_for_test();
        l.panels.terminal.pending = Some("/projects/local".into());
    }
    hide(&mut state, &mut Tx::default());
    let l = state.live.as_mut().unwrap();
    assert!(!poll_open(l, &mut Tx::default()));
    assert_eq!(l.panels.terminal.pending, None);
    assert_eq!(l.panels.terminals.tabs_for("/projects/local").count(), 0);
}

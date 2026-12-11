use super::*;
use crate::{
    live::{live, live_mut},
    panels::Screen,
};
use caelum_core::remote::{Host, Inventory, Job, Lifetime, Machine, MachineId, Monitor, Picker};

fn assert_no_boat_lookup(rt: &mut Runtime<Workspace>) {
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, command)| !matches!(command, Command::Remote(_)))
    );
}

#[test]
fn project_action_offers_saved_hosts_before_any_boat_lookup() {
    let mut rt = design_runtime("sidebar-projects", (800., 620.));
    let machine = live_mut(&mut rt.state)
        .app
        .save_ssh_machine(None, "Workbench", "dev@workbench.test", None)
        .unwrap();
    show_launcher(&mut rt);
    let project = launch_key("/projects/caelum");
    reveal(&mut rt, &project);
    secondary(&mut rt, &project);
    choose_context(&mut rt, "Open on remote machine…");
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    assert_eq!(l.panels.overlay(), Some(Screen::VmSetup));
    assert_eq!(l.remote.setup, crate::remote::Setup::Choose);
    assert!(rt.find("remote-choose-boat").is_some());
    assert!(rt.find(&format!("launch-ssh-{machine}")).is_some());
    assert_no_boat_lookup(&mut rt);

    click(&mut rt, &format!("launch-ssh-{machine}"));
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).remote.setup, crate::remote::Setup::Ssh);
    assert!(rt.find("ssh-checkout-path").is_some());
    assert_no_boat_lookup(&mut rt);

    click(&mut rt, "workspace-back");
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::Palette));
    assert!(rt.find("launch-search").is_some());
}

#[test]
fn management_menu_opens_saved_hosts_without_a_project() {
    let mut rt = design_runtime("", (800., 620.));
    let machine = live_mut(&mut rt.state)
        .app
        .save_ssh_machine(None, "Build box", "build@example.test", Some(2222))
        .unwrap();
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.leave_conversation();
        l.app.active_project = None;
        l.app.selected = None;
        crate::palette::destinations::toggle_projects(s, "open-launcher");
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "picker-manage");
    advance(&mut rt, 0.2);
    let remote = element(&rt, "launch-remote");
    assert!(remote.focusable, "{remote:?}");
    click(&mut rt, "launch-remote");
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    assert_eq!(l.panels.overlay(), Some(Screen::VmSetup));
    assert_eq!(l.remote.setup, crate::remote::Setup::Choose);
    assert!(rt.find(&format!("launch-ssh-{machine}")).is_some());
    assert!(rt.find("remote-choose-boat").is_none());
    assert_no_boat_lookup(&mut rt);

    click(&mut rt, &format!("launch-ssh-{machine}"));
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).remote.setup, crate::remote::Setup::Ssh);
    assert!(rt.find("ssh-checkout-path").is_some());
    assert_no_boat_lookup(&mut rt);
}

#[test]
fn boat_choice_keeps_the_launcher_intent_and_provider() {
    let project = "/projects/caelum";
    let mut rt = design_runtime("sidebar-projects", (800., 620.));
    live_mut(&mut rt.state)
        .app
        .save_ssh_machine(None, "Laptop", "laptop.test", None)
        .unwrap();
    show_launcher(&mut rt);
    rt.update(|s, _| {
        live_mut(s).panels.launch_provider = Provider::OpenCode;
    });
    let remote = crate::code_view::source_key(project, "launch-remote");
    reveal(&mut rt, &remote);
    click(&mut rt, &remote);
    advance(&mut rt, 0.2);
    assert!(rt.find("remote-choose-boat").is_some());
    assert_no_boat_lookup(&mut rt);

    click(&mut rt, "remote-choose-boat");
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    assert_eq!(l.remote.setup, crate::remote::Setup::Pick);
    assert!(matches!(l.app.remote.picker, Some(Picker::Loading { .. })));
    let (request, discovered) = live_mut(&mut rt.state)
        .app
        .commands()
        .into_iter()
        .find_map(|(request, command)| match command {
            Command::Remote(Operation::Discover(project)) => Some((request, project)),
            _ => None,
        })
        .expect("Boat discovery for the launcher project");
    assert_eq!(discovered, project);

    let source = Source {
        project: discovered.clone(),
        account: "example-account".into(),
        repository: "example/project".into(),
        base: "main".into(),
        publish: None,
        published_tip: Some("a".repeat(40)),
        environment: None,
    };
    let account = source.account.clone();
    rt.update(move |s, _| {
        let l = live_mut(s);
        l.app.remote.inventory = Some(Inventory {
            account,
            machines: vec![Machine {
                key: MachineId {
                    host: Host::Boat,
                    account: source.account.clone(),
                    id: "vm-example".into(),
                },
                name: "dev-01".into(),
                state: "idle".into(),
                auto_stop_unix: None,
            }],
        });
        l.apply(Event::Completed(
            request,
            Ok(Reply::Remote(Outcome::Source(source))),
        ));
    });
    advance(&mut rt, 0.2);

    let row = element(&rt, "attach-vm-vm-example");
    assert!(
        row.label
            .as_deref()
            .is_some_and(|label| label.starts_with("New chat on ")),
        "{row:?}"
    );
    click(&mut rt, "handoff-new-vm");
    advance(&mut rt, 0.2);
    assert!(element(&rt, "vm-harness-opencode").item_selected);
}

#[test]
fn ssh_projects_never_fall_through_to_boat() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::open(s, Some("ssh://checkout/missing".into())));
    advance(&mut rt, 0.2);
    assert!(live(&rt.state).panels.overlay().is_none());
    assert_no_boat_lookup(&mut rt);

    let machine = live_mut(&mut rt.state)
        .app
        .save_ssh_machine(None, "Workbench", "dev@workbench.test", None)
        .unwrap();
    rt.update(|s, _| crate::remote::open(s, Some("ssh://checkout/missing".into())));
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).remote.setup, crate::remote::Setup::Choose);
    assert!(rt.find(&format!("launch-ssh-{machine}")).is_some());
    assert!(rt.find("remote-choose-boat").is_none());
    assert_no_boat_lookup(&mut rt);
}

#[test]
fn connection_settings_return_to_the_same_failed_setup() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| {
        crate::remote::scene(s, "remote-picker");
        live_mut(s).app.remote.picker = Some(caelum_core::remote::Picker::Failed {
            project: "/projects/caelum".into(),
            error: "No Boat key".into(),
        });
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "vm-connection-settings");
    assert!(rt.find("boat-api-key").is_some());
    click(&mut rt, "workspace-back");
    assert!(rt.find("vm-connection-settings").is_some());
    assert!(live(&rt.state).app.remote.saved.checkouts.is_empty());
}

#[test]
fn narrow_create_footer_wraps_the_action_below_the_harness() {
    let mut rt = design_runtime("", (300., 540.));
    rt.update(|s, _| crate::remote::scene(s, "remote-picker"));
    advance(&mut rt, 0.2);
    click(&mut rt, "handoff-new-vm");
    advance(&mut rt, 0.3);
    assert_footer_fits(&rt, "workspace-route");
    let harness = element(&rt, "vm-harness-opencode");
    assert!(element(&rt, "create-remote").rect[1] >= harness.rect[1] + harness.rect[3]);
}

pub(super) fn assert_footer_fits(rt: &Runtime<Workspace>, surface: &str) {
    let dialog = element(rt, surface);
    let footer = element(rt, "vm-create-footer");
    let scroll = element(rt, "vm-settings-scroll");
    assert!(scroll.rect[1] + scroll.rect[3] <= footer.rect[1] + 1.);
    for key in [
        "vm-harness-codex",
        "vm-harness-pi",
        "vm-harness-opencode",
        "create-remote",
    ] {
        let item = element(rt, key);
        assert!(
            item.rect[0] >= dialog.rect[0]
                && item.rect[0] + item.rect[2] <= dialog.rect[0] + dialog.rect[2] + 1.,
            "{surface}: {item:?}"
        );
        assert!(
            item.visible[2] >= item.rect[2] - 1. && item.visible[3] >= item.rect[3] - 1.,
            "{surface}: {item:?}"
        );
    }
}

#[test]
fn stats_close_clears_the_monitor_and_lifetime_segments_respect_pending_jobs() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    let close = element(&rt, "workspace-back");
    assert_eq!(
        (close.role, close.label.as_deref()),
        ("button", Some("Back"))
    );
    assert!(close.focusable);
    let id = "checkout-example";
    rt.update(|s, _| {
        let remote = &mut live_mut(s).app.remote;
        remote.saved.checkouts.get_mut(id).unwrap().lifetime = Lifetime::TwoHours;
        remote.lifetimes.insert(id.into(), Job::Busy(42));
    });
    advance(&mut rt, 0.1);
    let selected = element(&rt, "set-vm-lifetime-2 h");
    assert_eq!(selected.role, "radio");
    assert!(selected.item_selected && !selected.focusable);
    click(&mut rt, "workspace-back");
    assert!(live(&rt.state).panels.overlay().is_none());
    assert!(matches!(live(&rt.state).app.remote.monitor, Monitor::Off));
    assert!(element(&rt, "remote-draft-checkout-example").focused);
}

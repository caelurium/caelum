use super::*;
use crate::{
    live::live,
    split::{self, SplitOrientation},
    tests::{advance, click, design_runtime, element, fill, reveal},
};
use caelum_core::application::{Command, Provider};
use rune::Runtime;

fn add(l: &mut Live, name: &str) -> String {
    l.app
        .save_ssh_machine(None, name, &format!("dev@{name}"), None)
        .unwrap()
}

// Headless runtimes have no OS waker. Feed readings at the same boundary as a
// completed SSH request while still exercising real visibility and navigation.
fn sample(rt: &mut Runtime<Workspace>, id: &str, cpu_percent: f32) {
    rt.update(|s, _| {
        let watch = live_mut(s).remote.ssh_stats.get_mut(id).unwrap();
        watch.update(Ok(HostSample {
            name: watch.machine.name.clone(),
            cpu_percent,
            used_gb: 19.2,
            total_gb: 32.,
        }));
    });
    advance(rt, 0.1);
}

fn has_text(rt: &Runtime<Workspace>, value: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref() == Some(value))
}

#[test]
fn overview_monitors_visible_hosts_once_and_follows_the_open_machine() {
    let mut rt = design_runtime("conversation-overview", (1280., 900.));
    let l = live_mut(&mut rt.state);
    l.fixture = false;
    l.app.remote.saved.checkouts.clear();
    let first = add(l, "alpha");
    let second = add(l, "beta");
    let third = add(l, "zulu");
    for path in ["/srv/app", "/srv/other"] {
        l.app
            .register_ssh_checkout(&first, path, Provider::Codex)
            .unwrap();
    }
    advance(&mut rt, 0.2);
    assert!(live(&rt.state).remote.ssh_stats.is_empty());
    click(&mut rt, "overview-summary-toggle");
    let l = live(&rt.state);
    assert_eq!(l.remote.ssh_stats.len(), 2);
    assert!(reading(l, &third).is_none());
    sample(&mut rt, &first, 12.);
    sample(&mut rt, &first, 42.);
    sample(&mut rt, &second, 86.);
    assert!(has_text(&rt, "42%") && has_text(&rt, "86%"));
    assert!(has_text(&rt, "19/32 GB") && has_text(&rt, "27/48 GB"));
    let row = element(&rt, &format!("overview-ssh-{first}"));
    assert_eq!(
        row.description.as_deref(),
        Some("alpha · SSH · dev@alpha\n19/32 GB RAM · 42% CPU")
    );
    let row = format!("overview-ssh-{third}");
    reveal(&mut rt, &row);
    let l = live(&rt.state);
    assert!(reading(l, &first).is_none());
    assert!(matches!(reading(l, &third), Some(Reading::Sampling)));
    sample(&mut rt, &third, 23.);
    sample(&mut rt, &third, 31.);
    click(&mut rt, &row);
    let l = live(&rt.state);
    assert_eq!(l.remote.ssh_stats.len(), 1);
    assert!(matches!(reading(l, &third), Some(Reading::Live(h)) if h.cpu_history == [23., 31.]));
    assert!(has_text(&rt, "19.2 / 32.0 GB") && has_text(&rt, "31%"));
    assert!(rt.find("ssh-checkout-path").is_some());
    assert!(rt.find("ssh-show-stats").is_none());
    click(&mut rt, "workspace-back");
    click(&mut rt, "overview-summary-toggle");
    assert!(live(&rt.state).remote.ssh_stats.is_empty());
}

#[test]
fn a_hidden_overview_split_releases_its_monitor_until_it_is_visible_again() {
    let mut rt = design_runtime("", (1280., 900.));
    let l = live_mut(&mut rt.state);
    l.fixture = false;
    let id = add(l, "builder");
    rt.update(|s, tx| {
        split::open_session(s, 1, SplitOrientation::Vertical);
        crate::overview::open(s, tx);
    });
    advance(&mut rt, 0.2);
    click(&mut rt, "overview-summary-toggle");
    sample(&mut rt, &id, 66.);
    assert!(has_text(&rt, "66%"));
    rt.set_viewport((800., 620.), 1.);
    advance(&mut rt, 0.2);
    assert!(rt.find("overview-summary-toggle").is_none());
    assert!(live(&rt.state).remote.ssh_stats.is_empty());
    rt.set_viewport((1280., 900.), 1.);
    advance(&mut rt, 0.2);
    assert!(matches!(
        reading(live(&rt.state), &id),
        Some(Reading::Sampling)
    ));
}

#[test]
fn home_inspects_the_selected_ssh_host_without_leaving_the_draft() {
    let mut rt = design_runtime("home", (800., 620.));
    let l = live_mut(&mut rt.state);
    l.fixture = false;
    let id = add(l, "worker");
    let checkout = l
        .app
        .register_ssh_checkout(&id, "/srv/work", Provider::OpenCode)
        .unwrap();
    let project = caelum_core::remote::native::project_key(&format!("{checkout}/opencode"));
    l.app.home_select_project(project.clone());
    fill(&mut rt, "home-draft", "Run the build here");
    click(&mut rt, "composer-target");
    assert!(live(&rt.state).remote.ssh_stats.is_empty());
    click(&mut rt, "target-machine-stats");
    sample(&mut rt, &id, 73.);
    assert!(has_text(&rt, "73%") && has_text(&rt, "/srv/work"));
    assert!(rt.find("open-inspected-vm").is_none());
    assert!(matches!(
        live(&rt.state).app.remote.monitor,
        caelum_core::remote::Monitor::Off
    ));
    click(&mut rt, "workspace-back");
    let l = live(&rt.state);
    assert!(l.remote.ssh_stats.is_empty());
    assert_eq!(l.app.home.draft.project.as_ref(), Some(&project));
    assert_eq!(l.home.editor.text, "Run the build here");
}

#[test]
fn saving_does_not_connect_and_stats_failures_leave_the_folder_usable() {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| {
        crate::remote::scene(s, "ssh-machine-form");
        live_mut(s).fixture = false;
    });
    advance(&mut rt, 0.2);
    fill(&mut rt, "ssh-machine-host", "dev@build");
    click(&mut rt, "ssh-save-machine");
    let l = live(&rt.state);
    let id = l
        .app
        .remote
        .saved
        .ssh_machines
        .iter()
        .find(|(_, m)| m.destination == "dev@build")
        .unwrap()
        .0
        .clone();
    assert!(l.remote.ssh_stats.is_empty());
    click(&mut rt, "ssh-show-stats");
    sample(&mut rt, &id, 56.);
    assert!(has_text(&rt, "56%"));
    rt.update(|s, _| {
        live_mut(s)
            .remote
            .ssh_stats
            .get_mut(&id)
            .unwrap()
            .update(Err("SSH connection closed".into()));
    });
    advance(&mut rt, 0.2);
    assert!(!has_text(&rt, "56%"));
    assert!(has_text(&rt, "Stats unavailable"));
    fill(&mut rt, "ssh-checkout-path", "/srv/keep");
    click(&mut rt, "ssh-retry-stats");
    assert!(matches!(
        reading(live(&rt.state), &id),
        Some(Reading::Sampling)
    ));
    assert_eq!(
        element(&rt, "ssh-checkout-path").text.as_deref(),
        Some("/srv/keep")
    );
    sample(&mut rt, &id, 37.);
    assert!(has_text(&rt, "37%"));
    click(&mut rt, "ssh-edit-machine");
    assert!(live(&rt.state).remote.ssh_stats.is_empty());
    fill(&mut rt, "ssh-machine-port", "2022");
    click(&mut rt, "ssh-save-machine");
    assert!(live(&rt.state).remote.ssh_stats.is_empty());
    assert!(rt.find("ssh-show-stats").is_some());
    click(&mut rt, "ssh-back");
    assert!(live(&rt.state).remote.ssh_stats.is_empty());
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, cmd)| {
                !matches!(
                    cmd,
                    Command::Remote(_) | Command::Start(..) | Command::Send(..)
                )
            })
    );
}

#[test]
fn backgrounding_changing_or_forgetting_an_endpoint_drops_its_history() {
    let mut rt = design_runtime("conversation-overview", (800., 620.));
    let l = live_mut(&mut rt.state);
    l.fixture = false;
    l.app.remote.saved.checkouts.clear();
    let id = add(l, "workstation");
    click(&mut rt, "overview-summary-toggle");
    sample(&mut rt, &id, 68.);
    rt.update(|s, _| live_mut(s).app.window_background = true);
    advance(&mut rt, 0.1);
    assert!(live(&rt.state).remote.ssh_stats.is_empty());
    rt.update(|s, _| live_mut(s).app.window_background = false);
    advance(&mut rt, 0.1);
    sample(&mut rt, &id, 51.);
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app
            .save_ssh_machine(Some(&id), "workstation", "dev@workstation", Some(2022))
            .unwrap();
        assert!(reading(l, &id).is_none());
    });
    advance(&mut rt, 0.1);
    assert!(matches!(
        reading(live(&rt.state), &id),
        Some(Reading::Sampling)
    ));
    assert!(!has_text(&rt, "51%"));
    rt.update(|s, _| live_mut(s).app.forget_ssh_machine(&id).unwrap());
    advance(&mut rt, 0.1);
    assert!(live(&rt.state).remote.ssh_stats.is_empty());
}

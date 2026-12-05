use super::*;
use crate::live::{live, live_mut};
use caelum_core::remote::{Job, Lifetime, Monitor};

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

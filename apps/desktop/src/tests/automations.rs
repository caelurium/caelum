use super::*;
use caelum_core::application::Provider;

use crate::panels::Screen;

#[test]
fn failed_run_opens_its_provider_session_and_retained_changes() {
    let mut rt = design_runtime("automations", (1280.0, 1000.0));
    click(&mut rt, "automation-run-result-run-audit-failed");

    rt.update(|s, _| {
        let l = s.live.as_ref().unwrap();
        assert_eq!(l.panels.overlay(), None);
        let index = l.app.selected.expect("opened run session");
        let session = &l.app.sessions[index];
        assert_eq!(session.scope.provider, Provider::Codex);
        assert_eq!(
            session.remote_id.as_deref(),
            Some("ses_automation_audit_failed")
        );
        assert_eq!(session.scope.project, "/projects/caelum-automation-audit");
        assert!(s.inspector.is_open());
        assert_eq!(l.panels.inspector, Screen::Changes);
    });
}

#[test]
fn global_attention_opens_completed_and_failed_runs_for_the_active_project() {
    let mut rt = design_runtime("automations", (1280.0, 1000.0));
    assert!(rt.find("nav-automations").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    click(&mut rt, "nav-automations");

    rt.update(|s, _| {
        let l = s.live.as_ref().unwrap();
        assert_eq!(l.panels.overlay(), Some(Screen::Automations));
        assert!(l.automations.attention_only);
        assert_eq!(l.automations.project.as_deref(), Some("/projects/caelum"));
    });
    assert!(rt.find("automation-show-all").is_some());
    assert!(rt.find("automation-new").is_none());
    assert!(rt.find("automation-run-result-run-vm-failed").is_some());
    assert!(rt.find("automation-run-result-run-audit-active").is_none());
    assert!(rt.find("automation-run-result-run-audit-ok").is_some());
    assert!(rt.find("automation-run-result-run-vm-cleanup").is_some());
}

#[test]
fn fresh_vm_run_opens_saved_artifact_without_resuming_the_deleted_vm_session() {
    let mut rt = design_runtime("automations-attention", (1280.0, 1000.0));
    let directory = std::env::temp_dir().join(format!(
        "caelum-automation-artifact-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let root = directory.join("automation-artifacts");
    let run = root.join("run-vm-failed");
    std::fs::create_dir_all(&run).unwrap();
    let session = run.join("session.md");
    let patch = run.join("changes.patch");
    std::fs::write(&session, "# Fresh VM automation\n\nSaved transcript.\n").unwrap();
    std::fs::write(&patch, "diff --git a/a b/a\n").unwrap();
    rt.update(|s, _| {
        s.live.as_mut().unwrap().automations.artifact_root = Some(root.clone());
    });
    reveal(&mut rt, "automation-run-result-run-vm-failed");
    click(&mut rt, "automation-run-result-run-vm-failed");

    rt.update(|s, _| {
        let l = s.live.as_ref().unwrap();
        assert_eq!(l.panels.overlay(), None);
        assert_eq!(l.panels.inspector, Screen::Files);
        assert!(s.inspector.is_open());
        assert_eq!(l.app.active_project.as_deref(), Some("/projects/caelum"));
        assert!(
            l.app.sessions.iter().all(|session| {
                session.remote_id.as_deref() != Some("ses_automation_vm_failed")
            })
        );
        let checkout = &l.app.services.checkouts["/projects/caelum"];
        assert!(
            checkout
                .tabs
                .iter()
                .any(|path| path.ends_with("session.md"))
        );
        assert!(
            checkout
                .tabs
                .iter()
                .any(|path| path.ends_with("changes.patch"))
        );
        assert!(
            checkout
                .selected_file
                .as_deref()
                .is_some_and(|path| path.ends_with("session.md"))
        );
    });
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn missing_fresh_vm_artifact_keeps_the_run_out_of_an_unrelated_session() {
    let mut rt = design_runtime("automations-attention", (1280.0, 1000.0));
    reveal(&mut rt, "automation-run-result-run-vm-failed");
    click(&mut rt, "automation-run-result-run-vm-failed");

    rt.update(|s, _| {
        let l = s.live.as_ref().unwrap();
        assert_eq!(l.panels.overlay(), Some(Screen::Automations));
        assert!(
            l.automations
                .error
                .as_deref()
                .is_some_and(|error| error.contains("No local transcript or patch"))
        );
        assert!(
            l.app.sessions.iter().all(|session| {
                session.remote_id.as_deref() != Some("ses_automation_vm_failed")
            })
        );
    });
}

#[test]
fn global_attention_entry_includes_only_completed_runs() {
    let mut rt = design_runtime("automations", (1280.0, 1000.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.automations.runs.retain(|run| run.status == "succeeded");
    });
    advance(&mut rt, 0.1);
    assert_eq!(
        element(&rt, "nav-automations").label.as_deref(),
        Some("Attention")
    );
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    click(&mut rt, "nav-automations");
    rt.update(|s, _| {
        let l = s.live.as_ref().unwrap();
        assert_eq!(l.panels.overlay(), Some(Screen::Automations));
        assert!(l.automations.attention_only);
    });
    assert!(rt.find("automation-run-result-run-audit-ok").is_some());
    assert!(rt.find("automation-run-result-run-vm-cleanup").is_some());
}

#[test]
fn fresh_vm_gate_checks_boat_without_hiding_local_provider_choices() {
    let rt = design_runtime("automations-gate", (800.0, 620.0));
    let barrier = element(&rt, "automation-barrier");
    let text = barrier.text.as_deref().unwrap_or_default();
    assert!(text.contains("Connect Boat"), "{text:?}");
    assert!(!text.contains("is not installed"), "{text:?}");
    assert!(rt.find("automation-provider-trigger").is_some());
}

#[test]
fn attention_nav_stays_usable_at_narrow_width() {
    let mut rt = design_runtime("automations", (800.0, 620.0));
    let row = element(&rt, "nav-automations");
    assert!(row.visible[2] > 0.0);
    assert!(row.visible[0] >= 0.0);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    click(&mut rt, "nav-automations");
    assert!(rt.find("automation-show-all").is_some());
}

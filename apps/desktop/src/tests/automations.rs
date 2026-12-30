use super::*;
use caelum_core::application::Provider;

use crate::{panels::Screen, settings::Page};

#[test]
fn inbox_actions_and_definition_history_are_scoped_to_the_selected_run() {
    let mut rt = design_runtime("automations-attention", (1000., 800.));
    assert_eq!(
        status_dot(&rt, "settings-automations"),
        Some(crate::theme::kit(true).c.warning.fg)
    );
    click(&mut rt, "automation-read-run-audit-failed");
    click(&mut rt, "automation-archive-run-prep-failed");
    assert_eq!(status_dot(&rt, "settings-automations"), None);
    assert!(rt.find("automation-run-result-run-prep-failed").is_none());
    rt.update(|s, _| {
        assert_eq!(
            crate::automations::attention_count(s.live.as_ref().unwrap()),
            0
        )
    });
    click(&mut rt, "automation-manage");
    click(&mut rt, "automation-history-nightly-audit");
    assert!(rt.find("automation-run-result-run-audit-failed").is_some());
    assert!(rt.find("automation-run-result-run-vm-cleanup").is_none());
}

#[test]
fn a_failure_without_a_checkout_can_be_read_without_losing_the_filter() {
    let mut rt = design_runtime("automations-attention", (800., 620.));
    click(&mut rt, "automation-status-trigger");
    click(&mut rt, "option4");
    click(&mut rt, "automation-inbox");
    click(&mut rt, "automation-manage");
    click(&mut rt, "automation-inbox");
    assert!(rt.find("automation-run-result-run-audit-active").is_none());
    click(&mut rt, "automation-details-run-prep-failed");
    let detail = element(&rt, "automation-detail-run-prep-failed");
    assert!(
        detail
            .text
            .as_deref()
            .unwrap()
            .contains("locked by another checkout")
    );
    assert!(detail.visible[3] >= detail.rect[3] - 1.);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find("automation-detail-run-prep-failed").is_none());
    assert!(element(&rt, "automation-details-run-prep-failed").focused);
    assert!(rt.find("automation-retry-run-prep-failed").is_some());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    assert!(rt.find("automation-detail-run-prep-failed").is_some());
    assert_eq!(
        crate::automations::attention_count(rt.state.live.as_ref().unwrap()),
        2
    );
}

#[test]
fn compact_template_opens_an_unsaved_draft_and_returns_to_the_starter() {
    let mut rt = design_runtime("automations-empty", (800., 620.));
    click(&mut rt, "automation-starter-2");
    rt.update(|s, _| {
        let state = &s.live.as_ref().unwrap().automations;
        assert!(state.definitions.is_empty());
        let spec = state.editor.as_ref().unwrap().spec();
        assert_eq!(
            spec.trigger,
            caelum_core::automations::Trigger::CheckFailure
        );
        assert_eq!(spec.policy, caelum_core::automations::Policy::WorktreeWrite);
        assert!(spec.prompt.contains("{{event}}"));
    });
    for key in [
        "automation-policy-trigger",
        "automation-save",
        "automation-target-trigger",
    ] {
        let control = element(&rt, key);
        assert!(control.visible[3] >= control.rect[3] - 1., "{control:?}");
    }
    click(&mut rt, "automation-cancel");
    assert!(element(&rt, "automation-starter-2").focused);
}

#[test]
fn empty_automations_keeps_only_the_tabs_and_creation_action_above_the_inbox() {
    let mut rt = design_runtime("automations-empty", (800., 620.));
    click(&mut rt, "automation-inbox");
    let runs = element(&rt, "automation-runs");
    let elements = rt.elements();
    let messages: Vec<_> = elements
        .iter()
        .filter(|e| !e.exiting && e.path.starts_with(&runs.path))
        .filter_map(|e| e.text.as_deref())
        .collect();
    assert_eq!(messages, ["No automations yet"]);
    assert!(rt.find("automation-project-trigger").is_none());
    for key in [
        "automation-new",
        "automation-inbox",
        "automation-manage",
        "automation-storage",
    ] {
        let control = element(&rt, key);
        assert_eq!(control.rect, control.visible);
    }
    click(&mut rt, "automation-storage");
    assert!(rt.find("automation-storage-list").is_some());
    click(&mut rt, "automation-manage");
    assert!(rt.find("automation-starter-1").is_some());
}

#[test]
fn choosing_a_folder_belongs_to_the_open_automation_draft() {
    let mut rt = design_runtime("automations-empty", (800., 620.));
    let browse = |rt: &mut Runtime<Workspace>| {
        click(rt, "automation-project-trigger");
        let key = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.role == "option" && e.label.as_deref() == Some("Choose folder…") && !e.exiting
            })
            .unwrap()
            .key
            .unwrap();
        click(rt, &key);
        assert!(rt.file_dialog().is_some());
    };
    click(&mut rt, "automation-starter-1");
    browse(&mut rt);
    rt.resolve_file_dialog(Some("/projects/other".into()))
        .unwrap();
    advance(&mut rt, 0.2);
    let state = &rt.state.live.as_ref().unwrap().automations;
    assert_eq!(state.project.as_deref(), Some("/projects/other"));
    assert_eq!(state.editor.as_ref().unwrap().name.text, "Morning briefing");
    browse(&mut rt);
    click(&mut rt, "automation-cancel");
    click(&mut rt, "automation-starter-2");
    rt.resolve_file_dialog(Some("/projects/late".into()))
        .unwrap();
    advance(&mut rt, 0.2);
    let state = &rt.state.live.as_ref().unwrap().automations;
    assert_eq!(state.project.as_deref(), Some("/projects/caelum"));
    assert_eq!(state.editor.as_ref().unwrap().name.text, "Fix failing CI");
}

#[test]
fn the_last_result_reveals_its_session_without_scrolling_the_filters_away() {
    let mut rt = design_runtime("automations-attention", (800., 620.));
    let top = element(&rt, "automation-status-trigger").rect;
    click(&mut rt, "automation-details-run-audit-ok");
    advance(&mut rt, 0.6);
    let last = element(&rt, "automation-row-run-audit-ok");
    assert!(last.visible[3] >= last.rect[3] - 1., "{last:?}");
    assert_eq!(element(&rt, "automation-status-trigger").rect, top);
    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|s| s.contains("Session: ses_automation_audit_ok"))
    }));
}

#[test]
fn compact_repeat_reopens_from_the_keyboard_without_covering_save() {
    let mut rt = design_runtime("automations", (800., 620.));
    click(&mut rt, "automation-edit-nightly-audit");
    click(&mut rt, "automation-repeat-trigger");
    click(&mut rt, "option0");
    click(&mut rt, "automation-repeat-trigger");
    key(&mut rt, Key::End, Mods::default());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "automation-repeat-trigger").focused);
    assert_eq!(
        element(&rt, "automation-cron").text.as_deref(),
        Some("0 7 * * 1-5")
    );

    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    let [x, y, w, _] = element(&rt, "automation-repeat-content").rect;
    let [left, top, _, h] = element(&rt, "automation-cancel").rect;
    assert!(y >= element(&rt, "settings-canvas").rect[1]);
    assert!(x + w <= left || y >= top + h);
    key(&mut rt, Key::End, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    let state = &rt.state.live.as_ref().unwrap().automations;
    assert_eq!(
        state.editor.as_ref().unwrap().spec().trigger,
        caelum_core::automations::Trigger::Cron("0 7 * * 0".into())
    );
    assert!(element(&rt, "automation-repeat-trigger").focused);
}

#[test]
fn editing_a_schedule_keeps_the_draft_on_an_invalid_custom_expression() {
    let mut rt = design_runtime("automations", (800., 620.));
    click(&mut rt, "automation-edit-nightly-audit");
    fill(&mut rt, "automation-time", "17:16");
    click(&mut rt, "automation-repeat-trigger");
    click(&mut rt, "option0");
    assert_eq!(
        element(&rt, "automation-cron").text.as_deref(),
        Some("16 17 * * 1-5")
    );
    fill(&mut rt, "automation-cron", "0 30 * * 1-5");
    key(
        &mut rt,
        Key::Command('s'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.2);
    assert!(rt.find("automation-form-error").is_some());
    click(&mut rt, "automation-name");
    assert!(rt.find("automation-form-error").is_some());
    assert_eq!(
        element(&rt, "automation-cron").text.as_deref(),
        Some("0 30 * * 1-5")
    );
    fill(&mut rt, "automation-cron", "*/15 8-16 * * MON-FRI");
    assert!(rt.find("automation-form-error").is_none());
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "automation-edit-nightly-audit").focused);
}

#[test]
fn failed_run_opens_its_provider_session_and_retained_changes() {
    let mut rt = design_runtime("automations-attention", (1280.0, 1000.0));
    click(&mut rt, "workspace-back");
    advance(&mut rt, 0.3);
    click(&mut rt, "open-launcher");
    secondary(&mut rt, &launch_key("/projects/caelum"));
    choose_context(&mut rt, "Automations…");
    assert!(element(&rt, "settings-automations").item_selected);
    assert!(element(&rt, "automation-manage").item_selected);
    assert_eq!(
        crate::live::live(&rt.state)
            .automations
            .project_filter
            .as_deref(),
        Some("/projects/caelum")
    );
    click(&mut rt, "automation-inbox");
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
fn checkout_storage_reviews_only_eligible_bytes_and_keeps_orphan_reasons() {
    let mut rt = design_runtime("automations-storage", (800., 620.));
    assert!(rt.find("automation-cleanup-confirm").is_none());
    click(&mut rt, "automation-cleanup-review");
    let texts: Vec<_> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    for needle in [
        "2 checkouts · 59.0 MiB",
        "Remove 1 · 42.0 MiB",
        "Legacy audit",
        "Orphan",
        "Kept: Contains changes",
        "/older/checkout",
    ] {
        assert!(texts.iter().any(|value| value.contains(needle)), "{needle}");
    }
    click(&mut rt, "automation-cleanup-cancel");
    assert!(rt.find("automation-cleanup-confirm").is_none());
    click(&mut rt, "automation-inbox");
    assert!(rt.find("automation-cleanup-review").is_none());
}

#[test]
fn settings_attention_opens_completed_and_failed_runs_for_the_active_project() {
    let mut rt = design_runtime("automations", (1280.0, 1000.0));
    click(&mut rt, "settings-appearance");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(
        status_dot(&rt, "nav-settings"),
        Some(crate::theme::kit(true).c.warning.fg)
    );
    assert_eq!(
        element(&rt, "nav-settings").help.as_deref(),
        Some("Automations need attention · Settings")
    );
    click(&mut rt, "nav-settings");
    assert!(element(&rt, "settings-appearance").item_selected);
    click(&mut rt, "settings-automations");

    rt.update(|s, _| {
        let l = s.live.as_ref().unwrap();
        assert_eq!(l.panels.overlay(), Some(Screen::Settings));
        assert_eq!(l.panels.settings_page, Page::Automations);
        assert!(l.automations.inbox);
        assert_eq!(l.automations.project.as_deref(), Some("/projects/caelum"));
    });
    assert!(rt.find("automation-manage").is_some());
    assert!(rt.find("automation-new").is_some());
    assert!(rt.find("automation-run-result-run-vm-failed").is_some());
    assert!(rt.find("automation-run-result-run-audit-active").is_some());
    assert!(rt.find("automation-run-result-run-audit-ok").is_some());
    assert!(rt.find("automation-run-result-run-vm-cleanup").is_some());
}

#[test]
fn provider_error_takes_priority_over_automation_attention_on_settings() {
    let mut rt = design_runtime("automations-attention", (800., 620.));
    click(&mut rt, "workspace-back");
    rt.update(|s, _| {
        let app = &mut crate::live::live_mut(s).app;
        app.notices
            .insert(app.sessions[0].scope.clone(), "Offline".into());
    });
    advance(&mut rt, 0.3);
    assert_eq!(
        status_dot(&rt, "nav-settings"),
        Some(crate::theme::kit(true).c.danger.fg)
    );
    click(&mut rt, "nav-settings");
    assert!(element(&rt, "settings-providers").item_selected);
    assert_eq!(
        status_dot(&rt, "settings-providers"),
        Some(crate::theme::kit(true).c.danger.fg)
    );
    assert_eq!(
        status_dot(&rt, "settings-automations"),
        Some(crate::theme::kit(true).c.warning.fg)
    );
}

#[test]
fn fresh_vm_run_opens_saved_artifact_without_resuming_the_deleted_vm_session() {
    let mut rt = design_runtime("automations-attention", (1280.0, 1000.0));
    click(&mut rt, "workspace-back");
    advance(&mut rt, 0.3);
    click(&mut rt, "nav-chats");
    advance(&mut rt, 0.3);
    click(&mut rt, "nav-settings");
    advance(&mut rt, 0.3);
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
        assert_eq!(
            crate::panels::inspector_project(l).as_deref(),
            Some("/projects/caelum")
        );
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
    let mut rt = design_runtime("automations-attention", (800.0, 620.0));
    reveal(&mut rt, "automation-run-result-run-vm-failed");
    click(&mut rt, "automation-run-result-run-vm-failed");
    let alert = element(&rt, "automation-error");
    assert!(alert.visible[3] >= alert.rect[3] - 1.);

    rt.update(|s, _| {
        let l = s.live.as_ref().unwrap();
        assert_eq!(l.panels.overlay(), Some(Screen::Settings));
        assert_eq!(l.panels.settings_page, Page::Automations);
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
fn palette_opens_the_automations_inbox_in_settings_and_back_restores_the_workspace() {
    let mut rt = design_runtime("automations", (1280.0, 1000.0));
    rt.update(|s, _| {
        let l = s.live.as_mut().unwrap();
        l.automations.runs.retain(|run| run.status == "succeeded");
    });
    advance(&mut rt, 0.1);
    assert_eq!(status_dot(&rt, "settings-automations"), None);
    click(&mut rt, "settings-appearance");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(status_dot(&rt, "nav-settings"), None);
    key(
        &mut rt,
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "Automations");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    rt.update(|s, _| {
        let l = s.live.as_ref().unwrap();
        assert_eq!(l.panels.overlay(), Some(Screen::Settings));
        assert_eq!(l.panels.settings_page, Page::Automations);
        assert!(l.automations.inbox);
    });
    assert!(rt.find("automation-run-result-run-audit-ok").is_some());
    assert!(rt.find("automation-run-result-run-vm-cleanup").is_some());
    click(&mut rt, "workspace-back");
    advance(&mut rt, 0.2);
    assert!(rt.find("live-draft-0").is_some());
    assert!(rt.find("settings-page").is_none());
}

#[test]
fn fresh_vm_gate_checks_boat_without_hiding_local_provider_choices() {
    let rt = design_runtime("automations-gate", (800.0, 620.0));
    let create = element(&rt, "automation-save");
    assert!(create.disabled && !create.focusable);
    let barrier = element(&rt, "automation-barrier");
    let text = barrier.text.as_deref().unwrap_or_default();
    assert!(text.contains("Connect Boat"), "{text:?}");
    assert!(!text.contains("is not installed"), "{text:?}");
    assert!(barrier.visible[3] >= barrier.rect[3] - 1.);
    assert!(element(&rt, "automation-check-boat").visible[3] >= 30.);
    assert!(rt.find("automation-provider-trigger").is_some());
}

#[test]
fn settings_search_finds_automations_and_escape_returns_from_the_editor() {
    let mut rt = design_runtime("automations", (800.0, 620.0));
    for query in ["automations", "scheduled", "agents"] {
        click(&mut rt, "settings-appearance");
        search_settings(&mut rt, query);
        if query == "agents" {
            assert_eq!(
                element(&rt, "settings-result-0").label.as_deref(),
                Some("Providers")
            );
            key(&mut rt, Key::Down, Mods::default());
        }
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.3);
        assert!(element(&rt, "settings-automations").item_selected);
        assert!(element(&rt, "automation-inbox").item_selected);
        assert!(
            element(&rt, "automations-page")
                .path
                .contains("settings-canvas")
        );
    }
    click(&mut rt, "automation-new");
    fill(&mut rt, "automation-name", "Daily review");
    click(&mut rt, "settings-automations");
    assert_eq!(
        element(&rt, "automation-name").text.as_deref(),
        Some("Daily review")
    );
    click(&mut rt, "automation-name");
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "automation-new").focused);
}

#[test]
fn delete_confirmation_fits_in_the_narrow_settings_pane_and_restores_focus() {
    let mut rt = design_runtime("automations", (800., 620.));
    click(&mut rt, "automation-actions-nightly-audit");
    let delete = menu_item(&rt, "automation-menu", "Delete").key.unwrap();
    click(&mut rt, &delete);
    advance(&mut rt, 0.3);
    let confirm = element(&rt, "automation-confirm-delete-nightly-audit");
    assert_eq!(confirm.visible, confirm.rect);
    click(&mut rt, "automation-cancel-delete");
    assert!(element(&rt, "automation-actions-nightly-audit").focused);
}

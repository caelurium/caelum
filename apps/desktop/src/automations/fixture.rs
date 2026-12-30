//! Deterministic automations scenes rendered without services or disk writes.
use std::path::PathBuf;

use caelum_core::{
    application::presentation,
    automations::{
        AutomationProvider, AutomationSpec, AutomationView, ExecutionTarget, Policy, RunView,
        Trigger,
    },
};
use rune::TextEdit;

use crate::{Workspace, live::Live, panels::Screen};

use super::form::{Editor, TriggerKind};

const PROJECT: &str = "/projects/caelum";

pub(crate) fn seed(l: &mut Live) {
    l.automations.fixture = true;
    l.automations.project = Some(PROJECT.into());
    l.automations.revision = 1;
    l.automations.error = None;
    l.automations.service_error = None;
    l.automations.form_error = None;
    let now = presentation::now() as i64;
    l.automations.definitions = vec![
        AutomationView {
            project: PROJECT.into(),
            id: "nightly-audit".into(),
            spec: AutomationSpec {
                name: "Nightly dependency audit".into(),
                prompt:
                    "Review dependency and security updates. Run the focused checks and summarise anything that needs a human decision."
                        .into(),
                trigger: Trigger::Cron("0 7 * * 1-5".into()),
                policy: Policy::ReadOnly,
                provider: AutomationProvider::Codex,
                target: ExecutionTarget::LocalWorktree,
                model: None,
                effort: None,
            },
            paused: false,
            next_due_ms: Some(now + 2 * 3_600_000 + 14 * 60_000),
        },
        AutomationView {
            project: PROJECT.into(),
            id: "fix-failing-ci".into(),
            spec: AutomationSpec {
                name: "Fix failing CI".into(),
                prompt:
                    "Inspect the failed check, reproduce it in the isolated worktree, and prepare the smallest safe fix."
                        .into(),
                trigger: Trigger::CheckFailure,
                policy: Policy::WorktreeWrite,
                provider: AutomationProvider::OpenCode,
                target: ExecutionTarget::LocalWorktree,
                model: None,
                effort: None,
            },
            paused: false,
            next_due_ms: None,
        },
        AutomationView {
            project: PROJECT.into(),
            id: "weekly-vm-cleanup".into(),
            spec: AutomationSpec {
                name: "Weekly VM cleanup".into(),
                prompt:
                    "Create a fresh VM, run the cleanup sweep, and report the retained changes."
                        .into(),
                trigger: Trigger::Cron("0 3 * * 0".into()),
                policy: Policy::ReadOnly,
                provider: AutomationProvider::Antigravity,
                target: ExecutionTarget::FreshVm,
                model: None,
                effort: None,
            },
            paused: true,
            next_due_ms: Some(now + 4 * 86_400_000),
        },
    ];
    l.automations.runs = vec![
        RunView {
            project: PROJECT.into(), timestamp_ms: super::now_ms()-60000, read:false, archived:false, definition_id:"nightly-audit".into(),
            id: "run-audit-failed".into(),
            name: "Nightly dependency audit".into(),
            status: "failed".into(),
            detail: "cargo test failed in the isolated worktree. The checkout and Codex session are retained for review."
                .into(),
            checkout: Some(PathBuf::from("/projects/caelum-automation-audit")),
            session_id: Some("ses_automation_audit_failed".into()),
            terminal: true,
            provider: AutomationProvider::Codex,
            target: ExecutionTarget::LocalWorktree,
            model: None,
            effort: None,
        },
        RunView {
            project: PROJECT.into(), timestamp_ms: super::now_ms()-120000, read:false, archived:false, definition_id:"fix-failing-ci".into(),
            id: "run-prep-failed".into(),
            name: "Fix failing CI".into(),
            status: "failed".into(),
            detail: "Could not create the isolated worktree: the automation branch is locked by another checkout."
                .into(),
            checkout: None,
            session_id: None,
            terminal: true,
            provider: AutomationProvider::OpenCode,
            target: ExecutionTarget::LocalWorktree,
            model: None,
            effort: None,
        },
        RunView {
            project: PROJECT.into(), timestamp_ms: super::now_ms(), read:false, archived:false, definition_id:"nightly-audit".into(),
            id: "run-audit-active".into(),
            name: "Nightly dependency audit".into(),
            status: "running".into(),
            detail: "Reviewing dependency updates in an isolated worktree…".into(),
            checkout: Some(PathBuf::from("/projects/caelum-automation-active")),
            session_id: Some("ses_automation_audit_active".into()),
            terminal: false,
            provider: AutomationProvider::Codex,
            target: ExecutionTarget::LocalWorktree,
            model: None,
            effort: None,
        },
        RunView {
            project: PROJECT.into(), timestamp_ms: super::now_ms()-3600000, read:true, archived:false, definition_id:"weekly-vm-cleanup".into(),
            id: "run-vm-cleanup".into(),
            name: "Weekly VM cleanup".into(),
            status: "succeeded".into(),
            detail: "Cleanup finished on a new private VM. The VM was deleted after its transcript and patch were saved."
                .into(),
            checkout: None,
            session_id: Some("ses_automation_vm_cleanup".into()),
            terminal: true,
            provider: AutomationProvider::Antigravity,
            target: ExecutionTarget::FreshVm,
            model: None,
            effort: None,
        },
        RunView {
            project: PROJECT.into(), timestamp_ms: super::now_ms()-7200000, read:true, archived:false, definition_id:"weekly-vm-cleanup".into(),
            id: "run-vm-failed".into(),
            name: "Nightly VM audit".into(),
            status: "failed".into(),
            detail: "The fresh VM stopped after changing two files. A bounded transcript and patch were saved locally before cleanup."
                .into(),
            checkout: None,
            session_id: Some("ses_automation_vm_failed".into()),
            terminal: true,
            provider: AutomationProvider::Codex,
            target: ExecutionTarget::FreshVm,
            model: None,
            effort: None,
        },
        RunView {
            project: PROJECT.into(), timestamp_ms: super::now_ms()-86400000, read:true, archived:false, definition_id:"nightly-audit".into(),
            id: "run-audit-ok".into(),
            name: "Nightly dependency audit".into(),
            status: "succeeded".into(),
            detail: "No dependency or security updates need attention.".into(),
            checkout: Some(PathBuf::from("/projects/caelum-automation-ok")),
            session_id: Some("ses_automation_audit_ok".into()),
            terminal: true,
            provider: AutomationProvider::Codex,
            target: ExecutionTarget::LocalWorktree,
            model: None,
            effort: None,
        },
    ];
    // Match AutomationService::snapshot: active work precedes finished runs.
    l.automations.runs.sort_by_key(|run| run.terminal);
}

fn open(l: &mut Live) {
    seed(l);
    crate::settings::open_to(l, crate::settings::Page::Automations);
    l.automations.inbox = false;
}

pub(crate) fn scene(state: &mut Workspace, name: &str) -> bool {
    let Some(l) = state.live.as_mut().filter(|l| l.fixture) else {
        return false;
    };
    match name {
        "automations-storage" => {
            open(l);
            let mut entries = Vec::new();
            for (id, size, skip) in [
                ("audit", 42, None),
                (
                    "older",
                    17,
                    Some("Contains changes, untracked or ignored files."),
                ),
            ] {
                let mut entry = caelum_core::automations::RetainedCheckout::default();
                entry.id = id.into();
                (entry.name, entry.definition) = if skip.is_some() {
                    ("Legacy audit".into(), "legacy-audit".into())
                } else {
                    ("Nightly dependency audit".into(), "nightly-audit".into())
                };
                entry.project = PROJECT.into();
                entry.root = format!("/tmp/caelum-automations/{id}/checkout").into();
                entry.bytes = Some(size << 20);
                entry.orphan = skip.is_some();
                entry.skip = skip.map(str::to_owned);
                entries.push(entry);
            }
            l.automations.storage.view.entries = entries.into();
            l.automations.storage.open = true;
        }
        "automations" => open(l),
        "automations-empty" => {
            open(l);
            l.automations.definitions.clear();
            l.automations.runs.clear();
        }
        "automations-editor" => {
            open(l);
            let mut editor = Editor::new();
            editor.trigger = TriggerKind::Cron;
            editor.name = TextEdit::new("Weekday dependency review");
            editor.prompt = TextEdit::new(
                "Review dependency updates, run the focused checks, and summarise anything that needs a human decision.",
            );
            l.automations.editor = Some(editor);
        }
        "automations-gate" => {
            open(l);
            l.automations.fixture = false;
            let mut editor = Editor::new();
            editor.name = TextEdit::new("Remote cleanup");
            editor.prompt = TextEdit::new("Clean the build cache on a new VM.");
            editor.target = ExecutionTarget::FreshVm;
            editor.provider = AutomationProvider::OpenCode;
            l.app.remote.inventory = None;
            l.app.remote.connection = caelum_core::remote::Connection::SignedOut;
            l.automations.editor = Some(editor);
        }
        "automations-attention" => {
            open(l);
            l.automations.inbox = true;
            let now = presentation::now() as i64;
            l.automations.definitions[0].next_due_ms = Some(now + 30 * 60_000);
        }
        "automations-artifact" => {
            seed(l);
            artifact_scene(state);
        }
        _ => return false,
    }
    true
}

fn artifact_scene(state: &mut Workspace) {
    use caelum_protocol::ProjectFileContent;

    let project = PROJECT.to_owned();
    let directory = "/tmp/caelum/automation-artifacts/run-vm-failed";
    let session = format!("{directory}/session.md");
    let patch = format!("{directory}/changes.patch");
    let transcript = "# Fresh VM automation\n\n\
        - Provider: Codex\n\
        - Execution: Fresh VM (deleted after capture)\n\
        - Status: failed\n\
        - Provider session: `ses_deleted` (the VM that hosted it was deleted)\n\
        - Patch: [changes.patch](changes.patch)\n\n\
        ## Prompt\n\n\
        Audit the nightly dependency updates and summarize every risky change.\n\n\
        ## Result\n\n\
        The provider stopped after editing two files. The bounded transcript and patch were saved before Boat deleted the VM.\n";
    let diff = "diff --git a/Cargo.lock b/Cargo.lock\n\
        index 1111111..2222222 100644\n\
        --- a/Cargo.lock\n\
        +++ b/Cargo.lock\n\
        @@ -1,3 +1,3 @@\n\
        -name = \"example\"\n\
        +name = \"example\"\n";
    let content = |path: &str, body: &str| ProjectFileContent {
        path: path.into(),
        content: body.into(),
        size_bytes: body.len() as u64,
        truncated: false,
    };
    {
        let l = state.live.as_mut().expect("live workspace");
        let checkout = l.app.services.checkouts.entry(project).or_default();
        checkout.tabs = vec![session.clone(), patch.clone()];
        checkout.selected_file = Some(session.clone());
        checkout
            .files
            .insert(session.clone(), content(&session, transcript));
        checkout.files.insert(patch.clone(), content(&patch, diff));
        l.panels.screen = Screen::Conversation;
        l.panels.inspector = Screen::Files;
        l.panels.set_overlay(None);
    }
    state.inspector.set_open(true);
}

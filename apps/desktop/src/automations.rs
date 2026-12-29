//! Project-scoped automation definitions and run history.
mod choices;
mod controls;
mod editor;
mod fixture;
mod form;
mod format;
mod inbox;
mod schedule;
pub(crate) mod storage;
mod templates;
#[cfg(test)]
mod tests;
mod view;

pub(crate) use fixture::scene;
pub use view::view;

use std::{path::Path, sync::Arc};

use caelum_core::{
    application::{Provider, Scope, presentation},
    automations::{
        AutomationProvider, AutomationService, AutomationView, ExecutionTarget, RunView,
    },
};
use rune::{Icon, Key, KeyEvent, Tx, Waker};
use rune_kit::Kit;

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    settings::{self, Page},
};

pub(crate) static SCHEDULE: Icon = Icon {
    name: "schedule",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M8 4.9V8l2.1 1.2" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/><path d="M2.4 2.4 4.2 4.2M13.6 2.4 11.8 4.2" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};

#[derive(Default)]
pub struct State {
    pub project: Option<String>,
    pub definitions: Vec<AutomationView>,
    pub runs: Vec<RunView>,
    pub editor: Option<form::Editor>,
    pub menu: Option<form::Menu>,
    pub pending_delete: Option<String>,
    pub error: Option<String>,
    service_error: Option<String>,
    pub form_error: Option<String>,
    pub revision: u64,
    pub inbox: bool,
    storage: storage::State,
    pub project_filter: Option<String>,
    pub definition_filter: Option<String>,
    pub status: Option<String>,
    expanded_run: Option<String>,
    draft_generation: u64,
    pub(crate) artifact_root: Option<std::path::PathBuf>,
    pub(crate) fixture: bool,
    service: Option<AutomationService>,
}

impl State {
    fn banner(&self) -> Option<&String> {
        self.error.as_ref().or(self.service_error.as_ref())
    }

    fn dismiss_error(&mut self) {
        if self.error.take().is_none() {
            self.take_service_error();
        }
    }

    fn take_service_error(&mut self) -> Option<String> {
        let error = self.service_error.take()?;
        if let Some(service) = &self.service {
            service.dismiss_error(&error);
        }
        Some(error)
    }

    pub fn attach(&mut self, wake: Waker) {
        if self.service.is_some() {
            return;
        }
        let service = AutomationService::open();
        let waker = wake.clone();
        service.set_waker(Arc::new(move || waker()));
        self.service = Some(service);

        self.revision = 0;
    }

    pub(crate) fn service(&self) -> Option<AutomationService> {
        self.service.clone()
    }

    pub fn definition(&self, id: &str) -> Option<&AutomationView> {
        self.definitions
            .iter()
            .find(|definition| definition.id == id)
    }

    fn reconcile_selection(&mut self) {
        if let Some(id) = &self.definition_filter
            && self.definition(id).is_none()
        {
            self.definition_filter = None;
        }
        if let Some(id) = &self.expanded_run
            && !self
                .runs
                .iter()
                .any(|r| &r.id == id && inbox::matches_status(r, self.status.as_deref()))
        {
            self.expanded_run = None;
        }
    }
}

pub(crate) fn sync(l: &mut Live) -> bool {
    let Some(service) = l.automations.service() else {
        return false;
    };
    let revision = service.revision();
    if l.automations.revision == revision {
        return false;
    }
    (l.automations.definitions, l.automations.runs) = service.snapshot();
    l.automations.storage.view = service.checkout_storage();
    l.automations.reconcile_selection();
    l.automations.service_error = service.error();
    l.automations.revision = revision;
    true
}

pub fn attention_count(l: &Live) -> usize {
    l.automations
        .runs
        .iter()
        .filter(|run| run.terminal && !run.read && !run.archived)
        .count()
}

pub(crate) fn active_root(l: &Live) -> Option<String> {
    l.app
        .active_project
        .as_deref()
        .map(|path| l.app.group_path(path).to_owned())
        .filter(|path| !path.is_empty())
}

pub(crate) fn active(s: &Workspace) -> bool {
    settings::is_open(s)
        && live(s).panels.settings_page == Page::Automations
        && live(s).panels.settings_search.text.trim().is_empty()
}

pub fn open(s: &mut Workspace, project: String) {
    open_active(s);
    let l = live_mut(s);
    let root = l.app.group_path(&project).to_owned();
    l.automations.project_filter = Some(root);
    l.automations.inbox = false;
}

pub fn open_active(s: &mut Workspace) {
    let l = live_mut(s);
    crate::context::close_live(l);
    settings::open_to(l, Page::Automations);
}

pub(crate) fn prepare(l: &mut Live) {
    l.automations.editor = None;
    l.automations.menu = None;
    l.automations.pending_delete = None;
    l.automations.form_error = None;
    l.automations.inbox = true;
    l.automations.storage.close();
    l.automations.project_filter = None;
    l.automations.definition_filter = None;
    l.automations.status = None;
    l.automations.expanded_run = None;
    l.refresh_installed_providers();
    l.schedule();
}

pub fn mark(s: &mut Workspace, id: &str, read: bool, archived: bool) {
    let state = &mut live_mut(s).automations;
    if let Some(service) = state.service() {
        service.mark(id, read, archived);
    } else if let Some(run) = state.runs.iter_mut().find(|r| r.id == id && r.terminal) {
        run.read = read;
        run.archived = archived;
        state.reconcile_selection();
    }
}

pub fn new(s: &mut Workspace) {
    let l = live_mut(s);
    l.automations.draft_generation += 1;
    l.automations.project = l
        .automations
        .project_filter
        .clone()
        .or_else(|| active_root(l))
        .or_else(|| {
            l.app
                .projects
                .iter()
                .find(|p| l.app.project_is_open(&p.path))
                .map(|p| p.path.clone())
        });
    l.automations.form_error = None;
    l.automations.menu = None;
    l.automations.pending_delete = None;
    l.automations.editor = Some(form::Editor::new());
}

pub fn edit(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let Some(definition) = l.automations.definition(id).cloned() else {
        return;
    };
    l.automations.draft_generation += 1;
    l.automations.form_error = None;
    l.automations.menu = None;
    l.automations.pending_delete = None;
    l.automations.inbox = false;
    l.automations.project = Some(definition.project.clone());
    l.automations.editor = Some(form::Editor::from_view(&definition));
}

fn on_key(s: &mut Workspace, event: &KeyEvent, tx: &mut Tx) -> bool {
    let state = &live(s).automations;
    if state.menu.is_some() {
        return false;
    }
    if state.editor.is_some() && event.is_command('s') && !event.mods.shift && !event.mods.alt {
        if !tx.key_repeat() {
            save(s, tx);
        }
        return true;
    }
    if event.key != Key::Escape || tx.key_repeat() {
        return false;
    }
    if state.editor.is_some() {
        cancel_editor(s, tx);
    } else if state.storage.reviewing {
        live_mut(s).automations.storage.reviewing = false;
    } else if state.pending_delete.is_some() {
        cancel_delete(s, tx);
    } else if state.inbox
        && let Some(id) = live_mut(s).automations.expanded_run.take()
    {
        tx.focus(format!("automation-details-{id}"), true);
    } else {
        return false;
    }
    true
}

fn cancel_editor(s: &mut Workspace, tx: &mut Tx) {
    let state = &mut live_mut(s).automations;
    if let Some(editor) = state.editor.take() {
        tx.focus(editor.return_to, tx.by_keys());
    }
    state.menu = None;
    state.form_error = None;
}

fn save(s: &mut Workspace, tx: &mut Tx) {
    let l = live_mut(s);
    let Some(editor) = l.automations.editor.as_ref() else {
        return;
    };
    let Some(project) = l.automations.project.clone() else {
        l.automations.form_error = Some("Select a project first.".into());
        return;
    };
    if let Some(barrier) = form::barrier(l, &project, editor) {
        // Availability changes while the editor is open. Render it from the
        // current connection rather than keeping an error after it recovers.
        l.automations.form_error = barrier.validation.then_some(barrier.message);
        return;
    }
    let id = editor.id.clone();
    let spec = editor.spec();
    let error = if let Some(service) = l.automations.service() {
        service.save(Path::new(&project), id.as_deref(), spec);
        sync(l);
        l.automations.take_service_error()
    } else if l.automations.fixture {
        // Exercise the store's validation without writing to a user's database.
        spec.validate().err()
    } else {
        l.automations.form_error = Some("Automations are unavailable.".into());
        return;
    };
    if let Some(error) = error {
        l.automations.form_error = Some(error);
        return;
    }
    l.automations.inbox = false;
    l.automations.storage.close();
    if l.automations
        .project_filter
        .as_ref()
        .is_some_and(|p| p != &project)
    {
        l.automations.project_filter = Some(project);
        l.automations.definition_filter = None;
        l.automations.expanded_run = None;
    }
    l.automations.editor = None;
    l.automations.menu = None;
    l.automations.form_error = None;
    let origin = id.map_or_else(
        || "automation-new".into(),
        |id| format!("automation-edit-{id}"),
    );
    tx.focus(origin, tx.by_keys());
}

pub fn pause(s: &mut Workspace, id: &str, paused: bool) {
    let l = live_mut(s);
    let Some(project) = l.automations.definition(id).map(|d| d.project.clone()) else {
        return;
    };
    let Some(service) = l.automations.service() else {
        return;
    };
    service.pause(Path::new(&project), id, paused);
    sync(l);
}

pub fn request_delete(s: &mut Workspace, id: String) {
    let state = &mut live_mut(s).automations;
    state.menu = None;
    state.pending_delete = Some(id);
}

fn cancel_delete(s: &mut Workspace, tx: &mut Tx) {
    if let Some(id) = live_mut(s).automations.pending_delete.take() {
        tx.focus(format!("automation-actions-{id}"), tx.by_keys());
    }
}

pub fn delete(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let Some(project) = l.automations.definition(id).map(|d| d.project.clone()) else {
        return;
    };
    let Some(service) = l.automations.service() else {
        return;
    };
    service.delete(Path::new(&project), id);
    l.automations.pending_delete = None;
    l.automations.editor = None;
    sync(l);
}

pub fn run_now(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let Some(project) = l.automations.definition(id).map(|d| d.project.clone()) else {
        return;
    };
    let Some(service) = l.automations.service() else {
        return;
    };
    service.run_now(Path::new(&project), id);
    sync(l);
    if l.automations.service_error.is_none() {
        l.automations.inbox = true;
        l.automations.expanded_run = None;
        l.automations.pending_delete = None;
        l.automations.definition_filter = Some(id.into());
        l.automations.status = None;
    }
    l.schedule();
}

fn open_run(s: &mut Workspace, run_id: &str) {
    let Some(run) = live(s)
        .automations
        .runs
        .iter()
        .find(|r| r.id == run_id)
        .cloned()
    else {
        return;
    };
    if run.target == ExecutionTarget::FreshVm {
        open_vm_artifact(s, run_id, run.project);
        if live(s).automations.error.is_none() && !run.read {
            mark(s, run_id, true, run.archived);
        }
        return;
    }
    if live(s).automations.storage.view.busy {
        live_mut(s).automations.error =
            Some("Wait for checkout storage to finish updating.".into());
        return;
    }
    if run.terminal && !run.read {
        mark(s, run_id, true, run.archived);
    }
    let l = live_mut(s);
    if let Some(checkout) = run.checkout.as_deref().and_then(|path| path.to_str()) {
        if let Some(session_id) = run.session_id {
            l.panels.clear_routes();
            let index = l.app.open_automation_session(
                run.project,
                checkout.into(),
                application_provider(run.provider),
                session_id,
                run.name,
            );
            l.sync_editors();
            l.panels.screen = Screen::Conversation;
            l.focus_session(index);
        } else if l.app.open_automation_checkout(run.project, checkout.into()) {
            show_run_checkout(l, checkout);
        } else {
            return;
        }
        crate::panels::show(s, Screen::Changes);
    }
}

// The inspector belongs to the visible draft. A result without a provider
// session can come from a different project than the one behind Settings.
fn show_run_checkout(l: &mut Live, project: &str) {
    l.panels.clear_routes();
    l.panels.screen = Screen::Conversation;
    if crate::checkouts::focused_project(l) != Some(project) {
        let scope = Scope {
            provider: l.app.project_default_provider(project),
            project: project.into(),
        };
        let index = l.app.new_thread(scope, None);
        l.sync_editors();
        l.focus_session(index);
    }
}

/// A completed fresh-VM run no longer has a live provider session. Open the
/// local transcript and saved patch that were captured before the VM was
/// deleted instead of resuming its session ID in an unrelated checkout.
fn open_vm_artifact(s: &mut Workspace, run_id: &str, project: String) {
    let l = live_mut(s);
    let artifact = match l.automations.artifact_root.as_deref() {
        Some(root) => caelum_core::automations::run_artifact_at(root, run_id),
        None => caelum_core::automations::run_artifact(run_id),
    };
    let Some(artifact) = artifact else {
        l.automations.error = Some(
            "No local transcript or patch was saved for this fresh-VM run. The VM and its provider session were already deleted."
                .into(),
        );
        return;
    };
    let selected = artifact
        .session
        .as_ref()
        .or(artifact.transcript.as_ref())
        .or(artifact.patch.as_ref())
        .cloned();
    let Some(selected) = selected else {
        l.automations.error = Some("The saved fresh-VM run artifact is empty.".into());
        return;
    };
    if !l.app.open_automation_artifact(project.clone()) {
        l.automations.error = Some("The automation run project is unavailable.".into());
        return;
    }
    show_run_checkout(l, &project);
    l.automations.error = None;
    if let Some(patch) = &artifact.patch {
        l.app.open_file(project.clone(), path_string(patch));
    }
    if artifact.session.is_some()
        && let Some(transcript) = &artifact.transcript
    {
        l.app.open_file(project.clone(), path_string(transcript));
    }
    l.app.open_file(project, path_string(&selected));
    l.focus();
    s.restore_docks();
    live_mut(s).panels.inspector = Screen::Files;
    s.inspector.set_open(true);
}

fn path_string(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(crate) fn run_tone(run: &RunView, k: &Kit) -> rune::Color {
    let status = run.status.to_ascii_lowercase();
    if status.contains("fail") || status.contains("error") {
        k.c.danger.fg
    } else if format::attention(run) {
        k.c.warning.fg
    } else if run.terminal {
        k.c.success.fg
    } else if status.contains("run") || status.contains("start") || status.contains("prepar") {
        k.c.text_accent
    } else {
        k.c.text_muted
    }
}

pub(crate) fn run_status(run: &RunView) -> String {
    let mut status = run.status.replace('_', " ");
    if let Some(first) = status.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    if status.trim().is_empty() {
        if run.terminal {
            "Finished".into()
        } else {
            "Running".into()
        }
    } else {
        status
    }
}

pub(crate) fn definition_due(definition: &AutomationView, now: i64) -> String {
    if definition.paused {
        return "Paused".into();
    }
    match &definition.spec.trigger {
        caelum_core::automations::Trigger::Manual => "Run on demand".into(),
        caelum_core::automations::Trigger::Cron(_) => definition
            .next_due_ms
            .map_or_else(|| "No upcoming run".into(), |due| format::due(now, due)),
        _ => "Waiting for event".into(),
    }
}

pub(crate) fn definition_due_help(definition: &AutomationView) -> Option<String> {
    definition.next_due_ms.map(format::utc).filter(|_| {
        !definition.paused
            && matches!(
                &definition.spec.trigger,
                caelum_core::automations::Trigger::Cron(_)
            )
    })
}

pub(crate) fn now_ms() -> i64 {
    presentation::now().min(i64::MAX as u64) as i64
}

pub(crate) fn application_provider(provider: AutomationProvider) -> Provider {
    match provider {
        AutomationProvider::Codex => Provider::Codex,
        AutomationProvider::OpenCode => Provider::OpenCode,
        AutomationProvider::Antigravity => Provider::Antigravity,
    }
}

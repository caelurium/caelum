//! Rune adapter: editors and disclosure state stay here; application requests,
//! provider activity and history reconciliation live in caelum-core.

mod appearance;
mod approval_rules;
pub(crate) use approval_rules::{
    approval_detail, background as background_approval, open as open_rules, view as rules_view,
};
mod attention;
pub(crate) mod catchup;
mod composer;
mod events;
mod heading;
mod menus;
mod navigation;
mod patches;
mod poll;
#[cfg(test)]
mod polling_tests;
mod reading;
pub(crate) mod rows_cache;
mod runtime;
mod sidebar;
pub(crate) mod spend;
pub(crate) mod transcript;

pub use composer::composer;
pub(crate) use heading::{browse_button, heading, session_badges, session_heading};
pub(crate) use menus::archive_disabled;
pub use menus::{delete_confirmation, new_general_session, overlays};
pub(crate) use reading::{Bookmark, wrap_with_jump};
pub use runtime::setup;
pub(crate) use sidebar::SESSION_ROW_HEIGHT;
pub use sidebar::on_key as sidebar_key;
pub(crate) use sidebar::open_section;
pub(crate) use sidebar::select as select_session;
pub(crate) use sidebar::select_history;
pub use sidebar::sidebar;
pub use transcript::transcript;
pub use transcript::transcript_for;

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
};

use caelum_core::application::{
    Event, Reply, Runtime, SessionKey, TaskReply, Workspace as Application,
};
use rune::{FileDialogOptions, TextEdit, Tx, Waker};

use crate::Workspace;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ProviderProbe {
    #[default]
    Frame,
    Pending,
    Requested,
}

pub struct Live {
    pub(crate) native: crate::remote::native::Connections,
    pub latency: crate::latency::State,
    pub feed: sidebar::State,
    pub spend: spend::State,
    pub context: crate::context::State,
    pub checkouts: crate::checkouts::State,
    pub completion: crate::completion::Menu,
    pub composer: crate::composer::State,
    pub home: crate::home::State,
    pub overview: crate::overview::State,
    pub remote: crate::remote::State,
    pub runner: crate::runner::State,
    pub split: crate::split::SplitLayout,
    pub subagents: crate::subagents::State,
    pub automations: crate::automations::State,
    pub window_width: Cell<f32>,
    pub commands: crate::commands::State,
    pub models: crate::models::Picker,
    pub notifications: crate::notifications::State,
    pub(crate) diagrams: crate::diagrams::State,
    pub media: crate::media::State,
    last_image_commit: u64,
    pub updates: crate::updates::Lifecycle,
    provider_probe: Cell<ProviderProbe>,
    pub app: Application,
    pub drafts: Vec<TextEdit>,
    pub tabs: crate::ui::tabs::State,
    pub panels: crate::panels::Panels,
    pub task_rail: crate::panels::TaskRailState,
    pub forms: crate::questions::Forms,
    pub evaluation: bool,
    pub fixture: bool,
    evaluation_ticks: usize,
    runtime: Option<Runtime>,
    store_lock: Option<caelum_core::application::StoreLock>,
    api: Option<caelum_api::Server>,
    pub(crate) expanded: HashSet<(usize, String)>,
    pub(crate) collapsed_patches: HashSet<(usize, String)>,
    visible_entries: HashSet<(usize, String)>,
    secondary_visible_entries: HashSet<(usize, String)>,
    pub current_prompt: Option<String>,
    pub(crate) secondary_prompt: Option<(usize, String)>,
    pub(crate) patches: HashMap<(usize, String), crate::code_view::Document>,
    patch_inputs: patches::Inputs,
    pub(crate) caches: rows_cache::Caches,
    pub attach_menu: Option<usize>,
    rules_owner: Option<SessionKey>,
    delete_confirmation: Option<usize>,
    pub(crate) open_shells: HashMap<SessionKey, crate::shells::Open>,
    pub(crate) expanded_tasks: HashSet<SessionKey>,
    pub focus_key: Option<String>,
    focus_observation: Cell<Option<(u64, bool)>>,
    pub archive_hovered: bool,
    reading: Vec<reading::Place>,
    pub(crate) catchup: catchup::State,
    density_applied: caelum_core::application::TranscriptDensity,
    density_reanchor: bool,
    density_hidden: bool,
    density_anchor: std::cell::RefCell<Vec<reading::Bookmark>>,
    reading_anchor: std::cell::RefCell<Vec<reading::Bookmark>>,
    scroll_frames: [std::cell::RefCell<Option<std::rc::Rc<reading::ScrollFrame>>>; 2],
    fonts_applied: Option<(String, String)>,
    last_selected: Option<usize>,
    last_secondary: Option<usize>,
    history_lengths: Vec<usize>,
    last_screen: crate::panels::Screen,
    last_completion: Option<(String, String)>,
    review_refresh: Option<((String, String), std::time::Instant)>,
    shell_refresh: Option<std::time::Instant>,
    shell_list_refresh: Option<std::time::Instant>,
    pub(crate) clock: f64,
    wake: Option<Waker>,
}

impl Live {
    pub fn new(project: Option<String>) -> Self {
        let mut app = Application::default();
        if let Some(project) = project {
            app.open_project(project);
        }
        Self {
            native: Default::default(),
            latency: Default::default(),
            feed: Default::default(),
            spend: Default::default(),
            context: Default::default(),
            checkouts: Default::default(),
            completion: Default::default(),
            composer: Default::default(),
            home: Default::default(),
            overview: Default::default(),
            remote: Default::default(),
            runner: Default::default(),
            split: Default::default(),
            subagents: Default::default(),
            automations: Default::default(),
            window_width: Cell::new(1280.0),
            commands: Default::default(),
            models: Default::default(),
            notifications: Default::default(),
            diagrams: Default::default(),
            media: Default::default(),
            last_image_commit: 0,
            updates: Default::default(),
            provider_probe: Cell::new(ProviderProbe::Frame),
            app,
            drafts: Vec::new(),
            tabs: Default::default(),
            panels: Default::default(),
            task_rail: Default::default(),
            forms: Default::default(),
            evaluation: false,
            fixture: false,
            evaluation_ticks: 0,
            runtime: None,
            store_lock: None,
            api: None,
            expanded: HashSet::new(),
            collapsed_patches: Default::default(),
            visible_entries: Default::default(),
            secondary_visible_entries: Default::default(),
            current_prompt: None,
            secondary_prompt: None,
            patches: Default::default(),
            patch_inputs: Default::default(),
            caches: Default::default(),
            attach_menu: None,
            rules_owner: None,
            delete_confirmation: None,
            open_shells: Default::default(),
            expanded_tasks: Default::default(),
            focus_key: None,
            focus_observation: Cell::new(None),
            archive_hovered: false,
            reading: Vec::new(),
            catchup: Default::default(),
            density_applied: caelum_core::application::TranscriptDensity::Comfortable,
            density_reanchor: false,
            density_hidden: false,
            density_anchor: Default::default(),
            reading_anchor: Default::default(),
            scroll_frames: Default::default(),
            fonts_applied: None,
            last_selected: None,
            last_secondary: None,
            history_lengths: Vec::new(),
            last_screen: crate::panels::Screen::Conversation,
            last_completion: None,
            review_refresh: None,
            shell_refresh: None,
            shell_list_refresh: None,
            clock: 0.0,
            wake: None,
        }
    }

    pub(crate) fn sync_editors(&mut self) {
        while self.drafts.len() < self.app.sessions.len() {
            let session = &self.app.sessions[self.drafts.len()];
            self.drafts.push(TextEdit::new(&session.draft));
            self.composer.editors.push(Default::default());
            self.commands
                .previous_drafts
                .push(TextEdit::new(&session.draft));
            self.reading.push(reading::Place::new(session.reading));
        }
    }

    pub(crate) fn terminal_unobscured(&self) -> bool {
        self.panels.overlay().is_none()
            && self.delete_confirmation.is_none()
            && self.app.worktree_discard().is_none()
            && self.attach_menu.is_none()
            && !self.models.is_open()
            && !crate::context::is_open_in(self)
    }

    pub fn focus(&mut self) {
        if self.panels.screen == crate::panels::Screen::Remote {
            crate::remote::focus(self);
            return;
        }
        if self.panels.screen == crate::panels::Screen::Home {
            self.home.editor.focused = true;
            return;
        }
        self.overview.search.focused = crate::overview::active(self);
        if self.overview.search.focused {
            return;
        }
        if crate::questions::focus(self) {
            return;
        }
        if let Some(index) = crate::split::composer_target(self).or(self.app.selected) {
            let side = self.commands.side_editors.contains_key(&index);
            for (i, draft) in self.drafts.iter_mut().enumerate() {
                draft.focused = i == index && !side;
            }
            for (&i, editor) in &mut self.commands.side_editors {
                editor.focused = i == index && self.app.sessions[i].side_exchange().is_none();
            }
        }
    }

    pub(crate) fn archive(&mut self, index: usize, archived: bool) {
        let selected = self.app.selected;
        self.app.archive(index, archived);

        self.sync_editors();
        self.panels.set_overlay(None);
        crate::context::close_live(self);
        if self.app.selected != selected || (!archived && !self.app.sessions[index].archived()) {
            self.panels.archived = false;
            self.panels.screen = crate::panels::Screen::Conversation;
            self.focus();
        }
    }

    pub(crate) fn request_delete_session(&mut self, index: usize) {
        if self.app.sessions.get(index).is_some_and(|session| {
            session.archived() && !session.forgotten() && !archive_disabled(self, index)
        }) {
            crate::context::close_live(self);
            self.delete_confirmation = Some(index);
        }
    }

    pub(crate) fn confirm_delete_session(&mut self, index: usize) {
        if self.delete_confirmation.take() == Some(index) {
            let selected = self.app.selected;
            self.app.delete_archived_session(index);
            self.sync_editors();
            if self.app.selected != selected {
                self.panels.archived = false;
                self.panels.screen = crate::panels::Screen::Conversation;
                self.focus();
            }
        }
    }

    pub(crate) fn cancel_delete_session(&mut self) {
        self.delete_confirmation = None;
        self.focus();
    }

    pub(crate) fn close_project(&mut self, project: &str) {
        self.panels.remember(&mut self.app);
        for (index, editor) in self.drafts.iter().enumerate() {
            self.app.sessions[index].draft.clone_from(&editor.text);
        }
        let selected = self.app.selected;
        let review = self.panels.screen == crate::panels::Screen::Review
            && self
                .panels
                .review
                .as_ref()
                .is_some_and(|(p, _)| self.app.group_path(p) == self.app.group_path(project));
        // Prefer the conversation already beside the closing project to
        // whichever project happens to be next in sidebar order.
        if let Some(index) = selected
            && !self.app.sessions[index].unbound
            && self.app.group_path(&self.app.sessions[index].scope.project)
                == self.app.group_path(project)
            && let Some(other) = self.secondary_session()
            && self.app.group_path(&self.app.sessions[other].scope.project)
                != self.app.group_path(project)
        {
            self.app.select(other);
        }
        self.app.close_project(project);
        self.sync_editors();
        crate::context::close_live(self);
        if (selected != self.app.selected || review)
            && !matches!(
                self.panels.screen,
                crate::panels::Screen::Home
                    | crate::panels::Screen::Overview
                    | crate::panels::Screen::Automations
            )
        {
            self.panels.screen = crate::panels::Screen::Conversation;
            self.panels.set_overlay(None);
            self.panels.archived = false;
            self.models = Default::default();
        }
    }

    pub(crate) fn apply(&mut self, event: Event) {
        crate::commands::rename::apply(self, &event);
        crate::remote::login::events(self, std::slice::from_ref(&event));
        self.forms.apply(&event);
        let questions_changed = matches!(&event, Event::Questions(_));
        let shell_output = matches!(
            &event,
            Event::Completed(_, Ok(Reply::Task(TaskReply::Shell(_))))
        );
        let selected = self.app.selected;
        let was_archived = selected.is_some_and(|i| self.app.sessions[i].archived());
        let restoring = matches!(&event, Event::Completed(_, Ok(Reply::Snapshot(_))));

        let branch = crate::commands::before_history_result(self, &event);
        if !self.panels.has_route(crate::panels::Screen::VmSetup) {
            crate::remote::close_setup(self);
        }
        crate::worktree::discard_stale(self);
        let worktree = crate::worktree::Completion::capture(self, &event);
        self.app.apply(event);
        if restoring {
            self.tabs.restore(&self.app);
        }
        if shell_output {
            crate::shells::remember_tails(self);
        }
        self.sync_editors();
        if let Some(worktree) = worktree {
            worktree.reveal(self);
        }
        crate::commands::after_history_result(self, branch);
        if restoring && self.home.editor.text != self.app.home.draft.text {
            self.home.editor.replace_text(&self.app.home.draft.text);
        }
        if questions_changed {
            self.forms.sync(&self.app.questions);
        }
        let composer_owner = crate::split::composer_target(self);
        for (index, session) in self.app.sessions.iter_mut().enumerate() {
            if let Some(range) = session.take_replaced_paste() {
                crate::composer::edit_span(&mut self.drafts[index], range, "");
                self.commands.previous_drafts[index].clone_from(&self.drafts[index]);
            }
            if let Some(caret) = session.completion_caret.take() {
                self.drafts[index].replace_text(&session.draft);
                self.drafts[index].set_caret(caret);
                if !session.draft.starts_with('/') {
                    self.commands.previous_drafts[index].clone_from(&self.drafts[index]);
                }
                self.drafts[index].focused = composer_owner == Some(index);
            }
            if let Some(caret) = session.side_completion_caret.take()
                && let Some(editor) = self.commands.side_editors.get_mut(&index)
            {
                editor.replace_text(&session.side_draft);
                editor.set_caret(caret);
            }
        }
        if !matches!(
            self.panels.screen,
            crate::panels::Screen::Home
                | crate::panels::Screen::Overview
                | crate::panels::Screen::Automations
        ) && (self.app.selected != selected
            || (was_archived
                && self
                    .app
                    .selected
                    .is_some_and(|i| !self.app.sessions[i].archived())))
        {
            if crate::palette::destinations::shown(self)
                || matches!(
                    self.panels.overlay(),
                    Some(crate::panels::Screen::Worktrees)
                )
            {
                self.panels.clear_routes();
                self.panels.set_overlay(None);
                self.panels.worktree_form = None;
            }
            self.panels.archived = false;
            self.panels.screen = crate::panels::Screen::Conversation;
            self.focus();
        }
    }

    pub fn working(&self) -> bool {
        if self.panels.screen == crate::panels::Screen::Remote {
            return self
                .app
                .remote
                .saved
                .selected
                .as_ref()
                .is_some_and(|id| self.app.remote_turn_active(id));
        }
        crate::split::composer_target(self).is_some_and(|index| self.app.sessions[index].working())
    }

    pub fn stop(&mut self) {
        self.schedule();
        if self.panels.screen == crate::panels::Screen::Remote {
            if let Some(id) = self.app.remote.saved.selected.clone() {
                self.app.interrupt_remote(&id);
            }
            return;
        }
        if let Some(index) = crate::split::composer_target(self) {
            self.app.cancel(index);
        }
    }

    pub fn send(&mut self, tx: &mut Tx) {
        if let Some(index) = crate::split::composer_target(self) {
            self.send_to(index, tx);
        }
    }

    pub fn send_to(&mut self, index: usize, tx: &mut Tx) {
        if !crate::remote::native::ready(self)
            || index >= self.drafts.len()
            || crate::composer::voice::busy(self)
        {
            return;
        }
        let trace = self.latency.begin("send");
        self.latency.track(trace, Some(index), false);
        self.schedule();
        if self.app.send(index, self.drafts[index].text.clone()) {
            crate::composer::voice::sent(self, crate::composer::chrome::Draft::Session(index));
            self.drafts[index].clear();
            self.commands.previous_drafts[index].clear();
            self.drafts[index].focused = true;
            let is_split =
                self.secondary_session() == Some(index) && self.app.selected != Some(index);
            let key = if is_split {
                format!("split-transcript-{index}")
            } else {
                format!("live-transcript-{index}")
            };
            tx.scroll_to_bottom(key);
        }
    }

    pub(crate) fn refresh_installed_providers(&mut self) {
        if self.runtime.is_some() {
            self.app
                .task(caelum_core::application::Task::InstalledProviders);
        }
    }
}

pub(crate) fn live(s: &Workspace) -> &Live {
    s.live.as_ref().expect("live workspace")
}
pub(crate) fn live_mut(s: &mut Workspace) -> &mut Live {
    let live = s.live.as_mut().expect("live workspace");

    live.schedule();
    live
}

pub fn open_project(s: &mut Workspace, tx: &mut Tx) {
    if crate::home::is_home(s) {
        crate::home::open_project(s, tx);
        return;
    }
    let l = live(s);
    let launcher = crate::palette::destinations::shown(l).then(|| {
        (
            l.panels.palette_id(),
            l.panels.launch_provider,
            l.app.selected,
        )
    });
    tx.open_folder(
        FileDialogOptions {
            title: "Open a project".into(),
            ..Default::default()
        },
        move |s: &mut Workspace, result, _| match result {
            Ok(Some(path)) => {
                let l = live_mut(s);
                if let Some((id, provider, selected)) = launcher {
                    if l.panels.palette_id() != id || l.app.selected != selected {
                        return;
                    }
                    l.panels.set_overlay(None);
                    l.app
                        .launch_project(path.to_string_lossy().into_owned(), provider);
                } else {
                    l.app.open_project(path.to_string_lossy().into_owned());
                }
                l.panels.screen = crate::panels::Screen::Conversation;
            }
            Ok(None) => {}
            Err(error) => live_mut(s).app.error = Some(error.to_string()),
        },
    );
}

/// Rune's Tx exposes focus only during key handlers. Read the presented focus after
/// navigation (including Tab, pointer and accessibility moves), never from a timer.
pub fn presented_focus(rt: &rune::Runtime<Workspace>) -> Option<Option<String>> {
    let l = rt.state.live.as_ref()?;

    let observation = (rt.stats.commits, rt.has_focus());
    if l.focus_observation.replace(Some(observation)) == Some(observation) {
        return None;
    }
    let focused = rt.presented_focus_key();
    (l.focus_key.as_deref() != focused).then(|| focused.map(str::to_owned))
}

pub fn frame_drawn(rt: &rune::Runtime<Workspace>) {
    rt.state
        .performance
        .drawn(rt.stats.commits, rt.stats.layout_nodes);
    crate::latency::drawn(rt);
    crate::updates::drawn(rt);
    if let Some(live) = &rt.state.live
        && !live.fixture
        && !live.evaluation
        && live.provider_probe.get() == ProviderProbe::Frame
        && let Some(handle) = &rt.state.handle
    {
        live.provider_probe.set(ProviderProbe::Pending);
        handle.update(|_, _| {});
    }
    if let Some(focused) = presented_focus(rt)
        && let Some(handle) = &rt.state.handle
    {
        handle.update(move |s, _| {
            live_mut(s).focus_key = focused;
        });
    }
}

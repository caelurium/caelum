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
pub(crate) mod recovery;
pub(crate) mod rows_cache;
mod runtime;
pub(crate) mod selection;
mod sidebar;
pub(crate) mod spend;
pub(crate) mod transcript;

pub use composer::composer;
pub(crate) use heading::{heading, session_badges, session_heading};
pub(crate) use menus::archive_disabled;
pub use menus::{delete_confirmation, new_general_session, overlays};
pub(crate) use navigation::select_feed;
pub(crate) use reading::{Bookmark, Place, ScrollFrame, jump_button};
pub use runtime::setup;
pub(crate) use sidebar::SESSION_ROW_HEIGHT;
pub(crate) use sidebar::age as short_age;
pub(crate) use sidebar::decode_project_icon;
pub use sidebar::on_key as sidebar_key;
pub(crate) use sidebar::open_section;
pub(crate) use sidebar::select as select_session;
pub(crate) use sidebar::select_history;
pub use sidebar::sidebar;
pub use transcript::transcript;
pub use transcript::transcript_for;

use std::{
    cell::{Cell, RefCell},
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
    selection: RefCell<Option<selection::Popover>>,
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
    pub(crate) recovery: Option<recovery::State>,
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
    scroll_frames: [reading::FrameSlot; 2],
    fonts_applied: Option<(String, String)>,
    last_selected: Option<usize>,
    last_secondary: Option<usize>,
    history_lengths: Vec<usize>,
    last_screen: crate::panels::Screen,
    last_completion: Option<(String, String)>,
    review_refresh: Option<((String, String), f64)>,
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
            selection: Default::default(),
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
            recovery: None,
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

    pub(crate) fn toggle_peaceful_mode(&mut self) {
        self.app.preferences.peaceful_mode = !self.app.preferences.peaceful_mode;
        self.focus();
    }

    pub fn focus(&mut self) {
        use crate::composer::chrome::Draft;
        let owner = Draft::current(self);
        for draft in self.composer.threads.values_mut() {
            draft.text.focused = false;
        }
        if let Some(draft @ (Draft::Home(_) | Draft::Boat(..))) = owner {
            if let Some(editor) = draft.text_mut(self) {
                editor.focused = true;
            }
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
                crate::panels::Screen::Home | crate::panels::Screen::Overview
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
        let recovered =
            matches!(&event, Event::Completed(_, Ok(Reply::Snapshot(Some(s)))) if s.recovered);

        let branch = crate::commands::before_history_result(self, &event);
        if !self.panels.has_route(crate::panels::Screen::VmSetup) {
            crate::remote::close_setup(self);
        }
        crate::worktree::discard_stale(self);
        let worktree = crate::worktree::Completion::capture(self, &event);
        let sync_directory = matches!(
            &event,
            Event::Completed(_, Ok(Reply::Task(TaskReply::Preferences(_))))
        ) && self.panels.directory_loaded
            && self.panels.directory.text == self.app.preferences.worktree_directory;
        self.app.apply(event);
        if sync_directory && self.panels.directory.text != self.app.preferences.worktree_directory {
            self.panels
                .directory
                .replace_text(self.app.preferences.worktree_directory.clone());
        }
        if restoring {
            self.tabs.restore(&self.app);
            if !recovered
                && self.app.restored()
                && let Some(wake) = self.waker()
            {
                self.automations.attach(wake);
            }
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
            crate::panels::Screen::Home | crate::panels::Screen::Overview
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
        self.focused_session()
            .is_some_and(|owner| owner.working(&self.app))
    }

    pub fn stop(&mut self) {
        self.schedule();
        if let Some(owner) = self.focused_session() {
            owner.cancel(&mut self.app);
        }
    }

    pub fn send(&mut self, tx: &mut Tx) {
        use crate::composer::chrome::Draft;
        use caelum_core::application::FeedSession;
        let Some(owner) = self.focused_session() else {
            return;
        };
        if crate::composer::voice::busy(self) {
            return;
        }
        let (draft, key, slot) = match &owner {
            FeedSession::Local(index) => {
                if !crate::remote::native::ready(self) || *index >= self.drafts.len() {
                    return;
                }
                let split =
                    self.secondary_session() == Some(*index) && self.app.selected != Some(*index);
                let prefix = if split { "split" } else { "live" };
                (
                    Draft::Session(*index),
                    format!("{prefix}-transcript-{index}"),
                    Some(*index),
                )
            }
            FeedSession::Vm(link) => {
                if !crate::remote::has_draft(self) {
                    return;
                }
                (
                    Draft::Boat(link.checkout.clone(), link.thread.clone()),
                    format!("remote-transcript-{}", link.thread),
                    None,
                )
            }
        };
        let trace = self.latency.begin("send");
        self.latency.track(trace, slot, false);
        self.schedule();
        let Some(text) = draft.text(self).map(|d| d.text.clone()) else {
            return;
        };
        match owner.submit(&mut self.app, &text) {
            Ok(true) => {
                crate::composer::voice::sent(self, draft.clone());
                if let Some(editor) = draft.text_mut(self) {
                    editor.clear();
                    editor.focused = true;
                }
                match owner {
                    FeedSession::Local(i) => self.commands.previous_drafts[i].clear(),
                    FeedSession::Vm(link) => crate::remote::draft_changed(self, &link.thread),
                }
                tx.scroll_to_bottom(key);
            }
            Err(error) => crate::remote::draft_error(self, &owner, error),
            Ok(false) => {}
        }
    }

    pub fn send_now(&mut self, index: usize, tx: &mut Tx) {
        use crate::composer::chrome::Draft;
        if crate::composer::voice::busy(self)
            || !crate::remote::native::ready(self)
            || index >= self.drafts.len()
        {
            return;
        }
        let split = self.secondary_session() == Some(index) && self.app.selected != Some(index);
        let prefix = if split { "split" } else { "live" };
        let key = format!("{prefix}-transcript-{index}");
        let trace = self.latency.begin("send");
        self.latency.track(trace, Some(index), false);
        self.schedule();
        let text = self.drafts[index].text.clone();
        if self.app.send_now(index, text) {
            crate::composer::voice::sent(self, Draft::Session(index));
            self.drafts[index].clear();
            self.drafts[index].focused = true;
            self.commands.previous_drafts[index].clear();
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
    let destination =
        crate::palette::destinations::shown(l).then(|| (l.panels.palette_id(), l.app.selected));
    let provider = (destination.is_some() && !crate::palette::destinations::picker_shown(l))
        .then_some(l.panels.launch_provider);
    tx.open_folder(
        FileDialogOptions {
            title: "Open a project".into(),
            ..Default::default()
        },
        move |s: &mut Workspace, result, _| match result {
            Ok(Some(path)) => {
                let l = live_mut(s);
                if let Some((id, selected)) = destination {
                    if l.panels.palette_id() != id || l.app.selected != selected {
                        return;
                    }
                    l.panels.set_overlay(None);
                }
                let path = path.to_string_lossy().into_owned();
                if let Some(provider) = provider {
                    l.app.launch_project(path, provider);
                } else {
                    l.app.open_project(path);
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

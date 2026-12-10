//! Rune adapter: editors and disclosure state stay here; application requests,
//! provider activity and history reconciliation live in caelum-core.

mod approval_rules;
pub(crate) use approval_rules::{approval_detail, open as open_rules, view as rules_view};
mod attention;
mod composer;
mod events;
mod heading;
mod menus;
mod patches;
#[cfg(test)]
mod polling_tests;
mod reading;
pub(crate) mod rows_cache;
mod runtime;
mod sidebar;
mod transcript;

pub use composer::composer;
pub(crate) use heading::{heading, session_heading};
pub(crate) use menus::archive_disabled;
pub use menus::{close_session_menu, delete_confirmation, new_general_session, overlays};
pub(crate) use reading::Bookmark;
pub use runtime::setup;
pub(crate) use sidebar::SESSION_ROW_HEIGHT;
pub use sidebar::on_key as sidebar_key;
pub(crate) use sidebar::select as select_session;
pub use sidebar::sidebar;
pub use transcript::transcript;
pub use transcript::transcript_for;

use std::{cell::Cell, collections::HashSet};

use caelum_core::application::{Event, Runtime, Scope, Workspace as Application};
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
    pub window_width: Cell<f32>,
    pub commands: crate::commands::State,
    pub models: crate::models::Picker,
    pub notifications: crate::notifications::State,
    pub(crate) diagrams: crate::diagrams::State,
    pub media: crate::media::State,
    pub updates: crate::updates::Lifecycle,
    provider_probe: Cell<ProviderProbe>,
    pub app: Application,
    pub drafts: Vec<TextEdit>,
    pub panels: crate::panels::Panels,
    pub task_rail: crate::panels::TaskRailState,
    pub forms: crate::questions::Forms,
    pub evaluation: bool,
    pub fixture: bool,
    evaluation_ticks: usize,
    runtime: Option<Runtime>,
    store_lock: Option<caelum_core::application::StoreLock>,
    pub(crate) expanded: HashSet<(usize, String)>,
    pub(crate) collapsed_patches: HashSet<(usize, String)>,
    visible_entries: HashSet<(usize, String)>,
    pub current_prompt: Option<String>,
    pub(crate) secondary_prompt: Option<(usize, String)>,
    pub(crate) patches: std::collections::HashMap<(usize, String), crate::code_view::Document>,
    patch_inputs: patches::Inputs,
    pub(crate) caches: rows_cache::Caches,
    pub(crate) menu: Option<(&'static str, usize)>,
    pub session_menu: Option<usize>,
    pub attach_menu: Option<usize>,
    rules_owner: Option<caelum_core::application::SessionKey>,
    delete_confirmation: Option<usize>,
    pub shell_panel: Option<crate::shells::Panel>,
    pub(crate) collapsed_shells: HashSet<usize>,
    pub focus_key: Option<String>,
    focus_observation: Cell<Option<(u64, bool)>>,
    pub archive_hovered: bool,
    reading: Vec<reading::Place>,
    last_selected: Option<usize>,
    history_lengths: Vec<usize>,
    last_screen: crate::panels::Screen,
    last_completion: Option<(String, String)>,
    review_refresh: Option<((String, String), std::time::Instant)>,
    shell_refresh: Option<std::time::Instant>,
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
            window_width: Cell::new(1280.0),
            commands: Default::default(),
            models: Default::default(),
            notifications: Default::default(),
            diagrams: Default::default(),
            media: Default::default(),
            updates: Default::default(),
            provider_probe: Cell::new(ProviderProbe::Frame),
            app,
            drafts: Vec::new(),
            panels: Default::default(),
            task_rail: Default::default(),
            forms: Default::default(),
            evaluation: false,
            fixture: false,
            evaluation_ticks: 0,
            runtime: None,
            store_lock: None,
            expanded: HashSet::new(),
            collapsed_patches: Default::default(),
            visible_entries: Default::default(),
            current_prompt: None,
            secondary_prompt: None,
            patches: Default::default(),
            patch_inputs: Default::default(),
            caches: Default::default(),
            menu: None,
            session_menu: None,
            attach_menu: None,
            rules_owner: None,
            delete_confirmation: None,
            shell_panel: None,
            collapsed_shells: Default::default(),
            focus_key: None,
            focus_observation: Cell::new(None),
            archive_hovered: false,
            reading: Vec::new(),
            last_selected: None,
            history_lengths: Vec::new(),
            last_screen: crate::panels::Screen::Conversation,
            last_completion: None,
            review_refresh: None,
            shell_refresh: None,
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

    pub fn new_session(&mut self) {
        self.schedule();
        self.reveal_new_session();
        let Some(project) = crate::checkouts::navigation_path(self).map(str::to_owned) else {
            crate::palette::destinations::open(self);
            return;
        };
        if let Some(id) = caelum_core::remote::native::lane(&project) {
            crate::remote::native::open(self, id, caelum_core::remote::native::SessionIntent::New);
            return;
        }
        let provider = self.app.preferences.default_provider;
        let index = self.app.project_draft(Scope { project, provider });
        self.sync_editors();
        self.drafts[index].focused = true;
        self.menu = None;
        self.panels.screen = crate::panels::Screen::Conversation;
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
        if self.panels.screen == crate::panels::Screen::Overview {
            self.overview.search.focused = true;
            return;
        }
        if crate::questions::focus(self) {
            return;
        }
        if let Some(index) = crate::split::composer_target(self).or(self.app.selected) {
            for (i, draft) in self.drafts.iter_mut().enumerate() {
                draft.focused = i == index;
            }
        }
    }

    pub(crate) fn archive(&mut self, index: usize, archived: bool) {
        let selected = self.app.selected;
        self.app.archive(index, archived);

        self.sync_editors();
        self.menu = None;
        self.panels.set_overlay(None);
        self.session_menu = None;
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
            self.menu = None;
            self.session_menu = None;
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
        self.app.close_project(project);
        self.sync_editors();
        self.session_menu = None;
        self.menu = None;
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
            if let Some(owner) = self.commands.side_owner.take() {
                self.app.dismiss_side_question(owner);
            }
        }
    }

    pub(crate) fn apply(&mut self, event: Event) {
        crate::commands::rename::apply(self, &event);
        self.forms.apply(&event);
        let questions_changed = matches!(&event, Event::Questions(_));
        if self.panels.overlay() == Some(crate::panels::Screen::Shells)
            && let Some(panel) = &mut self.shell_panel
        {
            panel.sync(&self.app);
        }
        let selected = self.app.selected;
        let was_archived = selected.is_some_and(|i| self.app.sessions[i].archived());
        let restoring = matches!(
            &event,
            Event::Completed(_, Ok(caelum_core::application::Reply::Snapshot(_)))
        );

        let branch = crate::commands::before_history_result(self, &event);
        if !self.panels.has_route(crate::panels::Screen::VmSetup) {
            crate::remote::close_setup(self);
        }
        crate::worktree::discard_stale(self);
        let worktree = crate::worktree::Completion::capture(self, &event);
        self.app.apply(event);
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
                && self.commands.side_owner == Some(index)
            {
                self.commands.side_editor.replace_text(&session.side_draft);
                self.commands.side_editor.set_caret(caret);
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
        if self.panels.screen == crate::panels::Screen::Remote {
            return self
                .app
                .remote
                .saved
                .selected
                .as_ref()
                .and_then(|id| self.app.remote.saved.checkouts.get(id))
                .is_some_and(|c| c.thread.turn().run().is_some());
        }
        self.panels.screen == crate::panels::Screen::Conversation
            && self
                .app
                .selected
                .is_some_and(|index| self.app.sessions[index].working())
    }

    pub fn stop(&mut self) {
        self.schedule();
        if self.panels.screen == crate::panels::Screen::Remote {
            if let Some(id) = self.app.remote.saved.selected.clone() {
                self.app.interrupt_remote(&id);
            }
            return;
        }
        if let Some(index) = self.app.selected {
            self.app.cancel(index);
        }
    }

    pub fn send(&mut self, tx: &mut Tx) {
        if let Some(index) = crate::split::composer_target(self) {
            self.send_to(index, tx);
        }
    }

    pub fn send_to(&mut self, index: usize, tx: &mut Tx) {
        if !crate::remote::native::ready(self) || index >= self.drafts.len() {
            return;
        }
        let trace = self.latency.begin("send");
        self.latency.track(trace, Some(index), false);
        self.schedule();
        if self.app.send(index, self.drafts[index].text.clone()) {
            self.drafts[index].clear();
            self.commands.previous_drafts[index].clear();
            self.drafts[index].focused = true;
            let is_split = self.split.is_visible(self.window_width.get())
                && self.split.visible_secondary()
                    == Some(&crate::split::SecondaryPane::Session(index))
                && self.app.selected != Some(index);
            let key = if is_split {
                format!("split-transcript-{index}")
            } else {
                format!("live-transcript-{index}")
            };
            tx.scroll_to_bottom(key);
        }
    }

    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let stream = self.stream_snapshot();
        let routes_changed = crate::panels::sync_routes(self, tx);
        self.app.conversation_hidden =
            self.panels.screen != crate::panels::Screen::Conversation || self.base_obscured();
        let mut changed = self.media.poll() | self.diagrams.poll() | routes_changed;
        changed |= crate::home::sync(self, tx);
        let sync_text = |dst: &mut String, src: &str| {
            if dst != src {
                dst.clear();
                dst.push_str(src);
            }
        };
        sync_text(&mut self.app.home.draft.text, &self.home.editor.text);
        changed |= self
            .feed
            .poll(&mut self.app, &self.panels, tx, !self.fixture);
        changed |= crate::overview::sync(self, tx);
        changed |= crate::panels::poll_task_rail(self, tx);
        if self.panels.overlay() == Some(crate::panels::Screen::Shells)
            && let Some(panel) = &mut self.shell_panel
        {
            panel.sync(&self.app);
        }
        let now = caelum_core::application::presentation::now();
        changed |= self.tick_archive(now);
        changed |= crate::panels::poll_auto_resume(self, now, tx);
        changed |= crate::checkouts::poll_cleanup(self, now, tx);
        if self.app.last_archived().is_some() {
            tx.wake_after(std::time::Duration::from_millis(100));
        }
        if self.evaluation {
            self.evaluation_ticks += 1;
            if self.evaluation_ticks.is_multiple_of(3) {
                crate::evaluation::tick(&mut self.app);
                changed = true;
            }
            tx.wake_after(std::time::Duration::from_millis(16));
        }
        for (i, editor) in self.drafts.iter().enumerate() {
            self.app.sessions[i].sync_draft_text(&editor.text);
            let position = self.reading_position(i);
            self.app.sessions[i].reading = if position.offset[1] >= position.max[1] - 1.0 {
                -1.0
            } else {
                position.offset[1]
            };
        }
        if let Some(index) = self.commands.side_owner {
            if self.app.selected != Some(index) {
                self.app.dismiss_side_question(index);
                self.commands.side_owner = None;
            } else {
                sync_text(
                    &mut self.app.sessions[index].side_draft,
                    &self.commands.side_editor.text,
                );
            }
        }
        crate::completion::sync(self);
        if let Some(index) = self.app.selected {
            let completion = self
                .commands
                .side_owner
                .map(|_| &self.commands.side_editor)
                .or_else(|| self.drafts.get(index))
                .filter(|draft| {
                    draft.focused
                        && draft.preedit().is_none()
                        && !self.base_obscured()
                        && !self.models.is_open()
                })
                .and_then(|draft| {
                    caelum_core::application::Completion::at(&draft.text, draft.anchor, draft.focus)
                })
                .filter(|token| token.kind == caelum_core::application::CompletionKind::File)
                .map(|token| (self.app.sessions[index].scope.project.clone(), token.query));
            if completion != self.last_completion {
                self.last_completion = completion.clone();
                if let Some((project, query)) = completion {
                    self.app
                        .task(caelum_core::application::Task::Completions { project, query });
                }
            }
        }
        let mut events = self.runtime.as_ref().map_or_else(Vec::new, Runtime::drain);
        let had_events = !events.is_empty();
        for event in &mut events {
            self.app.merge_broker_event(None, event);
        }
        changed |= self.apply_events(events);
        if had_events {
            crate::completion::sync(self);
        }
        changed |= crate::remote::sync(self, tx);
        changed |= crate::remote::native::poll(self);
        changed |= self.app.acknowledge();
        changed |= self.sync_patches_for_poll(tx);
        if self.last_selected != self.app.selected
            && let Some(index) = self.app.selected
        {
            let scope = self.app.sessions[index].scope.clone();
            if !self.app.choices.contains_key(&scope) {
                self.app.refresh_choices_for(scope);
            }
        }
        if self.runtime.is_some() {
            if self.provider_probe.get() == ProviderProbe::Pending {
                self.provider_probe.set(ProviderProbe::Requested);
                self.app
                    .task(caelum_core::application::Task::InstalledProviders);
            }
            changed |= crate::notifications::dispatch(self);
            let connected = crate::remote::native::ready(self);
            self.feed.discover(&mut self.app);
            changed |= self
                .checkouts
                .sync_runtime(&mut self.app, self.runtime.as_mut().unwrap());
            if let Some(index) = self
                .shell_panel
                .as_ref()
                .filter(|_| self.panels.overlay() == Some(crate::panels::Screen::Shells))
                .map(|p| p.index)
                .or_else(|| crate::split::composer_target(self))
                && connected
                && !self.app.sessions[index].shells.is_empty()
                && self
                    .shell_refresh
                    .is_none_or(|at| at.elapsed().as_secs() >= 2)
            {
                self.shell_refresh = Some(std::time::Instant::now());
                let session = &self.app.sessions[index];
                let tasks: Vec<_> = session
                    .shells
                    .iter()
                    .filter_map(|shell| {
                        Some(caelum_core::application::Task::Shell {
                            project: session.scope.project.clone(),
                            session: session.remote_id.clone()?,
                            id: shell.id.clone(),
                            stop: false,
                        })
                    })
                    .collect();
                for task in tasks {
                    self.app.task(task);
                }
            }
            if self.panels.screen == crate::panels::Screen::Review
                && connected
                && let Some(key) = self.panels.review.clone()
            {
                let now = std::time::Instant::now();
                match &self.review_refresh {
                    Some((previous, at))
                        if previous == &key && now.duration_since(*at).as_secs() >= 30 =>
                    {
                        self.app.task(caelum_core::application::Task::Details {
                            project: key.0.clone(),
                            url: key.1.clone(),
                        });
                        self.review_refresh = Some((key, now));
                    }
                    Some((previous, _)) if previous == &key => {}
                    _ => self.review_refresh = Some((key, now)),
                }
                tx.wake_after(std::time::Duration::from_secs(30));
            } else {
                self.review_refresh = None;
            }
            for (id, command) in self.app.commands() {
                if let caelum_core::application::Command::Notify(notification) = command {
                    if let Err(error) = self.notifications.send(id, notification) {
                        eprintln!("Notification: {error}");
                        self.apply(Event::Completed(id, Err(error)));
                    }
                    continue;
                }
                let wake = self.waker();
                let app = &self.app;
                let runtime = self.runtime.as_mut().unwrap();
                if let Err(error) = self.native.submit(runtime, app, wake, id, command) {
                    self.apply(Event::Completed(id, Err(error)));
                    changed = true;
                }
            }
        }
        self.sync_editors();
        self.forms.sync(&self.app.questions);
        if crate::questions::sync(self, tx) {
            self.menu = None;
            changed = true;
        }
        changed |= crate::commands::rename::sync(self, tx);
        changed |= crate::composer::sync(self, tx);
        changed |= crate::models::sync(self);
        self.panels.remember(&mut self.app);
        crate::worktree::discard_stale(self);
        changed |= self.panels.sync(&self.app);
        if let Some((key, review)) = self
            .panels
            .restoring_review()
            .and_then(|key| self.app.services.reviews.get(key).map(|r| (key.clone(), r)))
            && review.files_loaded()
            && !review.cached()
            && let (Some(page), Some(head)) = (review.next_page(), review.head())
        {
            self.app.task(caelum_core::application::Task::ReviewFiles {
                project: key.0,
                url: key.1,
                head: head.into(),
                base: review.expected_base().unwrap_or_default().into(),
                page,
            });
        }
        self.panels.reveal_line(tx);
        if let Some(index) = self.models.reveal.take() {
            tx.scroll_center_in_instant("model-scroll", format!("option{index}"));
        }
        self.finish_stream_poll(&stream, tx);
        if self.last_selected != self.app.selected
            || (self.panels.screen == crate::panels::Screen::Conversation
                && self.last_screen != self.panels.screen)
        {
            if self.last_selected.is_some()
                && self.last_selected != self.app.selected
                && let Some(project) = &self.app.active_project
                && self.app.group_path(project) != project
            {
                let root = self.app.group_path(project).to_owned();
                self.app
                    .preferences
                    .worktree_expanded
                    .entry(root)
                    .or_insert(true);
            }
            self.menu = None;
            if let Some(previous) = self.last_selected
                && self.last_selected != self.app.selected
            {
                self.app.sessions[previous].completion_generation += 1;
            }
            self.last_selected = self.app.selected;
            if let Some(index) = self.app.selected {
                self.enter_transcript(index, tx);
            }
            changed = true;
        } else {
            changed |= self.settle_reading(tx);
        }
        self.last_screen = self.panels.screen;
        if !self.app.window_background
            && crate::remote::native::ready(self)
            && self
                .app
                .sessions
                .iter()
                .any(|s| s.working() || !s.shells.is_empty())
        {
            tx.wake_after(std::time::Duration::from_secs(1));
        }
        changed |= crate::updates::poll(self, tx);
        changed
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

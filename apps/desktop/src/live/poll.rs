use super::{Live, ProviderProbe};

use caelum_core::application::{Event, Runtime};
use rune::Tx;

impl Live {
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let recovery_changed = super::recovery::poll(self);
        if self.recovery.is_some() && !self.app.restored() {
            return recovery_changed;
        }
        self.sync_appearance(tx);
        let stream = self.stream_snapshot();
        let routes_changed = crate::panels::sync_routes(self, tx);
        self.app.conversation_hidden =
            self.panels.screen != crate::panels::Screen::Conversation || self.base_obscured();
        let mut changed =
            self.media.poll() | self.diagrams.poll() | routes_changed | recovery_changed;
        let commit = rune::commit_generation();
        if self.last_image_commit != commit {
            self.last_image_commit = commit;
            self.media.trim(commit);
            self.diagrams.trim(commit);
        }
        changed |= self.tabs.poll_preview();
        changed |= crate::settings::diagnostics::poll(self);
        changed |= crate::panels::handoff::poll(self);
        changed |= crate::home::sync(self, tx);
        changed |= crate::palette::clone::poll(self, tx);
        let sync_text = |dst: &mut String, src: &str| {
            if dst != src {
                dst.clear();
                dst.push_str(src);
            }
        };
        sync_text(&mut self.app.home.draft.text, &self.home.editor.text);
        let focused = self.sidebar_focus();
        changed |= self
            .feed
            .poll(&mut self.app, &self.panels, tx, !self.fixture, focused);
        changed |= crate::overview::sync(self, tx);
        changed |= crate::automations::sync(self);
        changed |= crate::panels::poll_task_rail(self, tx);
        let now = caelum_core::application::presentation::now();
        changed |= crate::overview::statistics::tick(self, now, tx);
        changed |= self.tick_archive(now);
        changed |= crate::panels::poll_auto_resume(self, now, tx);
        changed |= crate::checkouts::poll_cleanup(self, now, tx);
        if self.app.last_archived().is_some() {
            tx.wake_after_key(
                crate::state::wake::ARCHIVE_NOTICE,
                std::time::Duration::from_millis(100),
            );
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
        // A split can rotate out of sight without closing its session.
        self.commands.side_editors.retain(|&index, editor| {
            let in_split = self
                .split
                .deck
                .contains(&crate::split::SecondaryPane::Session(index));
            let session = &mut self.app.sessions[index];
            if session.forgotten()
                || session.archived()
                || (self.app.selected != Some(index) && !in_split)
            {
                self.app.dismiss_side_question(index);
                false
            } else {
                session.sync_side_draft_text(&editor.text);
                true
            }
        });
        crate::completion::sync(self);
        let completion = crate::completion::file_query(self);
        if completion != self.last_completion {
            self.last_completion = completion.clone();
            if let Some((project, query)) = completion {
                self.app
                    .task(caelum_core::application::Task::Completions { project, query });
            }
        }
        let mut events = self.runtime.as_ref().map_or_else(Vec::new, Runtime::drain);
        let had_events = !events.is_empty();
        for event in &mut events {
            self.app.merge_broker_event(None, event);
        }
        changed |= self.apply_events(events);
        if !self.app.restored() && self.app.recovery_store().is_some() {
            super::recovery::open(self);
            return true;
        }
        if self.app.restored()
            && let Some(api) = &mut self.api
        {
            changed |= api.poll(&mut self.app, had_events);
        }
        crate::automations::storage::poll(self, now, tx);
        changed |= crate::split::sync(self);
        if had_events {
            crate::completion::sync(self);
        }
        changed |= self.sync_catchup(tx);
        changed |= crate::remote::sync(self, tx);
        changed |= crate::remote::native::poll(self);
        changed |= crate::remote::login::poll(self, tx);
        changed |= self.app.acknowledge();
        changed |= self.sync_patches_for_poll(tx);
        // Include provider relocations and restored selections in this frame
        // and in the snapshot taken by app.commands() below.
        self.sync_tabs();
        self.tabs.reveal(self.window_width.get(), tx);
        changed |= crate::ui::tabs::recent::poll(self, tx);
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
            if !self.app.window_background {
                let periodic = self
                    .shell_list_refresh
                    .is_none_or(|at| at.elapsed().as_secs() >= 10);
                if periodic {
                    self.shell_list_refresh = Some(std::time::Instant::now());
                    crate::shells::poll_lists(self);
                }
                for index in 0..self.app.sessions.len() {
                    let session = &self.app.sessions[index];
                    if ((periodic && !session.background_tasks.is_empty())
                        || (session.background_dirty && (periodic || !session.working())))
                        && crate::remote::native::git_ready(self, &session.scope.project)
                    {
                        self.app.refresh_background_tasks(index);
                    }
                }
            }
            if let Some(index) = crate::split::composer_target(self)
                && connected
                && !self.app.window_background
                && !self.app.conversation_hidden
                && !self.app.sessions[index].shells.is_empty()
                && !self.commands.side_editors.contains_key(&index)
                && crate::questions::active(self, index).is_none()
                && self
                    .shell_refresh
                    .is_none_or(|at| at.elapsed().as_secs() >= 2)
            {
                self.shell_refresh = Some(std::time::Instant::now());
                crate::shells::refresh(self, index);
                changed = true;
            }
            self.poll_review(connected, tx);
            for (id, command) in self.app.commands() {
                if let caelum_core::application::Command::RecordUsage(record) = &command {
                    self.spend.invalidate(record);
                }
                if let caelum_core::application::Command::Notify(notification) = command {
                    if let Err(error) = self.notifications.send(id, notification) {
                        eprintln!("Notification: {error}");
                        self.apply(Event::Completed(id, Err(error)));
                    }
                    continue;
                }
                crate::remote::login::observe_command(self, id, &command);
                let wake = self.waker();
                let app = &self.app;
                let runtime = self.runtime.as_mut().unwrap();
                if let Err(error) = self.native.submit(runtime, app, wake, id, command) {
                    self.apply(Event::Completed(id, Err(error)));
                    changed = true;
                }
            }
            changed |= self.poll_spend(tx);
        }
        self.sync_editors();
        self.forms.sync(&self.app.questions);
        changed |= crate::questions::sync(self, tx);
        changed |= crate::commands::rename::sync(self, tx);
        changed |= crate::composer::sync(self, tx);
        changed |= crate::models::sync(self);
        self.panels.remember(&mut self.app);
        crate::worktree::discard_stale(self);
        changed |= self.sync_panels();
        if self.review_visible()
            && let Some((key, review)) = self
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
        let secondary = self.secondary_session();
        // A change of column can reflow every message. Park only outgoing
        // transcripts; an unchanged neighbour must remain free to scroll.
        if self.last_secondary != secondary || self.last_selected != self.app.selected {
            for mark in self.take_reading_anchors() {
                let owner = if mark.prefix == "split" {
                    secondary.map(caelum_core::application::FeedSession::Local)
                } else {
                    self.app.selected_feed_session()
                };
                if owner.as_ref() != Some(&mark.owner) {
                    self.park_reading(mark);
                }
            }
        }
        if self.last_secondary != secondary {
            self.last_secondary = secondary;
            if let Some(index) = secondary {
                self.enter_transcript("split", index, tx);
            }
            changed = true;
        }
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
            if let Some(previous) = self.last_selected
                && self.last_selected != self.app.selected
            {
                self.app.sessions[previous].completion_generation += 1;
            }
            self.last_selected = self.app.selected;
            if let Some(index) = self.app.selected {
                self.enter_transcript("live", index, tx);
            }
            changed = true;
        } else {
            changed |= self.settle_reading(tx);
        }
        self.last_screen = self.panels.screen;
        if !self.app.window_background
            && crate::remote::native::ready(self)
            && self.app.sessions.iter().any(|s| {
                s.working()
                    || ((!s.shells.is_empty()
                        || !s.background_tasks.is_empty()
                        || s.background_dirty)
                        && s.shell_controls_available())
            })
        {
            crate::state::wake::next_second(tx);
        }
        changed |= crate::updates::poll(self, tx);
        changed
    }

    fn poll_review(&mut self, connected: bool, tx: &mut Tx) {
        use crate::state::wake::REVIEW_REFRESH;

        let visible = self.review_visible();
        let review = if !connected {
            None
        } else if visible {
            self.panels
                .review
                .as_ref()
                .map(|(p, u)| (p.as_str(), u.as_str()))
        } else {
            crate::monitor::delivery_review(self)
        };
        let Some((project, url)) = review else {
            if self.review_refresh.take().is_some() {
                tx.cancel_wake(REVIEW_REFRESH);
            }
            return;
        };
        let deadline = self
            .review_refresh
            .as_ref()
            .filter(|((p, u), _)| p == project && u == url)
            .map(|(_, due)| *due);
        if let Some(due) = deadline
            && tx.clock() < due
        {
            tx.wake_at_key(REVIEW_REFRESH, due);
            return;
        }

        let key = (project.to_owned(), url.to_owned());
        // Opening a review already requests details. The delivery monitor doesn't.
        if deadline.is_some() || !visible {
            let task = caelum_core::application::Task::Details {
                project: key.0.clone(),
                url: key.1.clone(),
            };
            if !self.app.services.busy(&task) {
                self.app.task(task);
            }
        }
        let due = tx.clock() + 30.;
        self.review_refresh = Some((key, due));
        tx.wake_at_key(REVIEW_REFRESH, due);
    }
}

#[test]
fn review_refresh_survives_motion_and_cancels_on_disconnect() {
    use caelum_core::application::{Command, Task};

    let mut state = crate::evaluation::design();
    let l = super::live_mut(&mut state);
    l.panels.screen = crate::panels::Screen::Review;
    l.panels.review = Some(("/projects/caelum".into(), "pr-1".into()));
    let mut rt = rune::Runtime::new(
        (state, true),
        |_, _| rune::col(),
        (800., 620.),
        rune::Env::default(),
    );
    rt.poll = Some(|(state, connected), _, tx| {
        super::live_mut(state).poll_review(*connected, tx);
        false
    });
    rt.frame(0.);
    for _ in 0..120 {
        rt.frame(1. / 120.);
    }
    assert_eq!(rt.wake_deadline(), Some(30.));
    assert!(super::live_mut(&mut rt.state.0).app.commands().is_empty());
    rt.frame(30. - rt.clock());
    let commands = super::live_mut(&mut rt.state.0).app.commands();
    assert!(
        matches!(commands.as_slice(), [(_, Command::Task(Task::Details { url, .. }))] if url == "pr-1")
    );
    assert_eq!(rt.wake_deadline(), Some(60.));
    rt.state.1 = false;
    rt.frame(0.);
    assert_eq!(rt.wake_deadline(), None);
}

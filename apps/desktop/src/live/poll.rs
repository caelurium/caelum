use super::{Live, ProviderProbe};

use caelum_core::application::{Event, Runtime};
use rune::Tx;

impl Live {
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        self.sync_appearance(tx);
        let stream = self.stream_snapshot();
        self.sync_tabs();
        self.tabs.reveal(
            self.app.selected_feed_session().as_ref(),
            self.window_width.get(),
            tx,
        );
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
        let focused = self.sidebar_focus();
        changed |= self
            .feed
            .poll(&mut self.app, &self.panels, tx, !self.fixture, focused);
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
                sync_text(&mut session.side_draft, &editor.text);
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
        changed |= crate::split::sync(self);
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
            if self.review_visible()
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
            for mark in self.reading_anchor.take() {
                let owner = if mark.prefix == "split" {
                    secondary
                } else {
                    self.app.selected
                };
                if owner != Some(mark.owner) {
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
}

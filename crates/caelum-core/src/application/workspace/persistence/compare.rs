//! Compare the persisted projection by reference. Public editor/preferences fields
//! can change without a reducer event, so an event-only dirty flag is insufficient.
use super::super::{Session, Workspace};
use crate::application::{persistence::FileWorkspace, Preferences, SavedSession, Snapshot};
use std::collections::{BTreeMap, HashMap};

#[cfg(test)]
mod tests;

impl Workspace {
    pub(super) fn matches_snapshot(&self, snapshot: &Snapshot) -> bool {
        let Snapshot {
            version,
            recovered,
            remote,
            home,
            projects,
            sessions,
            selected,
            open_tabs,
            preferences,
            remembered,
            remembered_checkouts,
            managed_worktrees,
            project_roots,
        } = snapshot;
        let retained = || self.sessions.iter().filter(|s| !s.forgotten());
        let saved_indices: Option<Vec<Option<usize>>> = (self.sessions.len() != sessions.len())
            .then(|| {
                let mut next = 0usize;
                self.sessions
                    .iter()
                    .map(|s| {
                        if s.forgotten() {
                            None
                        } else {
                            let idx = next;
                            next += 1;
                            Some(idx)
                        }
                    })
                    .collect()
            });
        let saved_index = |index: usize| match &saved_indices {
            Some(map) => map.get(index).copied().flatten(),
            None => self
                .sessions
                .get(index)
                .filter(|s| !s.forgotten())
                .map(|_| index),
        };
        let remembered_matches =
            |current: &HashMap<String, usize>, saved: &BTreeMap<String, usize>| {
                let mut count = 0usize;
                for (key, &index) in current {
                    if let Some(mapped) = saved_index(index) {
                        if saved.get(key) != Some(&mapped) {
                            return false;
                        }
                        count += 1;
                    }
                }
                count == saved.len()
            };
        *version == 1
            && !recovered
            && self.remote.saved == *remote
            && self.home.draft == *home
            && self.projects == *projects
            && retained().count() == sessions.len()
            && retained()
                .zip(sessions)
                .all(|(s, saved)| s.matches_saved(saved))
            && self
                .selected
                .and_then(|i| self.tab_owner(i))
                .and_then(saved_index)
                == *selected
            && self.saved_tabs(saved_index).eq(open_tabs.iter().cloned())
            && self.managed_worktrees == *managed_worktrees
            && self.project_roots == *project_roots
            && remembered_matches(&self.remembered, remembered)
            && remembered_matches(&self.remembered_checkouts, remembered_checkouts)
            && self.matches_preferences(preferences)
    }

    fn matches_preferences(&self, saved: &Preferences) -> bool {
        let Preferences {
            monitor,
            files,
            theme,
            theme_family,
            mode_themes,
            accent_color,
            density,
            contrast,
            translucent_sidebar,
            ui_font,
            code_font,
            home_background,
            group_tool_calls,
            peaceful_mode,
            dim_inactive_split,
            session_scope,
            project_order,
            project_groups,
            pinned_projects,
            default_provider,
            worktree_directory,
            projects_directory,
            worktree_expanded,
            trusted_worktree_setup,
            worktree_idle_days,
            weekly_worktree_cleanup,
            worktree_cleanup_last_run_ms,
            providers,
            focus_models,
            favorite_models,
            notifications,
            notification_mode,
            sound_volume,
            background_shells,
            input_needed,
            context_warning_percent,
            context_critical_percent,
        } = &self.preferences;
        if *monitor != saved.monitor
            || *theme != saved.theme
            || *theme_family != saved.theme_family
            || *mode_themes != saved.mode_themes
            || *accent_color != saved.accent_color
            || *density != saved.density
            || *contrast != saved.contrast
            || *translucent_sidebar != saved.translucent_sidebar
            || *ui_font != saved.ui_font
            || *code_font != saved.code_font
            || *home_background != saved.home_background
            || *group_tool_calls != saved.group_tool_calls
            || *peaceful_mode != saved.peaceful_mode
            || *dim_inactive_split != saved.dim_inactive_split
            || *session_scope != saved.session_scope
            || *project_order != saved.project_order
            || *project_groups != saved.project_groups
            || *pinned_projects != saved.pinned_projects
            || *default_provider != saved.default_provider
            || *worktree_directory != saved.worktree_directory
            || *projects_directory != saved.projects_directory
            || *worktree_expanded != saved.worktree_expanded
            || *trusted_worktree_setup != saved.trusted_worktree_setup
            || *worktree_idle_days != saved.worktree_idle_days
            || *weekly_worktree_cleanup != saved.weekly_worktree_cleanup
            || *worktree_cleanup_last_run_ms != saved.worktree_cleanup_last_run_ms
            || *providers != saved.providers
            || *focus_models != saved.focus_models
            || *favorite_models != saved.favorite_models
            || *notifications != saved.notifications
            || *notification_mode != saved.notification_mode
            || *sound_volume != saved.sound_volume
            || *background_shells != saved.background_shells
            || *input_needed != saved.input_needed
            || *context_warning_percent != saved.context_warning_percent
            || *context_critical_percent != saved.context_critical_percent
        {
            return false;
        }

        // The snapshot contains the sorted union. Consume each input once;
        // unmatched live keys (including any skipped in the middle) remain
        // in their iterator and fail the final check.
        let mut files = files.iter().peekable();
        let mut checkouts = self.services.checkouts.iter().peekable();
        checkouts.next_if(|(path, _)| path.is_empty());
        let empty = FileWorkspace::default();
        for (path, saved) in &saved.files {
            let current = files.next_if(|(p, _)| *p == path).map(|(_, f)| f);
            let checkout = checkouts.next_if(|(p, _)| *p == path).map(|(_, c)| c);
            if current.is_none() && checkout.is_none() {
                return false;
            }
            let FileWorkspace {
                scroll,
                tabs,
                selected,
                expanded,
                line,
            } = current.unwrap_or(&empty);
            if *scroll != saved.scroll
                || *expanded != saved.expanded
                || *line != saved.line
                || checkout.map_or(tabs, |c| &c.tabs) != &saved.tabs
                || checkout.map_or(selected, |c| &c.selected_file) != &saved.selected
            {
                return false;
            }
        }
        files.next().is_none() && checkouts.next().is_none()
    }
}

impl Session {
    fn matches_saved(&self, saved: &SavedSession) -> bool {
        let SavedSession {
            local_id,
            external,
            previous_threads,
            needs_context,
            native_handoff,
            vm_link,
            last_activity,
            scope,
            remote_id,
            title,
            title_refresh_turns,
            manual_title,
            brief,
            options,
            projects,
            draft,
            attachments,
            failed_prompt,
            pending_submission,
            queue,
            auto_resume,
            inbox,
            archived,
            local_visibility,
            reading,
            unread,
            origin,
            pinned,
            unbound,
            draft_only,
            bookmarked_entries,
            checkpoints,
        } = saved;
        self.local_id == *local_id
            && self.vm_link == *vm_link
            && self.external.is_some() == *external
            && (std::sync::Arc::ptr_eq(&self.provider_switch.threads, previous_threads)
                || self.provider_switch.threads == *previous_threads)
            && self.provider_switch.needs_context == *needs_context
            && self.native_handoff == *native_handoff
            && self.last_activity == *last_activity
            && self.scope == *scope
            && self.remote_id == *remote_id
            && self.title == *title
            && self.title_state.turns() == *title_refresh_turns
            && self.title_state.manual() == *manual_title
            && self.focus.saved == *brief
            && self.options == *options
            && self.projects == *projects
            && self.draft == *draft
            && self.attachments == *attachments
            && self.failed_prompt == *failed_prompt
            && self.restorable_prompt() == pending_submission.as_ref()
            && self.restorable_queue().eq(queue)
            && self.auto_resume() == *auto_resume
            && self.inbox.matches_saved(inbox)
            && self.archived() == *archived
            && self.local_visibility == *local_visibility
            && self.reading == *reading
            && self.unread == *unread
            && self.origin == *origin
            && self.pinned == *pinned
            && self.unbound == *unbound
            && self.composer_draft() == *draft_only
            && self.bookmarked_entries == *bookmarked_entries
            && self.checkpoints == *checkpoints
    }
}

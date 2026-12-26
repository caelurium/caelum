use super::{update_summary, Pending, Session, Workspace};
use crate::application::{Command, Provider, Scope, Summary};

impl Session {
    fn unsent_thread(&self) -> bool {
        self.remote_id.is_none()
            && self.provider_switch.threads.is_empty()
            && self.conversation.entries.is_empty()
            && !self.archived()
            && !self.forgotten()
            && !self.working()
    }

    /// An editor can have text and attachments before it owns a conversation.
    pub fn composer_draft(&self) -> bool {
        self.draft_only && self.unsent_editor()
    }

    pub fn disposable_draft(&self) -> bool {
        self.draft_only && self.unused_thread_draft() && self.native_handoff.is_none()
    }

    fn unsent_editor(&self) -> bool {
        self.unsent_thread()
            && self.title == "New session"
            && !self.pinned
            && (self.draft_only || (self.native_handoff.is_none() && self.vm_link.is_none()))
            && self.failed_prompt.is_none()
            && self.queue.is_empty()
            && self.inbox.items.is_empty()
    }

    fn empty_editor(&self) -> bool {
        self.unsent_editor()
            && self.vm_link.is_none()
            && self.draft.is_empty()
            && self.attachments.is_empty()
            && self.attaching == 0
    }

    /// Only an untouched slot may be claimed from another composer.
    pub(super) fn unused_thread_draft(&self) -> bool {
        self.empty_editor() && !self.options_dirty
    }
}

impl Workspace {
    pub fn refresh_open_sessions(&mut self) {
        let sessions: Vec<_> = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, session)| {
                !session.archived()
                    && !session.forgotten()
                    && (session.unbound || self.project_is_open(&session.scope.project))
            })
            .map(|(index, _)| index)
            .collect();
        for index in sessions {
            self.refresh_choices_for(self.sessions[index].scope.clone());
            self.refresh_session(index);
        }
    }

    /// Reload session history on an explicit user refresh.
    pub fn refresh_session(&mut self, index: usize) {
        self.refresh_bindings(index);
        self.refresh(index);
    }

    pub fn toggle_pin(&mut self, index: usize) -> bool {
        let Some(session) = self.sessions.get_mut(index) else {
            return false;
        };
        if session.forgotten() || session.archived() {
            return false;
        }
        session.pinned = !session.pinned;
        session.pinned
    }

    pub fn toggle_bookmark(&mut self, index: usize, entry_id: String) -> bool {
        let Some(session) = self.sessions.get_mut(index) else {
            return false;
        };
        if session.forgotten() || entry_id.is_empty() {
            return false;
        }
        if let Some(pos) = session
            .bookmarked_entries
            .iter()
            .position(|id| id == &entry_id)
        {
            session.bookmarked_entries.remove(pos);
            false
        } else {
            session.bookmarked_entries.push(entry_id);
            true
        }
    }

    /// Refresh both active and archived provider sessions for a picker.
    pub fn discover_sessions(&mut self, scope: Scope) {
        self.discover_session_lists([scope]);
    }

    /// Coalesce a discovery pass against just the requests already in flight.
    /// A large listing can add hundreds of scopes and thousands of requests.
    pub fn discover_session_lists(&mut self, scopes: impl IntoIterator<Item = Scope>) {
        let scopes: Vec<_> = scopes
            .into_iter()
            .filter(Scope::provider_available)
            .collect();
        if scopes.is_empty() {
            return;
        }
        let mut needed: std::collections::HashMap<_, _> =
            scopes.iter().map(|s| (s, (true, true))).collect();
        for pending in self.pending.values() {
            match pending {
                Pending::List(scope) => {
                    if let Some((active, _)) = needed.get_mut(scope) {
                        *active = false;
                    }
                }
                Pending::ListArchived(scope) => {
                    if let Some((_, archived)) = needed.get_mut(scope) {
                        *archived = false;
                    }
                }
                _ => {}
            }
        }
        for scope in &scopes {
            let Some((active, archived)) = needed.remove(scope) else {
                continue;
            };
            self.notices.remove(scope);
            if active {
                self.request(Command::List(scope.clone()), Pending::List(scope.clone()));
            }
            if archived {
                self.request(
                    Command::ListArchived(scope.clone()),
                    Pending::ListArchived(scope.clone()),
                );
            }
        }
    }

    pub fn refresh_choices(&mut self, provider: Provider) {
        let Some(project) = self.active_project.clone() else {
            return;
        };
        self.refresh_choices_for(Scope { project, provider });
    }

    pub fn refresh_choices_for(&mut self, scope: Scope) {
        if !scope.provider_available() || self.pending_choices(&scope).is_some() {
            return;
        }
        self.request_catalogue(scope);
    }

    pub(super) fn request_catalogue(&mut self, scope: Scope) {
        self.notices.remove(&scope);
        self.request_choices(scope.clone());
        if matches!(scope.provider, Provider::OpenCode | Provider::Antigravity) {
            self.request(Command::Commands(scope.clone()), Pending::Commands(scope));
        }
    }

    fn pending_choices(&mut self, scope: &Scope) -> Option<&mut bool> {
        self.pending.values_mut().find_map(|pending| match pending {
            Pending::Choices {
                scope: owner,
                stale,
            } if owner == scope => Some(stale),
            _ => None,
        })
    }

    fn request_choices(&mut self, scope: Scope) {
        self.request(
            Command::Choices(scope.clone()),
            Pending::Choices {
                scope,
                stale: false,
            },
        );
    }

    pub(super) fn agents_updated(&mut self, scope: Scope) {
        if let Some(stale) = self.pending_choices(&scope) {
            // /api/agent may have returned before the rest of the catalogue.
            // Coalesce updates into one fresh read after this request finishes.
            *stale = true;
        } else if scope.provider_available() && self.choices.contains_key(&scope) {
            self.request_choices(scope);
        }
    }

    pub fn set_subagent_model(
        &mut self,
        scope: Scope,
        agent: String,
        model: Option<String>,
        effort: Option<String>,
    ) {
        if scope.provider != Provider::OpenCode || !scope.provider_available() {
            return;
        }
        if let Some(choices) = self.choices.get_mut(&scope) {
            if let Some(subagent) = choices.subagents.iter_mut().find(|a| a.id == agent) {
                subagent.model = model.clone();
                subagent.effort = effort.clone();
            }
        }
        self.notices.remove(&scope);
        self.request(
            Command::SetSubagentModel {
                scope: scope.clone(),
                agent,
                model,
                effort,
            },
            Pending::Choices {
                scope,
                stale: false,
            },
        );
    }

    pub fn set_orchestrator_preset(&mut self, scope: Scope, enabled: bool) {
        if scope.provider != Provider::OpenCode || !scope.provider_available() {
            return;
        }
        if let Some(choices) = self.choices.get_mut(&scope) {
            if enabled {
                if !choices
                    .agents
                    .iter()
                    .any(|a| a.id == crate::opencode::config::ORCHESTRATOR_AGENT_ID)
                {
                    choices.agents.push(caelum_protocol::ProviderChoice {
                        id: crate::opencode::config::ORCHESTRATOR_AGENT_ID.into(),
                        name: "Orchestrator".into(),
                    });
                }
                if !choices
                    .subagents
                    .iter()
                    .any(|a| a.id == crate::opencode::config::ORCHESTRATOR_AGENT_ID)
                {
                    choices.subagents.insert(
                        0,
                        caelum_protocol::SubagentChoice {
                            id: crate::opencode::config::ORCHESTRATOR_AGENT_ID.into(),
                            name: "Orchestrator".into(),
                            model: None,
                            effort: None,
                        },
                    );
                }
            } else {
                choices
                    .agents
                    .retain(|a| a.id != crate::opencode::config::ORCHESTRATOR_AGENT_ID);
                choices
                    .subagents
                    .retain(|a| a.id != crate::opencode::config::ORCHESTRATOR_AGENT_ID);
            }
        }
        self.notices.remove(&scope);
        self.request(
            Command::SetOrchestratorPreset {
                scope: scope.clone(),
                enabled,
            },
            Pending::Choices {
                scope,
                stale: false,
            },
        );
    }

    pub fn test_sound(&mut self) {
        self.request(
            Command::Sound(self.preferences.sound_volume),
            Pending::Notify,
        );
    }

    pub fn new_session(&mut self, scope: Scope) -> usize {
        self.new_session_slot(scope.for_new_session())
    }

    pub fn supports_compaction(&self, index: usize) -> bool {
        let Some(session) = self.sessions.get(index) else {
            return false;
        };
        session.remote_id.is_some()
            && self
                .provider_commands
                .get(&session.scope)
                .is_some_and(|commands| commands.iter().any(|c| c.name == "compact"))
    }

    pub fn compact_session(&mut self, index: usize) -> bool {
        if !self.supports_compaction(index) {
            return false;
        }
        self.send(index, "/compact".into())
    }

    /// Creates a fresh session in the same scope with a carry-over summary draft.
    pub fn start_fresh_with_summary(&mut self, index: usize) -> Option<usize> {
        let session = self.sessions.get(index)?;
        let scope = session.scope.clone();
        let options = session.options.clone();
        let summary = session.conversation.fresh_session_summary();
        let next = self.new_session(scope);
        let created = &mut self.sessions[next];
        created.options = options;
        created.draft = summary;
        Some(next)
    }

    pub(super) fn new_session_slot(&mut self, scope: Scope) -> usize {
        let index = self.append_session(scope);
        self.select(index);
        index
    }

    /// Opening a second editor must not transiently select it, which would
    /// dismiss a side answer or invalidate navigation in the first editor.
    pub fn new_background_session(&mut self, scope: Scope) -> usize {
        self.append_session(scope.for_new_session())
    }

    fn append_session(&mut self, scope: Scope) -> usize {
        let mut session = Session::new(scope.clone());
        session.record_activity(crate::application::presentation::now());
        session.options = self.project_options(&scope);
        if let Some(choices) = self.choices.get(&scope) {
            if session.options.model.is_none() {
                session.options.model = choices.default_model.clone();
            }
        }
        let index = self.sessions.len();
        self.sessions.push(session);
        index
    }

    pub fn project_draft(&mut self, scope: Scope) -> usize {
        let index = self.project_draft_slot(scope);
        self.select(index);
        index
    }

    /// Resolve a launch destination without moving the other pane's selection.
    pub fn project_draft_slot(&mut self, scope: Scope) -> usize {
        let scope = scope.for_new_session();
        self.sessions
            .iter()
            .rposition(|s| {
                s.scope == scope
                    && s.remote_id.is_none()
                    && s.provider_switch.threads.is_empty()
                    && !s.archived()
                    && !s.forgotten()
                    && !s.working()
            })
            .unwrap_or_else(|| self.append_session(scope))
    }

    /// New never takes over a populated editor, including in the other pane.
    pub fn new_thread(&mut self, scope: Scope, displayed: Option<usize>) -> usize {
        let scope = scope.for_new_session();
        self.start_editor(
            displayed,
            |s| s.scope == scope,
            |app| app.append_session(scope.clone()),
        )
    }

    fn start_editor(
        &mut self,
        displayed: Option<usize>,
        matches: impl Fn(&Session) -> bool,
        create: impl FnOnce(&mut Self) -> usize,
    ) -> usize {
        let secondary = displayed.is_some() && displayed != self.selected;
        let index = displayed
            .filter(|&i| {
                self.sessions
                    .get(i)
                    .is_some_and(|s| matches(s) && s.empty_editor())
            })
            .or_else(|| {
                self.sessions.iter().enumerate().rposition(|(i, s)| {
                    !(secondary && self.selected == Some(i))
                        && matches(s)
                        && s.unused_thread_draft()
                })
            })
            .unwrap_or_else(|| create(self));
        self.sessions[index].draft_only = true;
        if !secondary && displayed != Some(index) {
            self.select(index);
        }
        index
    }

    pub fn new_background_draft(&mut self, scope: Scope) -> usize {
        let scope = scope.for_new_session();
        let index = self
            .sessions
            .iter()
            .rposition(|s| s.scope == scope && s.unused_thread_draft())
            .unwrap_or_else(|| self.append_session(scope));
        self.sessions[index].draft_only = true;
        index
    }

    pub fn new_background_general_draft(&mut self, provider: Provider) -> usize {
        let index = self.new_background_general_session(provider);
        self.sessions[index].draft_only = true;
        index
    }

    pub fn retarget_general_draft(&mut self, index: usize) -> Result<(), &'static str> {
        if !self
            .sessions
            .get(index)
            .is_some_and(Session::composer_draft)
        {
            return Err("This draft is no longer available.");
        }
        self.change_target(index, None)
    }

    /// Drafts can change checkout freely. Established conversations can only
    /// switch machines within the same linked source.
    pub fn retarget_session(&mut self, index: usize, project: &str) -> Result<bool, &'static str> {
        let s = self
            .sessions
            .get(index)
            .ok_or("Session no longer available.")?;
        if !s.composer_draft()
            && self
                .ssh_source(&s.scope.project)
                .unwrap_or(&s.scope.project)
                != self.ssh_source(project).unwrap_or(project)
        {
            return Ok(false);
        }
        if s.scope.project == project {
            return Ok(true);
        }
        self.change_target(index, Some(project))?;
        Ok(true)
    }

    fn change_target(&mut self, index: usize, project: Option<&str>) -> Result<(), &'static str> {
        let s = &self.sessions[index];
        let draft = s.composer_draft();
        if project.is_some_and(|p| !self.checkout_available(p)) {
            return Err(if draft {
                "This worktree isn’t available right now."
            } else {
                "This session can’t switch machines right now."
            });
        }
        if !self.can_switch_backend(index)
            || (s.native_handoff.is_some() && !draft)
            || s.vm_link.is_some()
            || s.failed_prompt.is_some()
            || s.loading_pastes().next().is_some()
        {
            return Err(if !draft {
                "This session can’t switch machines right now."
            } else if s.projects.as_ref().is_some_and(|p| !p.is_empty()) {
                "Remove extra projects before switching worktrees."
            } else {
                "This draft can’t switch worktrees right now."
            });
        }
        let change_provider = !self
            .selectable_providers(project)
            .contains(&s.scope.provider);
        let scope = Scope {
            project: project.map_or_else(super::scratch::new_session_dir, str::to_owned),
            provider: if change_provider {
                self.default_provider_for(project)
            } else {
                s.scope.provider
            },
        };
        let options = self.project_options(&scope);
        self.cancel_mentions(index);
        let s = &mut self.sessions[index];
        if s.remote_id.is_some() {
            s.detach_backend();
        }
        s.scope = scope.clone();
        s.projects = None;
        s.native_handoff = None;
        s.unbound = project.is_none();
        if change_provider {
            s.options = options;
            s.options_dirty = false;
        } else {
            // Access granted on one machine does not follow the conversation.
            s.options.permissions = options.permissions;
        }
        s.error = None;
        s.revision += 1;
        self.remember_changed_checkout(index);
        self.refresh_choices_for(scope);
        Ok(())
    }

    pub(super) fn remember_changed_checkout(&mut self, index: usize) {
        let project = self.sessions[index].scope.project.clone();
        self.navigation += 1;
        self.remembered.retain(|_, i| *i != index);
        self.remembered_checkouts.retain(|_, i| *i != index);
        if self.sessions[index].unbound {
            self.active_project = None;
        } else {
            self.remembered_checkouts.insert(project.clone(), index);
            self.active_project = Some(project);
        }
        if self.selected == Some(index) {
            self.select(index);
        } else {
            self.remember_personal_provider(index);
        }
    }

    /// The General equivalent of [`Self::new_thread`].
    pub fn new_general_thread(&mut self, provider: Provider, displayed: Option<usize>) -> usize {
        self.start_editor(
            displayed,
            |s| s.unbound && s.scope.provider == provider,
            |app| app.new_background_general_session(provider),
        )
    }

    pub fn set_unread(&mut self, index: usize, unread: bool) {
        let Some(session) = self.sessions.get_mut(index) else {
            return;
        };
        if session.forgotten() || session.archived() {
            return;
        }
        session.unread = unread;
        if self.selected == Some(index) {
            self.unread_hold = unread.then_some(index);
        }
    }

    pub fn acknowledge(&mut self) -> bool {
        if let Some(i) = self.selected {
            if self.unread_hold != Some(i)
                && !self.window_background
                && !self.conversation_hidden
                && self.sessions[i].loaded()
                && !self.sessions[i].loading()
                && self.sessions[i].reading < 0.0
            {
                return std::mem::take(&mut self.sessions[i].unread);
            }
        }
        false
    }

    pub fn select(&mut self, index: usize) {
        self.select_session(index, false);
    }

    /// Swapping or rotating split panes keeps the previous conversation open,
    /// including the independent answer it may still be receiving.
    pub fn promote_split_session(&mut self, index: usize) {
        self.select_session(index, true);
    }

    fn select_session(&mut self, index: usize, keep_previous: bool) {
        self.notifications.cancel();
        if index >= self.sessions.len() || self.sessions[index].forgotten() {
            return;
        }
        self.unread_hold = None;
        self.remote.saved.selected = None;
        if self.selected != Some(index) {
            self.refresh_bindings(index);
            if let Some(previous) = self.selected.filter(|_| !keep_previous) {
                self.dismiss_side_question(previous);
            }
            self.navigation += 1;
        }
        self.selected = Some(index);
        self.remember_session_project(index);
        let session = &self.sessions[index];
        if !self.project_vm_stopped(&session.scope.project) {
            if !session.loaded() || session.disconnected {
                self.refresh(index);
            }
            self.restore_previous_pages(index);
        }
    }

    pub(super) fn remember_session_project(&mut self, index: usize) {
        let session = &self.sessions[index];
        let project = &session.scope.project;
        if self.selected != Some(index) {
            // A background move must not replace the user's last selection.
            if !session.unbound && session.can_open_tab() {
                self.remembered.entry(project.clone()).or_insert(index);
                self.remembered_checkouts
                    .entry(project.clone())
                    .or_insert(index);
            }
            return;
        }
        if session.unbound {
            self.active_project = None;
            return;
        }
        self.active_project = Some(project.clone());
        if !session.is_subagent() {
            self.remembered.insert(project.clone(), index);
            self.remembered_checkouts.insert(project.clone(), index);
            if let Some(root) = self.project_roots.get(project) {
                self.remembered.insert(root.clone(), index);
            }
        }
        self.remember_native_session(index);
    }

    pub(super) fn creating(&self, scope: &Scope) -> bool {
        self.pending.values().any(|pending| {
            matches!(pending, Pending::Start(index) if self.sessions[*index].scope == *scope)
        })
    }

    pub(super) fn apply_summaries(
        &mut self,
        request: u64,
        scope: &Scope,
        summaries: Vec<Summary>,
        archived: bool,
    ) {
        for summary in summaries
            .into_iter()
            .filter(|summary| summary.key.scope == *scope)
        {
            if self
                .sessions
                .iter()
                .any(|s| s.has_previous_key(&summary.key))
            {
                continue;
            }
            if scope.provider == Provider::OpenCode {
                if let Some(index) = self.opencode_session(&scope.project, &summary.key.id) {
                    if self.sessions[index].scope != *scope {
                        self.check_discovered_move(index, &scope.project, request);
                        continue;
                    }
                    self.reconcile_relocated_chat(index, request);
                }
            }
            if let Some(parent_remote_id) = summary.parent_id {
                if let Some(session) = self
                    .sessions
                    .iter_mut()
                    .find(|session| session.key().as_ref() == Some(&summary.key))
                {
                    if session.origin.is_none() {
                        session.origin = Some(caelum_protocol::SessionOrigin::Subagent {
                            parent_remote_id,
                            entry_id: String::new(),
                        });
                    }
                }
                continue;
            }
            if let Some(session) = self
                .sessions
                .iter_mut()
                .find(|session| session.key().as_ref() == Some(&summary.key))
            {
                if session.forgotten() {
                    continue;
                }
                session.observe_archive(archived, request);
                if session.revision == 0 && session.external.is_none() {
                    session.conversation.set_working(summary.working);
                    update_summary(session, summary, request);
                }
            } else {
                let mut session = Session::new(scope.clone());
                session.remote_id = Some(summary.key.id.clone());
                session.invalidate_history();
                session.conversation.set_working(summary.working);
                session.restore_archive(archived, request);
                session.options.permissions =
                    self.provider_options(scope).and_then(|o| o.permissions);
                update_summary(&mut session, summary, request);
                self.sessions.push(session);
                self.detail_queue.push(self.sessions.len() - 1);
            }
        }
        self.schedule_details();
    }

    pub(super) fn schedule_details(&mut self) {
        if self.detail_queue.is_empty() {
            return;
        }
        let count = self
            .pending
            .values()
            .filter(|p| matches!(p, Pending::Details(_)))
            .count();
        for _ in count..2 {
            let Some(index) = self.detail_queue.pop() else {
                break;
            };
            if let Some(key) = self.sessions[index]
                .key()
                .filter(|k| k.scope.provider_available())
            {
                self.request(Command::Details(key), Pending::Details(index));
            }
        }
    }
}

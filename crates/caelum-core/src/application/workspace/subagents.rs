use super::{Session, Workspace};
use crate::application::{
    conversation::{codex_target, timestamp_ms},
    subagents::{child_id, Subagent},
    FeedSession, Provider, SessionKey,
};
use caelum_protocol::SessionOrigin;
use serde_json::Value;
use std::collections::HashMap;

pub(super) enum End<'a> {
    OpenCode(&'a str),
    Codex(&'a Value),
}

impl<'a> End<'a> {
    pub(super) fn from_history(provider: Provider, last: &'a Value) -> Option<(Self, u64)> {
        match provider {
            Provider::OpenCode if last["type"] == "idle" => Some((
                Self::OpenCode(last["outcome"].as_str()?),
                last["time"]["created"].as_u64()?,
            )),
            Provider::Codex => Some((
                Self::Codex(last),
                timestamp_ms(last["completedAt"].as_u64()?),
            )),
            _ => None,
        }
    }
}

impl Session {
    pub(in crate::application) fn is_subagent(&self) -> bool {
        matches!(self.origin, Some(SessionOrigin::Subagent { .. }))
    }

    /// Only independent conversations can own a tab or be reopened by project.
    pub fn can_open_tab(&self) -> bool {
        !self.forgotten() && !self.archived() && !self.is_subagent()
    }
}

impl Workspace {
    /// A delayed discovery or resume must not make a root a child of a
    /// worker already nested under it.
    pub(super) fn note_provider_parent(&mut self, child: usize, parent_remote_id: String) {
        let session = &self.sessions[child];
        if session.origin.is_some() || session.remote_id.as_ref() == Some(&parent_remote_id) {
            return;
        }
        if session.scope.provider == Provider::Codex {
            let parent = self.subagent_session(child, &parent_remote_id);
            if session.unbound || parent.is_some_and(|i| self.tab_owner(i) == Some(child)) {
                return;
            }
        }
        self.sessions[child].origin = Some(SessionOrigin::Subagent {
            parent_remote_id,
            entry_id: String::new(),
        });
    }

    /// Older versions could save a message back to an ancestor as a launch.
    /// Break cycles before restoring tabs, without disturbing branches off them.
    pub(super) fn repair_codex_origins(&mut self) {
        let ids: HashMap<_, _> = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| s.scope.provider == Provider::Codex && s.is_subagent())
            .filter_map(|(i, s)| Some(((&s.scope, s.remote_id.as_deref()?), i)))
            .collect();
        if ids.is_empty() {
            return;
        }
        let mut parents = vec![None; self.sessions.len()];
        for &index in ids.values() {
            let session = &self.sessions[index];
            if let Some(SessionOrigin::Subagent {
                parent_remote_id, ..
            }) = &session.origin
            {
                parents[index] = ids
                    .get(&(&session.scope, parent_remote_id.as_str()))
                    .copied();
            }
        }
        let mut path = Vec::new();
        for index in 0..parents.len() {
            path.clear();
            let mut cursor = index;
            while let Some(parent) = parents[cursor].take() {
                path.push(cursor);
                cursor = parent;
            }
            let Some(start) = path.iter().position(|&i| i == cursor) else {
                continue;
            };
            let cycle = &path[start..];
            // General chats own their scratch scope; workers created in it do
            // not get the unbound flag. Otherwise wait for actual launches in
            // history rather than inferring direction from IDs or array order.
            let has_chat = cycle.iter().any(|&i| self.sessions[i].unbound);
            for &i in cycle {
                if !has_chat || self.sessions[i].unbound {
                    self.sessions[i].origin = None;
                }
            }
        }
    }

    /// A previously ambiguous worker may already have a local slot. Reattach
    /// it on launch evidence without opening or resuming any other sessions.
    pub(super) fn reconcile_codex_children(&mut self, parent: usize) {
        let (before, rest) = self.sessions.split_at_mut(parent);
        let (owner, after) = rest.split_first_mut().unwrap();
        if owner.scope.provider != Provider::Codex || owner.archived() || owner.forgotten() {
            return;
        }
        let Some(parent_id) = owner.remote_id.as_ref() else {
            return;
        };
        let activities: HashMap<_, _> = owner
            .conversation
            .entries
            .iter()
            .filter(|entry| entry.previous_thread.is_none())
            .filter_map(|entry| Some((codex_target(entry)?, entry)))
            .collect();
        if activities.is_empty() {
            return;
        }
        // A saved reverse link can also survive on its own, before the worker
        // was opened. A launch is stronger evidence than that saved link.
        if let Some(SessionOrigin::Subagent {
            parent_remote_id, ..
        }) = &owner.origin
        {
            if activities
                .get(parent_remote_id.as_str())
                .is_some_and(|e| child_id(e).is_some())
            {
                owner.origin = None;
            }
        }
        for child in before.iter_mut().chain(after) {
            if child.scope != owner.scope || child.forgotten() {
                continue;
            }
            let Some(entry) = child.remote_id.as_deref().and_then(|id| activities.get(id)) else {
                continue;
            };
            if child_id(entry).is_some() && child.origin.is_none() {
                child.origin = Some(SessionOrigin::Subagent {
                    parent_remote_id: parent_id.clone(),
                    entry_id: entry.id.clone(),
                });
            } else if child_id(entry).is_none()
                && matches!(
                    &child.origin,
                    Some(SessionOrigin::Subagent { parent_remote_id, entry_id })
                        if parent_remote_id == parent_id && entry_id == &entry.id
                )
            {
                child.origin = None;
            }
        }
    }

    /// A child has its own transcript and editor, but visits share the root's tab.
    pub fn selected_tab(&self) -> Option<FeedSession> {
        match self.selected_feed_session()? {
            FeedSession::Local(i) => self.tab_owner(i).map(FeedSession::Local),
            vm => Some(vm),
        }
    }

    pub fn tab_owner(&self, mut index: usize) -> Option<usize> {
        // Bound the walk even if a saved or provider-supplied parent chain cycles.
        for _ in 0..self.sessions.len() {
            if !self.sessions.get(index)?.is_subagent() {
                return Some(index);
            }
            index = self.subagent_parent(index)?;
        }
        None
    }

    pub(super) fn subagent_finished(&mut self, path: &str, child: &str, end: End<'_>, at: u64) {
        if !crate::application::subagents::valid_id(child) {
            return;
        }
        let (provider, status, message) = match end {
            End::OpenCode(outcome) => {
                let status = match outcome {
                    "succeeded" => "completed",
                    "failed" => "error",
                    "interrupted" => "cancelled",
                    _ => return,
                };
                (Provider::OpenCode, status, None)
            }
            End::Codex(turn) => {
                let (status, message) =
                    match turn["status"].as_str().or(turn["status"]["type"].as_str()) {
                        Some("interrupted" | "cancelled") => ("cancelled", None),
                        state if state == Some("failed") || !turn["error"].is_null() => (
                            "error",
                            turn["error"]["message"].as_str().or(turn["error"].as_str()),
                        ),
                        Some("completed") | None => {
                            let reply = turn["items"].as_array().and_then(|items| {
                                items
                                    .iter()
                                    .rev()
                                    .find(|item| item["type"] == "agentMessage")
                            });
                            ("completed", reply.and_then(|item| item["text"].as_str()))
                        }
                        _ => return,
                    };
                (Provider::Codex, status, message)
            }
        };
        for index in 0..self.sessions.len() {
            let owner = &self.sessions[index];
            if owner.scope.provider == provider
                && owner.scope.project == path
                && !owner.detached()
                && !owner.forgotten()
                && owner.remote_id.as_deref() != Some(child)
                && !self.subagent_needs_input(index, child)
            {
                self.sessions[index]
                    .conversation
                    .finish_subagent(child, status, at, message);
            }
        }
    }

    /// Resolve the current task again at activation, then use the existing
    /// scoped resume path. Merely rendering a task never loads a child session.
    pub fn open_subagent(&mut self, parent: usize, entry_id: &str) -> Option<usize> {
        let index = self.resolve_subagent(parent, entry_id)?;
        self.select(index);
        Some(index)
    }

    /// Load the linked child's history in place, without selecting it or marking it read.
    pub fn peek_subagent(&mut self, parent: usize, entry_id: &str) -> Option<usize> {
        let index = self.resolve_subagent(parent, entry_id)?;
        if !self.sessions[index].loaded() || self.sessions[index].disconnected {
            self.refresh(index);
        }
        Some(index)
    }

    /// Interrupt a running child subagent without switching away from the parent session.
    pub fn stop_subagent(&mut self, parent: usize, entry_id: &str) -> bool {
        if !self.sessions.get(parent).is_some_and(|owner| {
            owner.interactive()
                && crate::application::subagents::running_entries(&owner.conversation.entries)
                    .any(|entry| entry.id == entry_id)
        }) {
            return false;
        }
        let Some(index) = self.resolve_subagent(parent, entry_id) else {
            return false;
        };
        let session = &self.sessions[index];
        if !session.interactive() || session.stopping() || session.submitting() {
            return false;
        }
        let Some(key) = session.key() else {
            return false;
        };
        self.stop_provider(index, key);
        true
    }

    /// Interrupt every running child and nested subagent spawned under `parent`.
    pub fn stop_all_subagents(&mut self, parent: usize) -> usize {
        let mut visited = std::collections::HashSet::new();
        self.stop_subagents_tree(parent, &mut visited)
    }

    fn stop_subagents_tree(
        &mut self,
        parent: usize,
        visited: &mut std::collections::HashSet<usize>,
    ) -> usize {
        if !visited.insert(parent) {
            return 0;
        }
        let Some(owner) = self.sessions.get(parent).filter(|s| s.interactive()) else {
            return 0;
        };
        let mut children = std::collections::HashSet::new();
        let running: Vec<_> =
            crate::application::subagents::running_entries(&owner.conversation.entries)
                .rev()
                .filter(|e| {
                    children.insert(crate::application::subagents::child_id(e).unwrap_or(&e.id))
                })
                .map(|e| e.id.clone())
                .collect();
        let loaded_children: Vec<usize> = owner
            .conversation
            .entries
            .iter()
            .filter_map(crate::application::subagents::child_id)
            .filter_map(|id| self.subagent_session(parent, id))
            .collect();
        let mut stopped = 0;
        for child_idx in loaded_children {
            stopped += self.stop_subagents_tree(child_idx, visited);
        }
        for id in running {
            if self.stop_subagent(parent, &id) {
                stopped += 1;
            }
        }
        stopped
    }

    pub fn subagent_session(&self, parent: usize, child_id: &str) -> Option<usize> {
        let owner = self.sessions.get(parent)?;
        self.sessions.iter().position(|s| {
            !s.forgotten()
                && !s.archived()
                && s.scope == owner.scope
                && s.remote_id.as_deref() == Some(child_id)
        })
    }

    pub fn subagent_needs_input(&self, parent: usize, child_id: &str) -> bool {
        let Some(owner) = self.sessions.get(parent) else {
            return false;
        };
        let provider = owner.scope.provider.as_str();
        self.approvals.iter().any(|p| {
            p.provider == provider
                && p.project_path == owner.scope.project
                && p.session_id.as_deref() == Some(child_id)
        }) || self.questions.iter().any(|p| {
            p.provider == provider
                && p.project_path == owner.scope.project
                && p.session_id == child_id
        })
    }

    pub fn subagent_input_count(&self, parent: usize) -> usize {
        let mut visited = std::collections::HashSet::new();
        let mut waiting = std::collections::HashSet::new();
        self.collect_waiting_subagents(parent, &mut visited, &mut waiting);
        waiting.len()
    }

    fn collect_waiting_subagents(
        &self,
        parent: usize,
        visited: &mut std::collections::HashSet<usize>,
        waiting: &mut std::collections::HashSet<String>,
    ) {
        if !visited.insert(parent) {
            return;
        }
        let Some(owner) = self.sessions.get(parent) else {
            return;
        };
        for child_id in owner
            .conversation
            .entries
            .iter()
            .filter_map(crate::application::subagents::child_id)
        {
            if self.subagent_needs_input(parent, child_id) {
                waiting.insert(child_id.to_owned());
            }
            if let Some(child_idx) = self.subagent_session(parent, child_id) {
                self.collect_waiting_subagents(child_idx, visited, waiting);
            }
        }
    }

    fn resolve_subagent(&mut self, parent: usize, entry_id: &str) -> Option<usize> {
        let owner = self.sessions.get(parent)?;
        if owner.forgotten() {
            return None;
        }
        let entry = owner
            .conversation
            .entries
            .iter()
            .find(|e| e.id == entry_id)?;
        let task = Subagent::from_entry(entry)?;
        let child = task.session_id?;
        let scope = owner.previous_scope(entry).unwrap_or(&owner.scope).clone();
        let key = SessionKey {
            scope: scope.clone(),
            id: child.clone(),
        };
        if !matches!(scope.provider, Provider::OpenCode | Provider::Codex)
            || owner.has_previous_key(&key)
            || (scope == owner.scope && owner.remote_id.as_deref() == Some(&child))
        {
            return None;
        }
        let existing = self.sessions.iter().position(|s| {
            (s.scope == scope && s.remote_id.as_deref() == Some(&child)) || s.has_previous_key(&key)
        });
        let origin = SessionOrigin::Subagent {
            parent_remote_id: owner.remote_id.clone().unwrap_or_default(),
            entry_id: entry_id.to_owned(),
        };
        let index = if let Some(index) = existing {
            if self.sessions[index].forgotten() || self.sessions[index].archived() {
                return None;
            }
            if self.sessions[index].origin.is_none() {
                self.sessions[index].origin = Some(origin);
            }
            index
        } else {
            let mut session = Session::new(scope);
            session.remote_id = Some(child);
            session.title = task.description;
            session.origin = Some(origin);
            session.invalidate_history();
            let index = self.sessions.len();
            self.sessions.push(session);
            index
        };
        Some(index)
    }

    pub fn subagent_parent(&self, child: usize) -> Option<usize> {
        let child = self.sessions.get(child)?;
        if let Some(SessionOrigin::Subagent {
            parent_remote_id, ..
        }) = &child.origin
        {
            if let Some(parent) = self.sessions.iter().position(|parent| {
                !parent.forgotten()
                    && !parent.archived()
                    && parent.scope == child.scope
                    && parent.remote_id.as_deref() == Some(parent_remote_id.as_str())
            }) {
                return Some(parent);
            }
        }
        let id = child.remote_id.as_deref()?;
        if !crate::application::subagents::valid_id(id) {
            return None;
        }
        self.sessions.iter().position(|parent| {
            !parent.forgotten()
                && !parent.archived()
                && (parent.scope != child.scope || parent.remote_id != child.remote_id)
                && parent.conversation.entries.iter().any(|entry| {
                    parent.previous_scope(entry).unwrap_or(&parent.scope) == &child.scope
                        && crate::application::subagents::child_id(entry) == Some(id)
                })
        })
    }
}

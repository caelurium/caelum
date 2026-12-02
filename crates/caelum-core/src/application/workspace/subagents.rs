use super::{Session, Workspace};
use crate::application::{subagents::Subagent, Provider, SessionKey};

impl Workspace {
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
        let Some(index) = self.resolve_subagent(parent, entry_id) else {
            return false;
        };
        let Some(key) = self.sessions[index].key() else {
            return false;
        };
        self.request(
            crate::application::Command::Cancel(key),
            super::Pending::Cancel(index),
        );
        true
    }

    /// Interrupt every running child subagent spawned by `parent`.
    pub fn stop_all_subagents(&mut self, parent: usize) -> usize {
        let Some(owner) = self.sessions.get(parent) else {
            return 0;
        };
        let ids: Vec<String> = owner
            .conversation
            .entries
            .iter()
            .filter(|e| e.name == "subagent" && !e.complete())
            .map(|e| e.id.clone())
            .collect();
        let mut stopped = 0;
        for id in ids {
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
        let Some(owner) = self.sessions.get(parent) else {
            return 0;
        };
        owner
            .conversation
            .entries
            .iter()
            .filter_map(crate::application::subagents::child_id)
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .filter(|id| self.subagent_needs_input(parent, id))
            .count()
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
        if scope.provider != Provider::OpenCode
            || owner.has_previous_key(&key)
            || (scope == owner.scope && owner.remote_id.as_deref() == Some(&child))
        {
            return None;
        }
        let existing = self.sessions.iter().position(|s| {
            (s.scope == scope && s.remote_id.as_deref() == Some(&child)) || s.has_previous_key(&key)
        });
        let origin = caelum_protocol::SessionOrigin::Subagent {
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
        if let Some(caelum_protocol::SessionOrigin::Subagent {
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

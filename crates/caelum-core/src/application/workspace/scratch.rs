//! Unbound ("General") scratch sessions that can be promoted to a project at any time.
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use super::Workspace;
use crate::application::{Provider, Scope, Store};

static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(1);

fn scratch_root() -> PathBuf {
    let state = Store::default_path();
    let base = state
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    base.join("scratch")
}

pub(super) fn is_scratch(project: &str) -> bool {
    let path = Path::new(project);
    let root = scratch_root();
    // Project::open resolves symlinks, while a General session stores the allocated path.
    path.starts_with(&root) || root.canonicalize().is_ok_and(|root| path.starts_with(root))
}

/// Shared scratch directory used for Home's model/provider choice scope when no project is picked.
pub fn home_scratch_path() -> String {
    let dir = scratch_root().join("general");
    let _ = fs::create_dir_all(&dir);
    dir.to_string_lossy().into_owned()
}

/// Allocates a fresh isolated scratch directory for a new unbound General session.
pub fn new_session_dir() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let seq = SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = scratch_root().join(format!("general-{now}-{seq}"));
    let _ = fs::create_dir_all(&dir);
    dir.to_string_lossy().into_owned()
}

impl Workspace {
    /// Creates and selects a new unbound General session backed by an isolated scratch directory.
    pub fn new_general_session(&mut self, provider: Provider) -> usize {
        let index = self.new_background_general_session(provider);
        self.select(index);
        index
    }

    /// Create a General composer for a split without selecting it in the primary pane.
    pub fn new_background_general_session(&mut self, provider: Provider) -> usize {
        let scope = Scope {
            project: new_session_dir(),
            provider,
        };
        let index = self.append_session(scope.clone());
        self.sessions[index].unbound = true;
        self.refresh_choices_for(scope);
        index
    }

    /// Returns whether an unbound session can currently be attached to a project.
    pub fn can_attach_to_project(&self, index: usize) -> bool {
        self.can_switch_backend(index) && self.sessions[index].unbound
    }

    /// Promotes an unbound General session into `project`.
    /// Draft-only sessions rebind in place; active threads retain their visible transcript and
    /// hand off conversation context into a new provider session scoped to `project`.
    pub fn attach_to_project(&mut self, index: usize, project: String) -> bool {
        if !self.can_attach_to_project(index)
            || project.trim().is_empty()
            || self.worktree_prune_blocker(&project).is_some()
        {
            return false;
        }
        let provider = self.sessions[index].scope.provider;
        let scope = Scope {
            provider,
            project: project.clone(),
        };
        let s = &mut self.sessions[index];
        if s.remote_id.is_some() {
            s.detach_backend();
            s.options_dirty = true;
        }
        s.scope = scope.clone();
        s.unbound = false;
        s.error = None;
        s.revision += 1;
        self.active_project = Some(project.clone());
        self.remembered.insert(project.clone(), index);
        self.remembered_checkouts.insert(project, index);
        self.refresh_choices_for(scope);
        true
    }
}

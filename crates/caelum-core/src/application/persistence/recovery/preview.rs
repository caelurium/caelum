use super::{Snapshot, Store};
use crate::application::{Provider, SavedSession};
use std::{collections::BTreeSet, fs, path::Path, sync::Arc};

/// The exact candidate the user reviewed, independent of later file changes.
pub struct RecoveryPreview {
    pub(super) state: Snapshot,
    pub missing: Vec<String>,
    pub drafts: usize,
    pub queued: usize,
    pub links: usize,
}

impl RecoveryPreview {
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let state = Store::decode(&bytes)?;
        if !state.recoverable() {
            return Err("This file contains no recoverable workspace data.".into());
        }
        Ok(Self::new(state))
    }

    pub fn new(mut state: Snapshot) -> Self {
        state.recovered = true;
        state.selected = None;
        state.remote.selected = None;
        state.preferences.trusted_worktree_setup.clear();
        state.preferences.weekly_worktree_cleanup = false;
        let mut drafts =
            usize::from(!state.home.text.is_empty() || !state.home.attachments.is_empty());
        let mut queued = 0;
        let mut links = 0;
        for s in &mut state.sessions {
            s.auto_resume = Default::default();
            drafts += usize::from(!s.draft.is_empty() || !s.attachments.is_empty());
            drafts += usize::from(s.failed_prompt.is_some());
            queued += s.queue.len() + usize::from(s.pending_submission.is_some());
            links += usize::from(s.remote_id.is_some()) + s.previous_threads.len();
        }
        for c in state.remote.checkouts.values_mut() {
            c.pinned_stats = false;
            for t in std::iter::once(&mut c.thread).chain(&mut c.other_threads) {
                drafts += usize::from(!t.draft.is_empty());
                links += usize::from(t.conversation().is_some());
                t.finish_turn();
            }
        }
        let missing = local_paths(&state)
            .into_iter()
            .filter(|path| !Path::new(path).is_dir())
            .map(str::to_owned)
            .collect();
        Self {
            state,
            missing,
            drafts,
            queued,
            links,
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.state
    }

    pub fn uses(&self, provider: Provider) -> bool {
        self.state.preferences.default_provider == provider
            || self.state.home.provider == Some(provider)
            || self
                .state
                .sessions
                .iter()
                .any(|s| local(s) && s.scope.provider == provider)
    }

    /// Provider IDs are not interchangeable. Only change unlinked drafts and
    /// new-session defaults; linked sessions can reconnect after installation.
    pub fn use_for_drafts(&mut self, from: Provider, to: Provider) {
        let state = &mut self.state;
        if state.preferences.default_provider == from {
            state.preferences.default_provider = to;
        }
        if state.home.provider == Some(from) {
            state.home.provider = Some(to);
            state.home.options = Default::default();
        }
        for s in &mut state.sessions {
            if local(s) && s.scope.provider == from && s.remote_id.is_none() {
                s.scope.provider = to;
                s.options = Default::default();
                for prompt in s.queue.iter_mut().chain(&mut s.pending_submission) {
                    prompt.options = Default::default();
                }
            }
        }
    }

    /// Relink only the exact missing mount, never other worktrees by prefix.
    pub fn locate(&mut self, old: &str, directory: &Path) -> Result<(), String> {
        let path = directory.canonicalize().map_err(|e| e.to_string())?;
        let new = path.to_str().ok_or("Expected a UTF-8 checkout path")?;
        let state = &mut self.state;
        if !path.is_dir() || !self.missing.iter().any(|s| s == old) {
            return Err("Select a folder for a missing checkout.".into());
        }
        if new != old && local_paths(state).contains(new) {
            return Err("That checkout already belongs to the workspace.".into());
        }
        let change = |p: &mut String| {
            if p == old {
                *p = new.to_owned();
            }
        };
        for project in &mut state.projects {
            change(&mut project.path);
        }
        for session in &mut state.sessions {
            change(&mut session.scope.project);
            for binding in session.projects.iter_mut().flatten() {
                change(&mut binding.worktree);
            }
            for prior in Arc::make_mut(&mut session.previous_threads) {
                change(&mut prior.key.scope.project);
            }
            if let Some(caelum_protocol::SessionOrigin::PullRequestCheck { project, .. }) =
                &mut session.origin
            {
                change(project);
            }
        }
        if let Some(project) = &mut state.home.project {
            change(project);
        }
        for c in state.remote.checkouts.values_mut() {
            change(&mut c.source.project);
        }
        for source in state.remote.ssh_sources.values_mut() {
            change(&mut source.project);
        }
        for root in state.project_roots.values_mut() {
            change(root);
        }
        let p = &mut state.preferences;
        for group in p.project_groups.values_mut() {
            change(&mut group.worktree);
            for binding in &mut group.projects {
                change(&mut binding.worktree);
            }
        }
        for project in p.pinned_projects.iter_mut().chain(&mut p.project_order) {
            change(project);
        }
        fn rekey<T>(map: &mut std::collections::BTreeMap<String, T>, old: &str, new: &str) {
            if let Some(value) = map.remove(old) {
                map.insert(new.into(), value);
            }
        }
        rekey(&mut p.files, old, new);
        rekey(&mut p.worktree_expanded, old, new);
        rekey(&mut state.remembered, old, new);
        rekey(&mut state.remembered_checkouts, old, new);
        rekey(&mut state.project_roots, old, new);
        // A folder picked by the user is not automatically a managed worktree.
        state.managed_worktrees.remove(old);
        self.missing.retain(|s| s != old);
        Ok(())
    }

    /// Only the typed workspace projection crosses the export boundary. Exclude
    /// provider-owned inbox, chat, diagnostic and checkpoint contents.
    pub fn export(&self, path: &Path) -> Result<(), String> {
        let mut state = self.state.clone();
        for s in &mut state.sessions {
            s.brief = None;
            s.checkpoints.clear();
            s.inbox.clear();
            s.native_handoff = None;
            s.needs_context = false;
            for thread in Arc::make_mut(&mut s.previous_threads) {
                thread.context = Default::default();
            }
            if !s.manual_title {
                s.title = "Restored session".into();
            }
        }
        for machine in state.remote.ssh_machines.values() {
            machine.validate()?;
        }
        for c in state.remote.checkouts.values_mut() {
            c.source.environment = None;
            let repository = &mut c.source.repository;
            if repository.contains("://") {
                let mut url = reqwest::Url::parse(repository).map_err(|e| e.to_string())?;
                url.set_password(None)
                    .map_err(|_| "Invalid repository address")?;
                url.set_username("")
                    .map_err(|_| "Invalid repository address")?;
                url.set_query(None);
                url.set_fragment(None);
                *repository = url.into();
            }
            if let crate::remote::Phase::Create(plan) = &mut c.phase {
                plan.token = uuid::Uuid::new_v4().to_string();
            }
            for t in std::iter::once(&mut c.thread).chain(&mut c.other_threads) {
                t.strip_history();
            }
        }
        let bytes = state.validated_bytes()?;
        // Never clobber a workspace, backup, or arbitrary existing file via export.
        let mut temp =
            tempfile::NamedTempFile::new_in(super::parent(path)).map_err(|e| e.to_string())?;
        use std::io::Write;
        temp.write_all(&bytes).map_err(|e| e.to_string())?;
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        temp.persist_noclobber(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn local(s: &SavedSession) -> bool {
    crate::remote::native::checkout_id(&s.scope.project).is_none()
}

fn local_paths(state: &Snapshot) -> BTreeSet<&str> {
    state
        .projects
        .iter()
        .map(|p| &p.path)
        .chain(
            state
                .sessions
                .iter()
                .filter(|s| !s.unbound)
                .map(|s| &s.scope.project),
        )
        .chain(
            state
                .sessions
                .iter()
                .flat_map(|s| s.projects.iter().flatten().map(|b| &b.worktree)),
        )
        .chain(state.preferences.project_groups.values().flat_map(|group| {
            std::iter::once(&group.worktree).chain(group.projects.iter().map(|b| &b.worktree))
        }))
        .chain(&state.home.project)
        .chain(state.project_roots.keys())
        .chain(state.project_roots.values())
        .chain(state.preferences.files.keys())
        .map(String::as_str)
        .filter(|p| Path::new(p).is_absolute())
        .collect()
}

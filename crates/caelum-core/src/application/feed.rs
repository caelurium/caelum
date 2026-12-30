//! Session discovery order is independent of navigation and streamed token arrival.
use super::{Session, Task, Workspace};
use serde::{Deserialize, Serialize};

mod active;
mod rows;
pub use active::OverviewActivity;
pub use active::SessionBucket;
pub use rows::{FeedSession, StreamProgress};

const DAY_MS: u64 = 86_400_000;

/// Daily session activity over the past 14 days, with trend vs the preceding 14 days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityHistogram {
    pub days: [u32; 14],
    pub total: u32,
    pub delta_percent: Option<i32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionScope {
    #[default]
    AllProjects,
    CurrentProject,
}

impl Session {
    pub fn display_title(&self) -> &str {
        if self.composer_draft() {
            if let Some(line) = self.draft.lines().map(str::trim).find(|s| !s.is_empty()) {
                return line;
            }
        }
        if self.title.trim().is_empty() {
            "Untitled session"
        } else {
            &self.title
        }
    }

    /// The saved origin is still available when the parent is archived or not yet loaded.
    pub fn child_source(&self) -> Option<String> {
        use caelum_protocol::SessionOrigin;
        match self.origin.as_ref()? {
            SessionOrigin::PullRequestCheck { pr_number, .. } => Some(format!("PR #{pr_number}")),
            SessionOrigin::Subagent { .. } => Some("Subagent".into()),
            SessionOrigin::Orchestration { .. } => None,
        }
    }
}

impl Workspace {
    pub fn discover_open_sessions(&mut self) {
        let scopes: Vec<_> = self
            .projects
            .iter()
            .flat_map(|p| super::Scope::for_project(&p.path))
            .collect();
        self.discover_session_lists(scopes);
    }

    /// Open local pairings take precedence. Standalone SSH sessions share a
    /// machine heading, while Git and providers keep their exact checkout keys.
    pub fn session_group<'a>(&'a self, path: &'a str) -> &'a str {
        if let Some(source) = self
            .ssh_source(path)
            .filter(|source| self.projects.iter().any(|p| p.path == *source))
        {
            return self.group_path(source);
        }
        self.remote
            .saved
            .ssh_group(path)
            .unwrap_or_else(|| self.group_path(path))
    }

    /// History belongs to the same project group as the sidebar. Include
    /// saved worktrees even if their checkout is currently unavailable.
    pub(super) fn scope_usage(&self, filter: &mut caelum_protocol::OpenCodeStatsFilter) {
        let Some(path) = filter.project.as_deref() else {
            return;
        };
        let root = self.session_group(path);
        let local = self
            .project_roots
            .iter()
            .filter(|(_, owner)| *owner == root)
            .map(|(path, _)| path.clone());
        let remote = self
            .remote
            .saved
            .checkouts
            .keys()
            .map(|id| crate::remote::native::project_key(id))
            .chain(self.sessions.iter().filter_map(|session| {
                let path = &session.scope.project;
                crate::remote::native::checkout_id(path).map(|_| path.clone())
            }))
            .filter(|path| self.session_group(path) == root);
        filter
            .checkouts
            .extend(local.chain(remote).filter(|path| path != root));
        filter.checkouts.sort();
        filter.checkouts.dedup();
        filter.project = Some(root.to_owned());
    }

    /// A VM has its own checkout, but its feed scope belongs to the source project group.
    pub fn feed_project<'a>(&'a self, filter: Option<&'a str>) -> Option<&'a str> {
        filter
            .or_else(|| {
                if self.preferences.session_scope != SessionScope::CurrentProject {
                    return None;
                }
                self.active_project.as_deref().or_else(|| {
                    let id = self.remote.saved.selected.as_ref()?;
                    Some(self.remote.saved.checkouts.get(id)?.source.project.as_str())
                })
            })
            .map(|p| self.session_group(p))
    }

    /// Shared scope for the session feed and its pull requests, including linked checkouts.
    pub fn feed_includes_project(&self, path: &str, project: Option<&str>) -> bool {
        self.project_is_open(path) && self.in_feed_group(path, self.feed_project(project))
    }

    fn in_feed_group(&self, path: &str, group: Option<&str>) -> bool {
        match group {
            Some(project) => self.session_group(path) == project,
            // A personal checkout needs no local project group; keep it
            // visible when the current project filter has nothing to name.
            None => {
                self.preferences.session_scope == SessionScope::AllProjects
                    || self
                        .native_checkout(path)
                        .is_some_and(|c| c.ssh_machine_id().is_some())
            }
        }
    }

    /// These paths are already open. Don't search the project list again for each one.
    pub fn feed_projects<'a>(
        &'a self,
        project: Option<&'a str>,
    ) -> impl Iterator<Item = &'a str> + Clone {
        let group = self.feed_project(project);
        self.projects
            .iter()
            .map(|p| p.path.as_str())
            .filter(move |path| self.in_feed_group(path, group))
    }

    /// Refresh even when Git's branch is unchanged, without changing session ownership.
    pub fn refresh_feed_pull_requests(&mut self, project: Option<&str>) {
        let paths: Vec<_> = self.feed_projects(project).map(str::to_owned).collect();
        for path in paths {
            let mut branches: std::collections::BTreeSet<_> =
                self.services.pull_request_branches(&path).collect();
            if let Some(branch) = self
                .services
                .checkouts
                .get(&path)
                .and_then(|c| c.git.as_ref())
                .and_then(|g| g.branch.clone())
            {
                branches.insert(branch);
            }
            for session in self
                .sessions
                .iter()
                .filter(|s| !s.forgotten() && s.scope.project == path)
            {
                if let Some(branch) = self.session_branch(session) {
                    branches.insert(branch.to_owned());
                }
                if let Some(details) = &session.details {
                    branches.extend(details.branch.iter().cloned());
                    branches.extend(details.branches.iter().cloned());
                }
            }
            self.task(Task::Git {
                project: path.clone(),
            });
            for branch in branches {
                self.task(Task::Discover {
                    project: path.clone(),
                    branch,
                });
            }
        }
    }

    /// Return stable local identities, including linked checkouts of each project.
    /// A temporary project filter overrides the saved scope without changing it.
    pub fn session_feed(&self, project: Option<&str>, query: &str, archived: bool) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        let include_unbound = self.feed_project(project).is_none();
        let mut indices: Vec<_> = self
            .matching_local_sessions(
                |path| self.feed_includes_project(path, project),
                include_unbound,
                &query,
                archived,
            )
            .map(|(index, _)| index)
            .collect();
        indices.sort_by_key(|&index| {
            let session = &self.sessions[index];
            (
                std::cmp::Reverse((!archived && session.pinned, session.last_activity)),
                index,
            )
        });
        indices
    }

    fn matching_local_sessions<'a>(
        &'a self,
        includes: impl Fn(&str) -> bool + 'a,
        include_unbound: bool,
        query: &'a str,
        archived: bool,
    ) -> impl Iterator<Item = (usize, &'a Session)> + 'a {
        // Pre-index subagent children in a single pass instead of calling `subagent_parent`
        // (which is O(S * E)) for every session in the filter below.
        let needs_subagent_scan = self.sessions.iter().any(|s| {
            !s.forgotten()
                && s.archived() == archived
                && !s.is_subagent()
                && s.remote_id
                    .as_deref()
                    .is_some_and(crate::application::subagents::valid_id)
        });
        let hidden_subagents: std::collections::HashSet<(&super::Scope, &str)> =
            if needs_subagent_scan {
                let mut set = std::collections::HashSet::new();
                for parent in &self.sessions {
                    if parent.forgotten() || parent.archived() {
                        continue;
                    }
                    for entry in &parent.conversation.entries {
                        if let Some(id) = crate::application::subagents::child_id(entry) {
                            let scope = parent.previous_scope(entry).unwrap_or(&parent.scope);
                            if parent.scope != *scope || parent.remote_id.as_deref() != Some(id) {
                                set.insert((scope, id));
                            }
                        }
                    }
                }
                set
            } else {
                std::collections::HashSet::new()
            };
        self.sessions
            .iter()
            .enumerate()
            .filter(move |(_, session)| {
                !session.forgotten()
                    && !session.is_subagent()
                    && !session
                        .remote_id
                        .as_deref()
                        .is_some_and(|id| hidden_subagents.contains(&(&session.scope, id)))
                    && session.archived() == archived
                    && if session.unbound {
                        include_unbound
                    } else {
                        includes(&session.scope.project)
                    }
                    && self.session_matches(session, query)
            })
    }

    /// Search the same names as the thread row and the full SSH details behind it.
    pub fn session_matches(&self, session: &Session, lowercase_query: &str) -> bool {
        if lowercase_query.is_empty() {
            return true;
        }
        let path = &session.scope.project;
        let project = if session.unbound {
            "Chats"
        } else {
            let group = self.session_group(path);
            self.projects
                .iter()
                .find(|p| p.path == group)
                .map_or("", |p| p.name.as_str())
        };
        let checkout = self.native_checkout(path);
        let machine = match checkout {
            Some(c) if c.ssh_machine_id().is_some() => "SSH",
            Some(_) => "VM",
            None => "",
        };
        let address = checkout
            .and_then(|c| c.ssh_machine_id())
            .and_then(|id| self.remote.saved.ssh_machines.get(id))
            .map(|m| m.display_address())
            .unwrap_or_default();
        let mut fields = format!(
            "{} {} {path} {project} {} {} {machine} {} {address} {} {}",
            session.display_title(),
            session.scope.provider.as_str(),
            self.session_branch(session).unwrap_or_default(),
            self.session_worktree(session).unwrap_or_default(),
            checkout.map_or("", |c| c.title()),
            checkout.and_then(|c| c.root.as_deref()).unwrap_or_default(),
            checkout.map_or("", |c| &c.source.repository),
        );
        for field in [session.focus_progress(), session.focus_next()]
            .into_iter()
            .flatten()
        {
            fields.push(' ');
            fields.push_str(field);
        }
        for binding in session.projects.iter().flatten() {
            fields.push(' ');
            fields.push_str(&self.checkout_directory(&binding.worktree));
            if let Some(project) = self.projects.iter().find(|p| p.path == binding.worktree) {
                fields.push(' ');
                fields.push_str(&project.name);
            }
            if let Some(branch) = self
                .services
                .checkouts
                .get(&binding.worktree)
                .and_then(|c| c.git.as_ref())
                .and_then(|g| g.branch.as_deref())
            {
                fields.push(' ');
                fields.push_str(branch);
            }
        }
        if let Some(source) = session.child_source() {
            fields.push_str(" child ");
            fields.push_str(&source);
            if let Some(caelum_protocol::SessionOrigin::PullRequestCheck { check_name, .. }) =
                &session.origin
            {
                fields.push(' ');
                fields.push_str(check_name);
            }
        }
        let fields = fields.to_lowercase();
        lowercase_query
            .split_whitespace()
            .all(|term| fields.contains(term))
    }

    /// SSH worktree discovery can finish before Git status for this provider lane.
    pub fn ssh_worktree_branch(&self, project: &str) -> Option<&str> {
        let checkout = self.services.checkouts.get(project)?;
        if checkout.ssh_worktrees.is_empty() {
            return None;
        }
        let root = self.native_checkout(project)?.root.as_deref()?;
        checkout
            .ssh_worktrees
            .iter()
            .find_map(|(branch, path)| (path == root).then_some(branch.as_str()))
    }

    pub fn session_branch<'a>(&'a self, session: &'a Session) -> Option<&'a str> {
        if !session.archived() {
            if let Some(git) = self
                .services
                .checkouts
                .get(&session.scope.project)
                .and_then(|checkout| checkout.git.as_ref())
            {
                return git.branch.as_deref();
            }
            if let Some(branch) = self.ssh_worktree_branch(&session.scope.project) {
                return Some(branch);
            }
        }
        session
            .details
            .as_ref()
            .and_then(|d| d.branch.as_deref())
            .or_else(|| {
                self.services
                    .checkouts
                    .get(&session.scope.project)?
                    .git
                    .as_ref()?
                    .branch
                    .as_deref()
            })
            .or_else(|| {
                self.services
                    .worktrees(&session.scope.project)?
                    .worktrees
                    .iter()
                    .find(|tree| tree.project.path == session.scope.project)?
                    .branch
                    .as_deref()
            })
            .or_else(|| self.native_checkout(&session.scope.project)?.branch())
    }

    pub fn session_worktree<'a>(&'a self, session: &'a Session) -> Option<&'a str> {
        let path = &session.scope.project;
        if let Some(checkout) = self.native_checkout(path) {
            if checkout.ssh_machine_id().is_some() {
                return checkout.personal_folder();
            }
            return Some(checkout.title());
        }
        if self.group_path(path) == path {
            return None;
        }
        self.services
            .worktrees(path)
            .and_then(|trees| trees.worktrees.iter().find(|t| t.project.path == *path))
            .and_then(|tree| tree.label.as_deref())
            .or_else(|| path.rsplit('/').next())
    }

    /// 14-day activity counts across open projects (oldest day first, today last).
    pub fn activity_histogram(&self, now_ms: u64) -> ActivityHistogram {
        let mut days = [0u32; 14];
        let mut prior = 0u32;
        let record = |at: Option<u64>, days: &mut [u32; 14], prior: &mut u32| {
            let Some(at) = at else {
                return;
            };
            let age_days = now_ms.saturating_sub(at) / DAY_MS;
            if age_days < 14 {
                days[13 - age_days as usize] += 1;
            } else if age_days < 28 {
                *prior += 1;
            }
        };
        for session in &self.sessions {
            if !session.forgotten() && self.project_is_open(&session.scope.project) {
                record(session.last_activity, &mut days, &mut prior);
            }
        }
        for checkout in self.remote.saved.checkouts.values() {
            if !self.project_is_open(&checkout.source.project) {
                continue;
            }
            let personal = checkout.ssh_machine_id().is_some();
            for thread in checkout.threads() {
                // Native personal sessions record their own activity.
                if personal {
                    continue;
                }
                record(thread.last_activity, &mut days, &mut prior);
            }
        }
        let total: u32 = days.iter().sum();
        let delta_percent = if prior >= 5 {
            Some(((total as i64 - prior as i64) * 100 / prior as i64) as i32)
        } else {
            None
        };
        ActivityHistogram {
            days,
            total,
            delta_percent,
        }
    }
}

#[cfg(test)]
mod tests;

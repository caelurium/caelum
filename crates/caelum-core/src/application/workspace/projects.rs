use super::{Pending, Workspace};
use crate::application::{Command, Provider, Reply, Scope, Task};

#[derive(Clone, Copy)]
pub enum ProjectMove {
    Up,
    Down,
}

impl Workspace {
    fn project_step(&self, path: &str, direction: ProjectMove) -> Option<(usize, usize)> {
        let mut roots = self
            .projects
            .iter()
            .enumerate()
            .filter(|(_, p)| self.group_path(&p.path) == p.path);
        match direction {
            ProjectMove::Up => {
                let (i, _) = roots.rfind(|(_, p)| p.path == path)?;
                Some((i, roots.next_back()?.0))
            }
            ProjectMove::Down => {
                let (i, _) = roots.find(|(_, p)| p.path == path)?;
                Some((i, roots.next()?.0))
            }
        }
    }

    pub fn can_move_project(&self, path: &str, direction: ProjectMove) -> bool {
        self.project_step(path, direction).is_some()
    }

    /// The switcher shows all local roots, including projects with no threads.
    pub fn move_project(&mut self, path: &str, direction: ProjectMove) {
        if let Some((i, neighbor)) = self.project_step(path, direction) {
            self.projects.swap(i, neighbor);
            let roots: Vec<_> = self
                .projects
                .iter()
                .filter(|p| self.group_path(&p.path) == p.path)
                .map(|p| p.path.clone())
                .collect();
            self.remember_project_order(&roots);
        }
    }

    /// Only reorder the switcher slots represented in the sidebar. Worktrees,
    /// empty projects and projects with only pinned threads keep their places.
    pub fn order_project_groups(&mut self, paths: &[String]) {
        let ranks: std::collections::HashMap<_, _> =
            paths.iter().enumerate().map(|(i, p)| (p, i)).collect();
        let mut roots: Vec<_> = self
            .projects
            .iter()
            .filter(|p| ranks.contains_key(&p.path))
            .cloned()
            .collect();
        roots.sort_by_key(|p| ranks[&p.path]);
        let slots = self
            .projects
            .iter_mut()
            .filter(|p| ranks.contains_key(&p.path));
        for (slot, root) in slots.zip(roots) {
            *slot = root;
        }
        self.remember_project_order(paths);
    }

    // The switcher omits General and standalone SSH groups; the sidebar can
    // temporarily omit any root. Keep absent groups in their saved slots.
    fn remember_project_order(&mut self, paths: &[String]) {
        let saved = &mut self.preferences.project_order;
        let mut ordered = paths.iter();
        for (slot, next) in saved
            .iter_mut()
            .filter(|p| paths.contains(p))
            .zip(&mut ordered)
        {
            slot.clone_from(next);
        }
        saved.extend(ordered.cloned());
    }

    pub fn opening_project(&self) -> bool {
        self.project_open.is_some()
    }

    pub fn project_open_request(&self) -> Option<u64> {
        self.project_open
    }

    pub fn dismiss_project_open(&mut self, request: u64) {
        if self.project_open == Some(request) {
            self.project_open = None;
        }
    }

    pub fn open_project(&mut self, path: String) {
        self.begin_project_open(path, None);
    }

    pub fn launch_project(&mut self, path: String, provider: Provider) {
        self.begin_project_open(path, Some(provider));
    }

    fn begin_project_open(&mut self, path: String, provider: Option<Provider>) {
        self.notifications.cancel();
        self.error = None;
        self.project_open = Some(self.request(
            Command::Open(path),
            Pending::Open(provider, self.navigation),
        ));
    }

    pub(super) fn complete_project_open(
        &mut self,
        request: u64,
        provider: Option<Provider>,
        navigation: u64,
        result: Result<Reply, String>,
    ) {
        let current = self.project_open == Some(request);
        if current {
            self.project_open = None;
        }
        let project = match result {
            Ok(Reply::Project(project)) => project,
            result => {
                if current {
                    self.error = Some(
                        result
                            .err()
                            .unwrap_or_else(|| "Unexpected project response".into()),
                    );
                }
                return;
            }
        };
        if self.closed_since(&project.path, request) {
            return;
        }
        if !self.projects.iter().any(|p| p.path == project.path) {
            // On reopen the sidebar remembers this root's slot. Insert it
            // before the same neighbour in the switcher.
            let order = &self.preferences.project_order;
            let slot = order
                .iter()
                .position(|p| *p == project.path)
                .and_then(|i| {
                    self.projects
                        .iter()
                        .position(|p| order[i + 1..].contains(&p.path))
                })
                .unwrap_or(self.projects.len());
            self.projects.insert(slot, project.clone());
        }
        let details = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(i, s)| {
                self.group_path(&s.scope.project) == self.group_path(&project.path)
                    && s.remote_id.is_some()
                    && s.details.is_none()
                    && !self.detail_queue.contains(i)
                    && !self
                        .pending
                        .values()
                        .any(|p| matches!(p, Pending::Details(index) if index == i))
            })
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        self.detail_queue.extend(details);
        if current && navigation == self.navigation {
            self.select_project(&project.path);
            if let Some(provider) = provider {
                self.project_draft(Scope {
                    project: project.path,
                    provider,
                });
            }
            self.refresh_project();
        }
    }

    fn best_project_session(&self, path: &str) -> Option<usize> {
        let remembered = self.remembered.get(path).copied();
        self.sessions
            .iter()
            .enumerate()
            .filter(|(_, session)| {
                !session.archived()
                    && !session.forgotten()
                    && !session.archiving()
                    && !session.deleting()
                    && (session.scope.project == path
                        || (crate::remote::native::checkout_id(&session.scope.project).is_none()
                            && self.group_path(&session.scope.project) == path))
            })
            .max_by_key(|(index, session)| {
                (
                    session.has_context(),
                    remembered == Some(*index),
                    session.last_activity,
                    *index,
                )
            })
            .map(|(index, _)| index)
    }

    /// Restore this project's conversation, including its linked worktrees. Existing
    /// context takes precedence over an empty placeholder created before discovery.
    pub fn select_project(&mut self, path: &str) -> bool {
        if !self.projects.iter().any(|project| project.path == path) {
            return false;
        }
        if let Some(index) = self.best_project_session(path) {
            self.select(index);
        } else {
            let provider = self.project_default_provider(path);
            self.new_session(Scope {
                project: path.into(),
                provider,
            });
        }
        true
    }

    /// Resolve (or create) a session for `path` to display in a split pane without
    /// replacing the primary pane's selected session.
    pub fn project_session_for_split(&mut self, path: &str) -> Option<usize> {
        if !self.projects.iter().any(|project| project.path == path) {
            return None;
        }
        let Some(index) = self.best_project_session(path).filter(|&i| {
            self.selected != Some(i) && self.checkout_available(&self.sessions[i].scope.project)
        }) else {
            return self.checkout_session_for_split(path);
        };
        if !self.sessions[index].loaded() {
            self.refresh(index);
        }
        Some(index)
    }

    /// Resolve (or create) a session for an exact checkout/worktree `path` to display
    /// in a split pane without replacing the primary pane's selected session.
    pub fn checkout_session_for_split(&mut self, path: &str) -> Option<usize> {
        if !self.checkout_available(path) {
            return None;
        }
        let index = self.checkout_session(path).unwrap_or_else(|| {
            let provider = self.project_default_provider(path);
            self.new_background_session(Scope {
                project: path.into(),
                provider,
            })
        });
        if !self.sessions[index].loaded() {
            self.refresh(index);
        }
        Some(index)
    }

    /// Update `active_project` to match a focused split pane without changing `selected`.
    pub fn focus_project_context(&mut self, path: &str) {
        if self.active_project.as_deref() != Some(path)
            && (self.projects.iter().any(|project| project.path == path)
                || self.native_checkout(path).is_some())
        {
            self.active_project = Some(path.to_owned());
        }
    }

    pub(super) fn select_open_session_or_new(&mut self, preferred_project: &str, fallback: Scope) {
        let preferred_group = self.group_path(preferred_project).to_owned();
        let selected = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, session)| {
                !session.archived()
                    && !session.forgotten()
                    && !session.archiving()
                    && !session.deleting()
                    && self.project_is_open(&session.scope.project)
            })
            .max_by_key(|(index, session)| {
                (
                    session.has_context(),
                    self.group_path(&session.scope.project) == preferred_group,
                    session.scope.project == preferred_project,
                    *index,
                )
            })
            .map(|(index, _)| index);
        if let Some(index) = selected {
            self.select(index);
        } else {
            self.new_session(fallback);
        }
    }

    /// Worktrees created by Caelum, scoped to their original project. Git's full
    /// catalogue is still used for branch choices and checkout availability.
    pub fn managed_worktrees<'a>(
        &'a self,
        project: &'a str,
    ) -> impl Iterator<Item = &'a caelum_protocol::GitWorktree> {
        self.services
            .worktrees(project)
            .into_iter()
            .flat_map(|listing| &listing.worktrees)
            .filter(move |tree| {
                !tree.main
                    && self.managed_worktrees.contains(&tree.path)
                    && self.group_path(&tree.project.path) == project
            })
    }

    /// Switch to this exact checkout, including the main checkout. A project
    /// group's remembered session may belong to a different linked worktree.
    pub fn select_checkout(&mut self, path: &str) -> bool {
        if !self.checkout_available(path) {
            return false;
        }
        if let Some(index) = self.checkout_session(path) {
            self.select(index);
        } else {
            let provider = self.project_default_provider(path);
            self.new_session(Scope {
                project: path.into(),
                provider,
            });
        }
        true
    }

    fn checkout_session(&self, path: &str) -> Option<usize> {
        let usable = |i: usize| {
            let session = &self.sessions[i];
            session.scope.project == path
                && !session.archived()
                && !session.forgotten()
                && !session.archiving()
                && !session.deleting()
        };
        self.remembered_checkouts
            .get(path)
            .or(self.remembered.get(path))
            .copied()
            .filter(|&i| usable(i))
            .or_else(|| (0..self.sessions.len()).rev().find(|&i| usable(i)))
    }

    /// An exact open checkout is usable before discovery, or when listed as
    /// available and not being moved or removed.
    /// Personal SSH checkouts have no local project group, so their saved identity is enough.
    pub fn checkout_available(&self, path: &str) -> bool {
        if self
            .native_checkout(path)
            .is_some_and(|c| c.ssh_machine_id().is_some())
        {
            return true;
        }
        let root = self.group_path(path);
        self.projects.iter().any(|p| p.path == path)
            && self.services.worktrees(root).is_none_or(|listing| {
                listing.worktrees.iter().any(|t| {
                    t.project.path == path
                        && t.available
                        && t.prunable.is_none()
                        && (t.main
                            || self
                                .services
                                .pending_worktree_change(root, &t.path)
                                .is_none())
                })
            })
    }

    pub fn project_is_open(&self, path: &str) -> bool {
        if self
            .native_checkout(path)
            .is_some_and(|c| c.ssh_machine_id().is_some())
        {
            return true;
        }
        let root = self.group_path(path);
        self.projects
            .iter()
            .any(|p| self.group_path(&p.path) == root)
    }

    /// A checkout can have a live conversation before project discovery.
    /// Only an explicit close retires it from open workspace surfaces.
    pub fn project_is_closed(&self, path: &str) -> bool {
        self.closed_projects.contains_key(self.group_path(path)) && !self.project_is_open(path)
    }

    /// Close a project group in navigation, retaining sessions, drafts and work.
    pub fn close_project(&mut self, path: &str) {
        let root = self.group_path(path).to_owned();
        let Some(position) = self
            .projects
            .iter()
            .position(|p| self.group_path(&p.path) == root)
        else {
            return;
        };
        let closed: std::collections::HashSet<_> = self
            .projects
            .iter()
            .filter(|p| self.group_path(&p.path) == root)
            .map(|p| p.path.clone())
            .collect();
        // A focused split can point active_project at a different checkout.
        // Replace the primary conversation only if it belongs to the closed group.
        let focused = self
            .active_project
            .as_ref()
            .is_some_and(|p| self.group_path(p) == root);
        let active = self.selected.map_or(focused, |i| {
            !self.sessions[i].unbound && self.group_path(&self.sessions[i].scope.project) == root
        });
        self.closed_projects.insert(root.clone(), self.next_request);
        self.worktree_discards
            .retain(|(_, project, _)| project != &root && !closed.contains(project));
        self.projects.retain(|p| !closed.contains(&p.path));
        if let Some(index) = self
            .last_archived()
            .filter(|i| self.group_path(&self.sessions[*i].scope.project) == root)
        {
            self.dismiss_archive(index);
        }
        if active {
            if let Some(index) = self.selected {
                self.dismiss_side_question(index);
            }
            self.navigation += 1;
            self.active_project = None;
            self.selected = None;
            if let Some(project) = self
                .projects
                .get(position.min(self.projects.len().saturating_sub(1)))
            {
                let path = project.path.clone();
                self.select_project(&path);
            }
        } else if focused {
            self.active_project = self
                .selected
                .map(|index| &self.sessions[index])
                .filter(|s| !s.unbound)
                .map(|s| s.scope.project.clone());
        }
    }

    pub(super) fn closed_since(&self, project: &str, request: u64) -> bool {
        self.closed_projects
            .get(self.group_path(project))
            .is_some_and(|closed| request <= *closed)
    }

    pub fn group_path<'a>(&'a self, path: &'a str) -> &'a str {
        let path = self
            .native_checkout(path)
            .map_or(path, |c| c.source.project.as_str());
        self.project_roots
            .get(path)
            .map(String::as_str)
            .unwrap_or(path)
    }

    /// Local worktrees share their root's catalogue. A personal machine runs
    /// Git on the exact checkout and provider connection shown in the composer.
    pub fn worktree_project<'a>(&'a self, path: &'a str) -> &'a str {
        if self
            .native_checkout(path)
            .is_some_and(|c| c.ssh_machine_id().is_some())
        {
            path
        } else {
            self.group_path(path)
        }
    }

    pub fn refresh_project(&mut self) {
        if let Some(path) = self.active_project.clone() {
            self.refresh_checkout(&path);
        }
    }

    pub fn refresh_checkout(&mut self, path: &str) {
        self.task(Task::Git {
            project: path.into(),
        });
        if crate::remote::native::checkout_id(path).is_none_or(|id| self.personal_checkout(id)) {
            self.refresh_project_config(path);
            self.task(Task::Worktrees {
                project: path.into(),
                directory: self.preferences.worktree_directory.clone(),
            });
        }
        if let Some(branch) = self
            .services
            .checkouts
            .get(path)
            .and_then(|c| c.git.as_ref())
            .and_then(|g| g.branch.clone())
        {
            self.task(Task::Discover {
                project: path.into(),
                branch,
            });
        }
        for &provider in Provider::for_project(Some(path)) {
            let scope = Scope {
                project: path.into(),
                provider,
            };
            self.refresh_choices_for(scope.clone());

            if self
                .pending
                .values()
                .any(|pending| matches!(pending, Pending::List(current) if *current == scope))
            {
                continue;
            }
            self.notices.remove(&scope);
            self.request(Command::List(scope.clone()), Pending::List(scope));
        }
    }
}

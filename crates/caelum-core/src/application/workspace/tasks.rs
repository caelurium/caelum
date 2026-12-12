use super::{Pending, Workspace};
use crate::application::{Command, Provider, Reply, Scope, Task, TaskReply};

#[derive(Clone, Copy)]
pub enum WorktreeDestination {
    Session(Provider),
    Background(Provider),
    Home(u64),
}

impl Workspace {
    pub fn task(&mut self, task: Task) {
        if matches!(task, Task::Updates) && !self.services.updater.can_check() {
            return;
        }
        if matches!(
            task,
            Task::ReviewFiles { .. }
                | Task::Feedback { .. }
                | Task::Merge { .. }
                | Task::SetAutoMerge { .. }
                | Task::UpdateBranch { .. }
                | Task::CheckLogs { .. }
        ) && task.review().is_some_and(|(url, _)| {
            self.services
                .reviews
                .get(&(task.project().into(), url.into()))
                .is_some_and(|r| r.cached())
        }) {
            return;
        }
        if let Task::WriteReview {
            project,
            url,
            head,
            base,
            action,
        } = &task
        {
            if !self
                .services
                .reviews
                .get(&(project.clone(), url.clone()))
                .is_some_and(|r| r.admits_write(head, base, action))
            {
                return;
            }
        }
        if let Task::SetAutoMerge {
            project,
            url,
            head,
            method,
        } = &task
        {
            let details = self
                .services
                .reviews
                .get(&(project.clone(), url.clone()))
                .and_then(|review| review.details());
            if details.is_none_or(|details| {
                details.head_ref_oid != *head
                    || details.state != "OPEN"
                    || (method.is_some() && details.pull_request.is_draft)
            }) {
                return;
            }
        }
        if let Task::RemoveWorktree { path, project, .. } = &task {
            if self.worktree_lifecycle.guard.is_reserved(path) {
                self.services
                    .checkouts
                    .entry(project.clone())
                    .or_default()
                    .error = Some("This worktree is being cleaned up".into());
                return;
            }
            if self.checkout_active(path)
                || self.sessions.iter().any(|s| {
                    std::path::Path::new(&s.scope.project).starts_with(path)
                        && !s.forgotten()
                        && (s.working()
                            || s.attaching > 0
                            || s.generating_side_answer()
                            || s.archiving()
                            || !s.queue.is_empty()
                            || !s.draft.is_empty()
                            || !s.attachments.is_empty())
                })
            {
                self.services
                    .checkouts
                    .entry(project.clone())
                    .or_default()
                    .error = Some(
                    "Finish sessions and clear or move drafts before removing this checkout".into(),
                );
                return;
            }
        }
        if self.services.busy(&task)
            && !matches!(
                task,
                Task::Search { .. }
                    | Task::Completions { .. }
                    | Task::Stats { .. }
                    | Task::CheckpointDiff { .. }
            )
        {
            if matches!(
                task,
                Task::Diff { .. } | Task::File { .. } | Task::Directory { .. }
            ) {
                self.refresh_after.insert(task.slot(), task);
            }
            return;
        }
        let id = self.request(Command::Task(task.clone()), Pending::Task(task.clone()));
        if matches!(task, Task::CreateWorktree { .. }) {
            let provider = self
                .selected
                .map(|i| self.sessions[i].scope.provider)
                .unwrap_or(self.preferences.default_provider);
            self.launches.insert(
                id,
                (WorktreeDestination::Session(provider), self.navigation),
            );
        }
        self.services.start(&task, id);
    }

    /// Retain a follow-up invalidation while Git is in flight. A tool ending or
    /// an external edit must not be lost behind an older snapshot.
    pub fn checkout_changed(&mut self, project: &str) {
        if !self.projects.iter().any(|p| p.path == project)
            && self.active_project.as_deref() != Some(project)
            && self.native_checkout(project).is_none()
        {
            return;
        }
        let git = Task::Git {
            project: project.into(),
        };
        if self.services.busy(&git) {
            self.dirty_checkouts.insert(project.into());
            return;
        }
        self.dirty_checkouts.remove(project);
        self.task(git);
        self.refresh_project_config(project);
        let Some(checkout) = self.services.checkouts.get(project) else {
            return;
        };
        let mut tasks = vec![Task::Directory {
            project: project.into(),
            path: String::new(),
            offset: 0,
        }];
        for path in checkout.diffs.keys() {
            tasks.push(Task::Diff {
                project: project.into(),
                path: path.clone(),
            });
        }
        for path in &checkout.tabs {
            tasks.push(Task::File {
                project: project.into(),
                path: path.clone(),
            });
        }
        for path in checkout.directories.keys().filter(|p| !p.is_empty()) {
            tasks.push(Task::Directory {
                project: project.into(),
                path: path.clone(),
                offset: 0,
            });
        }
        for task in tasks {
            self.task(task);
        }
    }

    pub fn launch_worktree(&mut self, task: Task, provider: Provider) {
        self.create_worktree(task, WorktreeDestination::Session(provider));
    }

    pub fn create_worktree(&mut self, task: Task, destination: WorktreeDestination) -> Option<u64> {
        if !matches!(task, Task::CreateWorktree { .. })
            || matches!(destination, WorktreeDestination::Home(g) if self.home.generation() != g)
        {
            return None;
        }
        let previous = self.next_request;
        self.task(task);
        if self.next_request == previous {
            return None;
        }
        self.launches
            .insert(self.next_request, (destination, self.navigation));
        Some(self.next_request)
    }

    /// Leave the Git operation running, but do not switch drafts on its completion.
    pub fn dismiss_worktree_destination(&mut self, request: u64) {
        self.launches.remove(&request);
    }

    fn open_created_worktree(&mut self, path: &str, destination: WorktreeDestination) {
        match destination {
            WorktreeDestination::Session(provider) => {
                if self.native_checkout(path).is_some() {
                    self.new_session(Scope {
                        project: path.into(),
                        provider,
                    });
                } else {
                    self.launch_project(path.into(), provider);
                }
            }
            WorktreeDestination::Background(provider) => {
                self.new_background_session(Scope {
                    project: path.into(),
                    provider,
                });
            }
            WorktreeDestination::Home(_) => self.home_select_project(path.into()),
        }
    }

    pub fn open_file(&mut self, project: String, path: String) {
        let checkout = self.services.checkouts.entry(project.clone()).or_default();
        if !checkout.tabs.contains(&path) {
            checkout.tabs.push(path.clone());
        }
        checkout.selected_file = Some(path.clone());
        if !checkout.files.contains_key(&path) {
            self.task(Task::File { project, path });
        }
    }

    pub fn refresh_files(&mut self) {
        if let Some(project) = self.active_project.clone() {
            if let Some(path) = self
                .services
                .checkouts
                .get(&project)
                .and_then(|c| c.selected_file.clone())
            {
                self.task(Task::File {
                    project: project.clone(),
                    path,
                });
            }
            self.task(Task::Directory {
                project,
                path: String::new(),
                offset: 0,
            });
        }
    }

    pub(super) fn complete_task(
        &mut self,
        request: u64,
        task: Task,
        result: Result<Reply, String>,
    ) {
        let launch = self
            .launches
            .remove(&request)
            .filter(|(destination, navigation)| {
                *navigation == self.navigation && !self.closed_since(task.project(), request)
                    && !matches!(destination, WorktreeDestination::Home(g) if *g != self.home.generation())
            })
            .map(|(destination, _)| destination);
        if !self.services.current(request, &task) {
            self.release_worktree_prune_guard(&task);
            self.services
                .complete(request, &task, Err("Superseded request".into()));
            return;
        }
        let result = result.and_then(|r| {
            let Reply::Task(reply) = r else {
                return Err("Unexpected workspace response".into());
            };
            if let (
                Task::CreateWorktree { project, .. },
                TaskReply::SshWorktree(root),
                Some(destination),
            ) = (&task, &reply, launch)
            {
                let scope = self.register_ssh_worktree(project, root)?;
                self.open_created_worktree(&scope.project, destination);
            }
            Ok(reply)
        });
        self.note_worktree_completion(&task, &result);
        if let Ok(TaskReply::Preferences(settings)) = &result {
            self.preferences = settings.as_ref().clone();
        }
        if let (
            Task::Shell {
                project,
                session,
                id,
                stop: true,
            },
            Ok(TaskReply::Shell(output)),
        ) = (&task, &result)
        {
            let output = if output.is_empty() {
                self.services
                    .checkouts
                    .get(project)
                    .and_then(|c| c.shell_output.get(&(session.clone(), id.clone())))
                    .unwrap_or(output)
            } else {
                output
            };
            for owner in self.sessions.iter_mut().filter(|s| {
                s.scope.provider == Provider::OpenCode
                    && s.scope.project == *project
                    && s.remote_id.as_deref() == Some(session)
            }) {
                if let Some(shell) = owner.shells.iter().find(|s| s.id == *id) {
                    owner.conversation.apply(Provider::OpenCode, "session.shell.ended", &serde_json::json!({
                        "shell": {"id":id,"command":shell.command,"status":"killed","time":{"started":shell.started_at,"completed":crate::application::presentation::now()}},
                        "output":{"output":output}
                    }));
                }
                owner.shells.retain(|s| s.id != *id);
                owner.shell_revision += 1;
                owner.revision += 1;
            }
        }
        if let Ok(TaskReply::Git(_, updates)) = &result {
            for update in updates {
                self.branch_update(update.clone());
            }
        }
        if let (Task::CheckLogs { url, head, .. }, Ok(TaskReply::CheckLogs(logs))) =
            (&task, &result)
        {
            self.attach_check_logs_to_child(url, head, logs);
        }
        if let (
            Task::RemoveWorktree {
                project,
                path,
                discard: None,
            },
            Ok(TaskReply::WorktreeChanges(changes)),
        ) = (&task, &result)
        {
            if changes.path == *path
                && self.project_is_open(project)
                && !self.closed_since(project, request)
            {
                self.worktree_discards
                    .push_back((request, project.clone(), changes.clone()));
            }
        }
        if let Ok(TaskReply::Worktree(worktree)) = &result {
            if let Task::CreateWorktree { project, .. } = &task {
                self.managed_worktrees.insert(worktree.path.clone());

                let root = self.group_path(project).to_owned();
                self.project_roots
                    .insert(worktree.project.path.clone(), root.clone());
                self.refresh_project_config(&worktree.project.path);
                self.handle_created_worktree_setup(&root, &worktree.project.path);
                if !self.complete_ci_fix_worktree(request, worktree) {
                    if let Some(destination) = launch {
                        let path = &worktree.project.path;
                        if !matches!(destination, WorktreeDestination::Session(_))
                            && !self.projects.iter().any(|p| &p.path == path)
                        {
                            self.projects.push(worktree.project.clone());
                        }
                        self.open_created_worktree(path, destination);
                    }
                }
            }
            if matches!(task, Task::RemoveWorktree { .. }) {
                self.forget_removed_worktree(&worktree.path, &worktree.project.path);
            }
        }
        if let Ok(TaskReply::Worktrees(Some(listing))) = &result {
            let root = self.group_path(task.project()).to_owned();
            if !self.closed_since(&root, request) && self.project_is_open(&root) {
                for worktree in &listing.worktrees {
                    if !worktree.main
                        && std::path::Path::new(&worktree.path).parent()
                            == Some(std::path::Path::new(&listing.storage_directory))
                    {
                        self.managed_worktrees.insert(worktree.path.clone());
                    }
                }
                for worktree in &listing.worktrees {
                    if worktree.project.path != root
                        && (worktree.main || !self.managed_worktrees.contains(&worktree.path))
                    {
                        continue;
                    }
                    let owner = self
                        .project_roots
                        .entry(worktree.project.path.clone())
                        .or_insert_with(|| root.clone());
                    if *owner != root {
                        continue;
                    }
                    if worktree.available && worktree.project.path != root {
                        let mut project_info = worktree.project.clone();
                        project_info.name = worktree.label.clone().unwrap_or_else(|| {
                            std::path::Path::new(&worktree.path)
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        });
                        if let Some(project) = self
                            .projects
                            .iter_mut()
                            .find(|p| p.path == worktree.project.path)
                        {
                            project.name = project_info.name;
                        } else {
                            self.projects.push(project_info);
                            for provider in Provider::ALL {
                                let scope = Scope {
                                    project: worktree.project.path.clone(),
                                    provider,
                                };
                                self.request(
                                    Command::List(scope.clone()),
                                    Pending::List(scope.clone()),
                                );
                                self.refresh_choices_for(scope);
                            }
                        }
                    }
                    if let Some(branch) = &worktree.branch {
                        self.task(Task::Discover {
                            project: worktree.project.path.clone(),
                            branch: branch.clone(),
                        });
                    }
                }
                self.refresh_worktree_lifecycle(&root);
            }
        }
        for mut next in self.services.complete(request, &task, result) {
            if matches!(
                task,
                Task::RemoveWorktree { .. } | Task::SwitchBranch { .. }
            ) {
                if let Task::Worktrees { project, directory } = &mut next {
                    if matches!(task, Task::SwitchBranch { .. }) {
                        *project = self.worktree_project(project).to_owned();
                    } else if !self.projects.iter().any(|p| p.path == *project) {
                        if let Some(root) = self
                            .project_roots
                            .get(project)
                            .or(self.active_project.as_ref())
                        {
                            *project = root.clone();
                        }
                    }
                    directory.clone_from(&self.preferences.worktree_directory);
                }
            }
            self.task(next);
        }
        if let Task::Shell {
            project,
            session,
            id,
            stop: false,
        } = &task
        {
            let running = self.sessions.iter().any(|owner| {
                owner.scope.provider == Provider::OpenCode
                    && owner.scope.project == *project
                    && owner.remote_id.as_ref() == Some(session)
                    && owner.shells.iter().any(|shell| shell.id == *id)
            });
            if !running {
                if let Some(checkout) = self.services.checkouts.get_mut(project) {
                    checkout.shell_output.remove(&(session.clone(), id.clone()));
                }
            }
        }
        if let Some(next) = self.refresh_after.remove(&task.slot()) {
            self.task(next);
        }
        if let Task::Git { project } = &task {
            if self.dirty_checkouts.remove(project) {
                self.checkout_changed(project);
            }
        }
        self.finish_worktree_completion();
    }
}

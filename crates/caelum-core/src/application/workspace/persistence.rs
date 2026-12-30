mod compare;

use super::{Pending, Session, Workspace};
use crate::application::{Command, FeedSession, SavedSession, Snapshot, Store, Task};
use std::{collections::HashMap, sync::Arc};

type Requests = Vec<(u64, Command)>;

impl Session {
    fn restorable_queue(&self) -> impl Iterator<Item = &super::QueuedPrompt> {
        // Admission and Send now can overlap. The snapshot has one pending
        // submission slot; recover the second prompt paused immediately after it.
        self.pending_prompt()
            .and_then(|_| self.priority_attempt())
            .map(|attempt| &attempt.prompt)
            .into_iter()
            .chain(&self.queue)
    }
}

#[derive(Default)]
pub(super) enum State {
    #[default]
    Disabled,
    Unavailable(String),
    Loading {
        request: u64,
        store: Store,
    },
    LoadFailed(Store, String),
    Loaded(Loaded),
}

pub(super) struct Loaded {
    store: Store,
    saved: Option<Arc<Snapshot>>,
    write: Write,
}

enum Write {
    Ready,
    Saving {
        request: u64,
        snapshot: Arc<Snapshot>,
        commands: Requests,
    },
    Failed(String),
}

impl State {
    pub(super) fn retain_saving_commands(&mut self, keep: impl FnMut(&(u64, Command)) -> bool) {
        if let Self::Loaded(Loaded {
            write: Write::Saving { commands, .. },
            ..
        }) = self
        {
            commands.retain(keep);
        }
    }
}

impl Workspace {
    pub fn commands(&mut self) -> Vec<(u64, Command)> {
        self.drop_retired_shell_actions();
        if matches!(self.persistence, State::Disabled | State::Unavailable(_)) {
            return std::mem::take(&mut self.outgoing);
        }
        let mut immediate = std::mem::take(&mut self.ready_outgoing);
        for request in std::mem::take(&mut self.outgoing) {
            if (self.restored()
                && matches!(
                    request.1,
                    Command::Open(_)
                        | Command::Archive(..)
                        | Command::DeleteSession(..)
                        | Command::List(..)
                        | Command::ListArchived(..)
                        | Command::Choices(..)
                        | Command::SetSubagentModel { .. }
                        | Command::SetOrchestratorPreset { .. }
                        | Command::Details(..)
                        | Command::BranchDetails(..)
                        | Command::Commands(..)
                        | Command::Skills(..)
                        | Command::Shells(..)
                        | Command::BackgroundTasks(..)
                        | Command::Resume(..)
                        | Command::Attach(..)
                        | Command::History(..)
                        | Command::HandoffChat(..)
                        | Command::CodexControlHistory(..)
                        | Command::Inbox(..)
                        | Command::Task(
                            Task::ReviewCache { .. }
                                | Task::Details { .. }
                                | Task::ReviewFiles { .. }
                                | Task::Feedback { .. }
                                | Task::CheckLogs { .. }
                                | Task::Worktrees { .. }
                                | Task::CreateWorktree { .. }
                                | Task::RemoveWorktree { .. }
                                | Task::RenameWorktree { .. }
                                | Task::WorktreeLifecycle { .. }
                                | Task::PruneMerged { .. }
                                | Task::Discover { .. }
                                | Task::Search { .. }
                                | Task::Completions { .. }
                                | Task::Stats { .. }
                                | Task::Usage { .. }
                                | Task::Image { .. }
                                | Task::Reveal { .. }
                        )
                ))
                || matches!(
                    request.1,
                    Command::Load(_)
                        | Command::RecordUsage(_)
                        | Command::SideTurn(..)
                        | Command::Generate(..)
                        | Command::SessionFocus(..)
                        | Command::Task(
                            Task::Updates
                                | Task::Update(_)
                                | Task::HostStats
                                | Task::InstalledProviders,
                        )
                        | Command::Cancel(_)
                        | Command::Remote(crate::remote::Operation::Interrupt(..))
                        | Command::Remote(crate::remote::Operation::Templates(_))
                        | Command::Task(Task::Templates { .. })
                        | Command::Task(
                            Task::Shell { .. }
                                | Task::Git { .. }
                                | Task::Diff { .. }
                                | Task::CheckpointDiff { .. }
                                | Task::RestoreCheckpoint { .. }
                                | Task::File { .. }
                                | Task::Directory { .. }
                        )
                        | Command::Approve(..)
                        | Command::Answer(..)
                        | Command::Notify(..)
                        | Command::Sound(_)
                )
            {
                immediate.push(request);
            } else {
                self.durable_outgoing.push(request);
            }
        }
        let State::Loaded(Loaded {
            store,
            saved,
            write: Write::Ready,
        }) = &self.persistence
        else {
            return immediate;
        };
        if saved
            .as_ref()
            .is_none_or(|saved| !self.matches_snapshot(saved))
        {
            let snapshot = Arc::new(self.snapshot());
            let commands = std::mem::take(&mut self.durable_outgoing);
            let request = self.request(
                Command::Save(store.clone(), Arc::clone(&snapshot)),
                Pending::Save,
            );
            if let State::Loaded(loaded) = &mut self.persistence {
                loaded.write = Write::Saving {
                    request,
                    snapshot,
                    commands,
                };
            }
            immediate.append(&mut self.outgoing);
        } else {
            immediate.append(&mut self.durable_outgoing);
        }
        immediate
    }

    pub fn enable_store(&mut self, path: std::path::PathBuf) {
        if !matches!(self.persistence, State::Disabled | State::Unavailable(_)) {
            return;
        }
        let store = Store(path);
        let request = self.request(Command::Load(store.clone()), Pending::Load);
        self.persistence = State::Loading { request, store };
    }

    pub fn store_unavailable(&mut self, error: String) {
        if matches!(self.persistence, State::Disabled | State::Unavailable(_)) {
            self.persistence = State::Unavailable(error);
        }
    }

    pub fn persistence_error(&self) -> Option<&String> {
        match &self.persistence {
            State::Unavailable(error) | State::LoadFailed(_, error) => Some(error),
            State::Loaded(Loaded {
                write: Write::Failed(error),
                ..
            }) => Some(error),
            _ => None,
        }
    }

    pub(super) fn store_loaded(
        &mut self,
        id: u64,
        result: Result<Option<&Snapshot>, String>,
    ) -> bool {
        let State::Loading { request, store } = &self.persistence else {
            return false;
        };
        if *request != id {
            return false;
        }
        self.persistence = match result {
            Ok(saved) => State::Loaded(Loaded {
                store: store.clone(),
                saved: saved.cloned().map(Arc::new),
                write: Write::Ready,
            }),
            Err(error) => State::LoadFailed(store.clone(), error),
        };
        true
    }

    pub(super) fn store_saved(&mut self, id: u64, result: Result<(), String>) {
        let State::Loaded(loaded) = &mut self.persistence else {
            return;
        };
        if !matches!(loaded.write, Write::Saving { request, .. } if request == id) {
            return;
        }
        let Write::Saving {
            snapshot,
            mut commands,
            ..
        } = std::mem::replace(&mut loaded.write, Write::Ready)
        else {
            unreachable!();
        };
        match result {
            Ok(()) => {
                loaded.saved = Some(snapshot);
                self.ready_outgoing.append(&mut commands);
            }
            Err(error) => {
                loaded.write = Write::Failed(error);
                commands.append(&mut self.durable_outgoing);
                self.durable_outgoing = commands;
            }
        }
    }

    pub fn retry_save(&mut self) {
        if let State::Loaded(loaded) = &mut self.persistence {
            if matches!(loaded.write, Write::Failed(_)) {
                loaded.write = Write::Ready;
            }
        }
    }

    pub fn restored(&self) -> bool {
        matches!(
            self.persistence,
            State::Disabled | State::Unavailable(_) | State::Loaded(_)
        )
    }

    /// Only an owned store can be replaced. A lock failure is not a failed load.
    pub fn recovery_store(&self) -> Option<&Store> {
        match &self.persistence {
            State::LoadFailed(store, _) | State::Loaded(Loaded { store, .. }) => Some(store),
            _ => None,
        }
    }

    /// Native restart waits for the exact current editor/queue snapshot.
    pub fn saved_for_restart(&self) -> bool {
        self.home.attaching == 0
            && self.sessions.iter().all(|session| session.attaching == 0)
            && match &self.persistence {
                State::Disabled => true,
                State::Loaded(Loaded {
                    write: Write::Ready,
                    saved: Some(saved),
                    ..
                }) => self.matches_snapshot(saved),
                _ => false,
            }
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut preferences = self.preferences.clone();
        for (project, checkout) in &self.services.checkouts {
            if project.is_empty() {
                continue;
            }
            let files = preferences.files.entry(project.clone()).or_default();
            files.tabs = checkout.tabs.clone();
            files.selected = checkout.selected_file.clone();
        }
        let mut session_indices = HashMap::new();
        let sessions = self
            .sessions
            .iter()
            .enumerate()
            .filter_map(|(index, s)| {
                if s.forgotten() {
                    return None;
                }
                let saved_index = session_indices.len();
                session_indices.insert(index, saved_index);
                Some(SavedSession {
                    projects: s.projects.clone(),
                    local_id: s.local_id,
                    external: s.external.is_some(),
                    previous_threads: s.provider_switch.threads.clone(),
                    needs_context: s.provider_switch.needs_context,
                    native_handoff: s.native_handoff.clone(),
                    vm_link: s.vm_link.clone(),
                    last_activity: s.last_activity,
                    scope: s.scope.clone(),
                    remote_id: s.remote_id.clone(),
                    title: s.title.clone(),
                    title_refresh_turns: s.title_state.turns(),
                    manual_title: s.title_state.manual(),
                    brief: s.focus.saved.clone(),
                    options: s.options.clone(),
                    draft: s.draft.clone(),
                    attachments: s.attachments.clone(),
                    failed_prompt: s.failed_prompt.clone(),
                    pending_submission: s.restorable_prompt().cloned(),
                    queue: s.restorable_queue().cloned().collect(),
                    auto_resume: s.auto_resume(),
                    inbox: s.inbox.items.iter().map(|item| item.saved()).collect(),
                    archived: s.archived(),
                    local_visibility: s.local_visibility,
                    reading: s.reading,
                    unread: s.unread,
                    origin: s.origin.clone(),
                    pinned: s.pinned,
                    unbound: s.unbound,
                    draft_only: s.composer_draft(),
                    bookmarked_entries: s.bookmarked_entries.clone(),
                    checkpoints: s.checkpoints.clone(),
                })
            })
            .collect();
        Snapshot {
            version: 1,
            recovered: false,
            remote: self.remote.saved.clone(),
            home: self.home.draft.clone(),
            projects: self.projects.clone(),
            selected: self
                .selected
                .and_then(|index| self.tab_owner(index))
                .and_then(|index| session_indices.get(&index).copied()),
            open_tabs: self
                .saved_tabs(|i| session_indices.get(&i).copied())
                .collect(),
            preferences,
            remembered: self
                .remembered
                .iter()
                .filter_map(|(key, index)| {
                    session_indices
                        .get(index)
                        .map(|index| (key.clone(), *index))
                })
                .collect(),
            project_roots: self.project_roots.clone(),
            managed_worktrees: self.managed_worktrees.clone(),
            remembered_checkouts: self
                .remembered_checkouts
                .iter()
                .filter_map(|(key, index)| {
                    session_indices
                        .get(index)
                        .map(|index| (key.clone(), *index))
                })
                .collect(),
            sessions,
        }
    }

    // Local tab positions refer to the compacted session array in the same snapshot.
    fn saved_tabs<'a>(
        &'a self,
        index: impl Fn(usize) -> Option<usize> + 'a,
    ) -> impl Iterator<Item = FeedSession> + 'a {
        self.open_tabs.iter().filter_map(move |tab| match tab {
            FeedSession::Local(i) if !self.sessions.get(*i)?.can_open_tab() => None,
            FeedSession::Local(i) => index(*i).map(FeedSession::Local),
            FeedSession::Vm(_) => Some(tab.clone()),
        })
    }

    /// Called after background workers have stopped, so an older write cannot
    /// replace the final editor snapshot during normal window shutdown.
    pub fn flush(&self) -> Result<(), String> {
        if let State::Loaded(Loaded { store, .. }) = &self.persistence {
            return store.save(&self.snapshot());
        }
        Ok(())
    }
}

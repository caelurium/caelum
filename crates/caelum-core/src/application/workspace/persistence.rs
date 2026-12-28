mod compare;

use super::{Pending, Session, Workspace};
use crate::application::{Command, FeedSession, SavedSession, Snapshot, Store, Task};
use std::{borrow::Cow, collections::HashMap, sync::Arc};

type Requests = Vec<(u64, Command)>;

impl Session {
    fn saved(&self) -> SavedSession {
        SavedSession {
            projects: self.projects.clone(),
            local_id: self.local_id,
            external: self.external.is_some(),
            previous_threads: self.provider_switch.threads.clone(),
            needs_context: self.provider_switch.needs_context,
            native_handoff: self.native_handoff.clone(),
            vm_link: self.vm_link.clone(),
            last_activity: self.last_activity,
            scope: self.scope.clone(),
            remote_id: self.remote_id.clone(),
            title: self.title.clone(),
            title_refresh_turns: self.title_state.turns(),
            manual_title: self.title_state.manual(),
            brief: self.focus.saved.clone(),
            options: self.options.clone(),
            draft: self.draft.clone(),
            attachments: self.attachments.clone(),
            failed_prompt: self.failed_prompt.clone(),
            pending_submission: self.restorable_prompt().cloned(),
            queue: self.restorable_queue().cloned().collect(),
            auto_resume: self.auto_resume(),
            inbox: self.inbox.items.iter().map(|item| item.saved()).collect(),
            archived: self.archived(),
            local_visibility: self.local_visibility,
            reading: self.reading,
            unread: self.unread,
            origin: self.origin.clone(),
            pinned: self.pinned,
            unbound: self.unbound,
            draft_only: self.composer_draft(),
            bookmarked_entries: self.bookmarked_entries.clone(),
            checkpoints: self.checkpoints.clone(),
        }
    }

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

fn can_dispatch_before_save(command: &Command, restored: bool) -> bool {
    match command {
        Command::Open(_)
        | Command::Archive(..)
        | Command::DeleteSession(..)
        | Command::List(..)
        | Command::ListArchived(..)
        | Command::Choices(..)
        | Command::SetSubagentModel { .. }
        | Command::SetOrchestratorPreset { .. }
        | Command::Details(..)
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
            | Task::Reveal { .. },
        ) => restored,
        Command::Load(_)
        | Command::RecordUsage(_)
        | Command::SideTurn(..)
        | Command::Generate(..)
        | Command::SessionFocus(..)
        | Command::Cancel(_)
        | Command::Remote(
            crate::remote::Operation::Interrupt(..) | crate::remote::Operation::Templates(_),
        )
        | Command::Task(
            Task::Updates
            | Task::Update(_)
            | Task::HostStats
            | Task::InstalledProviders
            | Task::Templates { .. }
            | Task::Shell { .. }
            | Task::Git { .. }
            | Task::Diff { .. }
            | Task::CheckpointDiff { .. }
            | Task::RestoreCheckpoint { .. }
            | Task::File { .. }
            | Task::Directory { .. },
        )
        | Command::Approve(..)
        | Command::Answer(..)
        | Command::Notify(..)
        | Command::Sound(_) => true,
        _ => false,
    }
}

impl Workspace {
    pub fn commands(&mut self) -> Vec<(u64, Command)> {
        self.drop_retired_shell_actions();
        if matches!(self.persistence, State::Disabled | State::Unavailable(_)) {
            return std::mem::take(&mut self.outgoing);
        }
        let restored = self.restored();
        let mut immediate = std::mem::take(&mut self.outgoing);
        self.durable_outgoing
            .extend(immediate.extract_if(.., |(_, command)| {
                !can_dispatch_before_save(command, restored)
            }));
        if !self.ready_outgoing.is_empty() {
            // Commands released by the previous save precede this frame's requests.
            self.ready_outgoing.append(&mut immediate);
            immediate = std::mem::take(&mut self.ready_outgoing);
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
            files.tabs.clone_from(&checkout.tabs);
            files.selected.clone_from(&checkout.selected_file);
        }
        let sessions: Vec<_> = self.retained_sessions().map(Session::saved).collect();
        let saved_index = self.saved_index(sessions.len());
        let remembered = |current: &HashMap<String, usize>| {
            current
                .iter()
                .filter_map(|(key, &index)| saved_index(index).map(|i| (key.clone(), i)))
                .collect()
        };
        Snapshot {
            version: 1,
            recovered: false,
            remote: self.remote.saved.clone(),
            home: self.home.draft.clone(),
            projects: self.projects.clone(),
            selected: self
                .selected
                .and_then(|index| self.tab_owner(index))
                .and_then(&saved_index),
            open_tabs: self.saved_tabs(&saved_index).map(Cow::into_owned).collect(),
            preferences,
            remembered: remembered(&self.remembered),
            project_roots: self.project_roots.clone(),
            managed_worktrees: self.managed_worktrees.clone(),
            remembered_checkouts: remembered(&self.remembered_checkouts),
            sessions,
        }
    }

    fn retained_sessions(&self) -> impl Iterator<Item = &Session> {
        self.sessions.iter().filter(|s| !s.forgotten())
    }

    // Local indices are already snapshot indices unless a forgotten slot was skipped.
    fn saved_index(&self, retained: usize) -> impl Fn(usize) -> Option<usize> {
        let compact = (self.sessions.len() != retained).then(|| {
            let mut indices = 0..retained;
            self.sessions
                .iter()
                .map(|s| if s.forgotten() { None } else { indices.next() })
                .collect::<Vec<_>>()
        });
        move |index| match &compact {
            Some(map) => map.get(index).copied().flatten(),
            None => (index < retained).then_some(index),
        }
    }

    fn saved_tabs<'a>(
        &'a self,
        index: impl Fn(usize) -> Option<usize> + 'a,
    ) -> impl Iterator<Item = Cow<'a, FeedSession>> + 'a {
        self.open_tabs.iter().filter_map(move |tab| match tab {
            FeedSession::Local(i) if !self.sessions.get(*i)?.can_open_tab() => None,
            FeedSession::Local(i) => Some(Cow::Owned(FeedSession::Local(index(*i)?))),
            FeedSession::Vm(_) => Some(Cow::Borrowed(tab)),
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

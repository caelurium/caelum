use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use caelum_protocol::{
    WorktreeActivity, WorktreeLifecycle, WorktreeLifecycleFlag, WorktreeLifecycleSnapshot,
    WorktreePruneReport,
};

use super::{Scope, Session, Workspace};
use crate::application::{Task, TaskReply};

pub const DEFAULT_WORKTREE_IDLE_DAYS: u32 = 7;
pub const MIN_WORKTREE_IDLE_DAYS: u32 = 1;
pub const MAX_WORKTREE_IDLE_DAYS: u32 = 365;
const WEEK_MS: u64 = 7 * 24 * 60 * 60 * 1_000;
const CLEANUP_RETRY_MS: u64 = 60_000;

/// Shared by the reducer and a running prune worker. Reservations block new
/// turns while the worker checks the same paths immediately before removal.
#[derive(Clone, Debug, Default)]
pub struct WorktreePruneGuard {
    state: Arc<Mutex<GuardState>>,
}

#[derive(Debug, Default)]
struct GuardState {
    reservations: BTreeMap<String, Reservation>,
}

#[derive(Debug)]
struct Reservation {
    token: u64,
    paths: BTreeSet<String>,
    busy: BTreeSet<String>,
}

impl WorktreePruneGuard {
    fn reserve(&self, project: &str, token: u64, paths: &BTreeSet<String>, busy: BTreeSet<String>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.reservations.insert(
            project.into(),
            Reservation {
                token,
                paths: paths.clone(),
                busy,
            },
        );
    }

    fn release(&self, project: &str, token: u64) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state
            .reservations
            .get(project)
            .is_some_and(|reservation| reservation.token == token)
        {
            state.reservations.remove(project);
        }
    }

    pub(crate) fn is_reserved(&self, path: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reservations
            .values()
            .any(|reservation| matches(&reservation.paths, path))
    }

    pub(super) fn protect_draft(&self, session: &Session) {
        if session.has_unsent_draft() {
            self.mark_busy(&session.scope.project);
        }
    }

    // Once edited, skip the whole containing checkout for this prune attempt.
    pub(super) fn mark_busy(&self, project: &str) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for reservation in state.reservations.values_mut() {
            for path in &reservation.paths {
                if std::path::Path::new(project).starts_with(path)
                    && !reservation.busy.contains(path)
                {
                    reservation.busy.insert(path.clone());
                }
            }
        }
    }

    pub(crate) fn busy(&self, path: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reservations
            .values()
            .any(|reservation| matches(&reservation.busy, path))
    }
}

fn matches(paths: &BTreeSet<String>, path: &str) -> bool {
    paths
        .iter()
        .any(|reserved| path == reserved || std::path::Path::new(path).starts_with(reserved))
}

#[derive(Default)]
pub(super) struct State {
    projects: BTreeMap<String, Project>,
    cleanup: Cleanup,
    pub(super) guard: WorktreePruneGuard,
}

#[derive(Default)]
enum ProjectPhase {
    #[default]
    Idle,
    RefreshDue,
    Refreshing {
        generation: u64,
        follow_up: bool,
    },
    Pruning {
        generation: u64,
        follow_up: bool,
    },
}

impl ProjectPhase {
    fn queue_refresh(&mut self) {
        match self {
            Self::Refreshing { follow_up, .. } | Self::Pruning { follow_up, .. } => {
                *follow_up = true;
            }
            Self::Idle | Self::RefreshDue => *self = Self::RefreshDue,
        }
    }

    fn finish_in_flight(&mut self, generation: u64, force_refresh: bool) {
        match *self {
            Self::Refreshing {
                generation: active,
                follow_up,
            }
            | Self::Pruning {
                generation: active,
                follow_up,
            } if active == generation => {
                *self = if force_refresh || follow_up {
                    Self::RefreshDue
                } else {
                    Self::Idle
                };
            }
            _ if force_refresh => *self = Self::RefreshDue,
            _ => {}
        }
    }
}

#[derive(Default)]
struct Project {
    generation: u64,
    lifecycle: Option<WorktreeLifecycleSnapshot>,
    report: Option<WorktreePruneReport>,
    phase: ProjectPhase,
}

#[derive(Default)]
struct Cleanup {
    next_due_ms: Option<u64>,
}

impl Session {
    fn has_unsent_draft(&self) -> bool {
        !self.draft.is_empty()
            || !self.attachments.is_empty()
            || (self.side_exchange().is_none()
                && (!self.side_draft.is_empty() || !self.side_attachments.is_empty()))
    }
}

impl Workspace {
    pub fn worktree_lifecycle(&self, project: &str) -> Option<&WorktreeLifecycleSnapshot> {
        let project = self.group_path(project);
        self.worktree_lifecycle
            .projects
            .get(project)
            .and_then(|state| state.lifecycle.as_ref())
    }

    pub fn worktree_prune_report(&self, project: &str) -> Option<&WorktreePruneReport> {
        let project = self.group_path(project);
        self.worktree_lifecycle
            .projects
            .get(project)
            .and_then(|state| state.report.as_ref())
    }

    pub fn dismiss_worktree_prune_report(&mut self, project: &str) {
        let project = self.group_path(project).to_owned();
        if let Some(state) = self.worktree_lifecycle.projects.get_mut(&project) {
            state.report = None;
        }
    }

    /// Inspect Git, GitHub and provider state for the project's worktrees. The
    /// result replaces the previous snapshot only when no newer request exists.
    pub fn refresh_worktree_lifecycle(&mut self, project: &str) {
        let project = self.group_path(project).to_owned();
        let idle_days = self.worktree_idle_days();
        let activity = self.worktree_activity(true);
        let managed = self.worktree_managed_paths(&project);
        let state = self
            .worktree_lifecycle
            .projects
            .entry(project.clone())
            .or_default();
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        let task = Task::WorktreeLifecycle {
            project: project.clone(),
            managed,
            idle_days,
            activity,
            generation,
        };
        if self.services.busy(&task) || self.prune_busy(&project) {
            if let Some(state) = self.worktree_lifecycle.projects.get_mut(&project) {
                state.phase.queue_refresh();
            }
            return;
        }
        if let Some(state) = self.worktree_lifecycle.projects.get_mut(&project) {
            state.phase = ProjectPhase::Refreshing {
                generation,
                follow_up: false,
            };
        }
        self.task(task);
    }

    /// Remove the caller's previewed merged worktrees. The worker rechecks each
    /// target while the reservation keeps new turns out of the affected paths.
    pub fn prune_merged_worktrees(&mut self, project: &str, targets: Vec<WorktreeLifecycle>) {
        let project = self.group_path(project).to_owned();
        if targets.is_empty() {
            return;
        }
        if self.prune_busy(&project) {
            self.services.checkouts.entry(project).or_default().error =
                Some("Worktree cleanup is already running".into());
            return;
        }
        self.start_prune(project, targets, false);
    }

    pub fn worktree_idle_days(&self) -> u32 {
        self.preferences
            .worktree_idle_days
            .clamp(MIN_WORKTREE_IDLE_DAYS, MAX_WORKTREE_IDLE_DAYS)
    }

    pub fn set_worktree_idle_days(&mut self, days: u32) {
        let days = days.clamp(MIN_WORKTREE_IDLE_DAYS, MAX_WORKTREE_IDLE_DAYS);
        if self.preferences.worktree_idle_days == days {
            return;
        }
        self.preferences.worktree_idle_days = days;
        let projects: BTreeSet<String> = self
            .worktree_lifecycle
            .projects
            .keys()
            .cloned()
            .chain(self.project_groups())
            .collect();
        for project in projects {
            self.refresh_worktree_lifecycle(&project);
        }
    }

    pub fn weekly_worktree_cleanup(&self) -> bool {
        self.preferences.weekly_worktree_cleanup
    }

    pub fn set_weekly_worktree_cleanup(&mut self, enabled: bool) {
        if self.preferences.weekly_worktree_cleanup == enabled {
            return;
        }
        self.preferences.weekly_worktree_cleanup = enabled;
        if !enabled {
            self.worktree_lifecycle.cleanup.next_due_ms = None;
        }
    }

    /// Advance the weekly cleanup deadline and return the next absolute wake.
    pub fn poll_worktree_cleanup(&mut self, now_ms: u64) -> (bool, Option<u64>) {
        if !self.weekly_worktree_cleanup() {
            let changed = self.worktree_lifecycle.cleanup.next_due_ms.take().is_some();
            return (changed, None);
        }
        let Some(due) = self.worktree_lifecycle.cleanup.next_due_ms else {
            let next = self.initial_cleanup_deadline(now_ms);
            self.worktree_lifecycle.cleanup.next_due_ms = Some(next);
            return (true, Some(next));
        };
        if now_ms < due {
            return (false, Some(due));
        }

        let mut retry = false;
        let projects = self.cleanup_projects();
        for project in projects {
            let targets = match self.worktree_lifecycle(&project) {
                Some(snapshot) => automatic_targets(snapshot),
                None => {
                    self.refresh_worktree_lifecycle(&project);
                    retry = true;
                    continue;
                }
            };
            if targets.is_empty() {
                if let Some(state) = self.worktree_lifecycle.projects.get_mut(&project) {
                    let skipped = state.automatic_skips();
                    if !skipped.is_empty() {
                        state.report = Some(WorktreePruneReport {
                            project,
                            removed: Vec::new(),
                            skipped,
                            automatic: true,
                        });
                    }
                }
                continue;
            }
            if self.prune_busy(&project) {
                retry = true;
            } else {
                self.start_prune(project, targets, true);
            }
        }
        let next = if retry {
            now_ms.saturating_add(CLEANUP_RETRY_MS)
        } else {
            self.preferences.worktree_cleanup_last_run_ms = Some(now_ms);
            now_ms.saturating_add(WEEK_MS)
        };
        self.worktree_lifecycle.cleanup.next_due_ms = Some(next);
        (true, Some(next))
    }

    fn initial_cleanup_deadline(&self, now_ms: u64) -> u64 {
        let next = self.preferences.worktree_cleanup_last_run_ms.map_or_else(
            || now_ms.saturating_add(WEEK_MS),
            |last| last.saturating_add(WEEK_MS),
        );
        next.max(now_ms)
    }

    fn start_prune(&mut self, project: String, targets: Vec<WorktreeLifecycle>, automatic: bool) {
        let activity = self.worktree_activity(true);
        let managed = self.worktree_managed_paths(&project);
        let paths: BTreeSet<String> = targets.iter().map(|target| target.path.clone()).collect();
        let busy: BTreeSet<String> = targets
            .iter()
            .filter(|target| activity_blocks(&activity, &target.path))
            .map(|target| target.path.clone())
            .collect();
        let state = self
            .worktree_lifecycle
            .projects
            .entry(project.clone())
            .or_default();
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        state.phase = ProjectPhase::Pruning {
            generation,
            follow_up: false,
        };
        self.worktree_lifecycle
            .guard
            .reserve(&project, generation, &paths, busy);
        for session in &mut self.sessions {
            if matches(&paths, &session.scope.project) {
                session.prune_guard = Some(self.worktree_lifecycle.guard.clone());
            }
        }
        self.task(Task::PruneMerged {
            project,
            managed,
            targets,
            automatic,
            generation,
            guard: Some(self.worktree_lifecycle.guard.clone()),
        });
    }

    fn prune_busy(&self, project: &str) -> bool {
        self.services.busy(&Task::PruneMerged {
            project: project.into(),
            managed: BTreeSet::new(),
            targets: Vec::new(),
            automatic: false,
            generation: 0,
            guard: None,
        })
    }

    fn worktree_activity(&self, include_drafts: bool) -> BTreeMap<String, WorktreeActivity> {
        let mut activity: BTreeMap<String, WorktreeActivity> = BTreeMap::new();
        for session in &self.sessions {
            if session.forgotten() {
                continue;
            }
            for binding in session.projects.iter().flatten() {
                if !session.archived() {
                    activity.entry(binding.worktree.clone()).or_default().busy = true;
                }
            }
            let entry = activity.entry(session.scope.project.clone()).or_default();
            if let Some(at) = session.last_activity {
                entry.last_activity_ms = Some(entry.last_activity_ms.map_or(at, |old| old.max(at)));
            }
            entry.busy |= session.working()
                || session.commanding()
                || session.attaching > 0
                || (include_drafts && session.has_unsent_draft())
                || session.generating_side_answer()
                || session.archiving()
                || session.rewinding()
                || !session.shells.is_empty()
                || self.needs_input(session);
            entry.queued |= !session.queue.is_empty()
                || !session.inbox.items.is_empty()
                || session.waiting_resume().is_some();
        }
        for (path, _) in self.runner.running_commands() {
            activity.entry(path.to_owned()).or_default().runner = true;
        }
        activity
    }

    pub(super) fn checkout_active(&self, project: &str) -> bool {
        self.runner.running_id(project).is_some()
            || activity_blocks(&self.worktree_activity(false), project)
    }

    pub(super) fn worktree_in_use(&self, path: &str) -> bool {
        self.runner.running_id(path).is_some()
            || activity_blocks(&self.worktree_activity(true), path)
    }

    pub fn bulk_removal_blocker(&self, project: &str, paths: &[String]) -> Option<&'static str> {
        paths.iter().find_map(|path| {
            self.worktree_removal_blocker(project, path).or_else(|| {
                self.worktree_in_use(path)
                    .then_some("Finish sessions and clear or move drafts before deleting")
            })
        })
    }

    /// Manual deletion keeps the branch. Local files require a fresh Git inspection,
    /// including for external worktrees without a lifecycle snapshot.
    pub fn worktree_removal_blocker(&self, project: &str, path: &str) -> Option<&'static str> {
        use WorktreeLifecycleFlag::*;
        let tree = self.services.worktrees(project).and_then(|list| {
            list.worktrees
                .iter()
                .find(|tree| !tree.main && tree.path == path)
        });
        let Some(tree) = tree.filter(|_| self.project_is_open(project)) else {
            return Some("Refresh the worktree list");
        };
        if tree.locked.is_some() {
            return Some("Unlock in Git first");
        }
        if self
            .services
            .pending_worktree_change(project, path)
            .is_some()
            || self.worktree_lifecycle.guard.is_reserved(path)
        {
            return Some("Worktree update in progress");
        }
        self.worktree_lifecycle(project)?
            .worktrees
            .iter()
            .find(|tree| tree.path == path)?
            .flags
            .iter()
            .find_map(|flag| match flag {
                Locked => Some("Unlock in Git first"),
                Running => Some("Agent running"),
                Queued => Some("Queued work"),
                Runner => Some("Checkout command running"),
                _ => None,
            })
    }

    pub fn worktree_discard(&self) -> Option<(u64, &crate::worktrees::WorktreeChanges)> {
        self.worktree_discards
            .front()
            .map(|(id, _, changes)| (*id, changes))
    }

    pub fn answer_worktree_discard(&mut self, request: u64, discard: bool) {
        // Concurrent removals may finish in any order. A stale button must never
        // answer the next prompt, even if it points at the same directory.
        let Some((_, project, changes)) = self
            .worktree_discards
            .pop_front_if(|(id, ..)| *id == request)
        else {
            return;
        };
        if !discard {
            return;
        }
        if let Some(reason) = self.worktree_removal_blocker(&project, &changes.path) {
            self.services.checkouts.entry(project).or_default().error = Some(reason.into());
            return;
        }
        self.task(Task::RemoveWorktree {
            project,
            path: changes.path.clone(),
            discard: Some(changes),
        });
    }

    fn worktree_managed_paths(&self, project: &str) -> BTreeSet<String> {
        self.managed_worktrees
            .iter()
            .filter(|path| self.group_path(path) == project)
            .cloned()
            .collect()
    }

    fn project_groups(&self) -> impl Iterator<Item = String> + '_ {
        self.projects
            .iter()
            .map(|project| self.group_path(&project.path).to_owned())
    }

    fn cleanup_projects(&self) -> Vec<String> {
        let mut projects: BTreeSet<String> = self
            .worktree_lifecycle
            .projects
            .iter()
            .filter(|(_, state)| state.lifecycle.is_some())
            .map(|(project, _)| project.clone())
            .collect();
        for project in self.project_groups() {
            if self.worktree_lifecycle.projects.contains_key(&project)
                || self
                    .managed_worktrees
                    .iter()
                    .any(|path| self.group_path(path) == project)
            {
                projects.insert(project);
            }
        }
        projects.into_iter().collect()
    }

    pub(super) fn worktree_prune_blocker(&self, project: &str) -> Option<&'static str> {
        self.worktree_lifecycle
            .guard
            .is_reserved(project)
            .then_some("This worktree is being cleaned up. Wait for the prune to finish.")
    }

    pub(super) fn block_pruned_turn(&mut self, project: &str) -> bool {
        let Some(reason) = self.worktree_prune_blocker(project) else {
            return false;
        };
        for session in &mut self.sessions {
            if session.scope.project == project {
                session.error = Some(reason.into());
            }
        }
        true
    }

    pub(super) fn release_worktree_prune_guard(&self, task: &Task) {
        if let Task::PruneMerged {
            project,
            generation,
            guard: Some(guard),
            ..
        } = task
        {
            guard.release(project, *generation);
        }
    }

    pub(super) fn note_worktree_completion(
        &mut self,
        task: &Task,
        result: &Result<TaskReply, String>,
    ) {
        match task {
            Task::WorktreeLifecycle {
                project,
                generation,
                ..
            } => {
                let Some(state) = self.worktree_lifecycle.projects.get_mut(project) else {
                    return;
                };
                state.phase.finish_in_flight(*generation, false);
                if state.generation != *generation {
                    return;
                }
                if let Ok(TaskReply::WorktreeLifecycle(snapshot)) = result {
                    state.lifecycle = Some(snapshot.clone());
                }
            }
            Task::PruneMerged {
                project,
                managed,
                generation,
                guard,
                ..
            } => {
                if let Some(guard) = guard {
                    guard.release(project, *generation);
                }
                let mut removed = Vec::new();
                if let Some(state) = self.worktree_lifecycle.projects.get_mut(project) {
                    if let Ok(TaskReply::WorktreePruned(report)) = result {
                        let mut report = report.clone();
                        if report.automatic {
                            report.skipped.extend(state.automatic_skips());
                        }
                        state.lifecycle = None;
                        removed = report.removed.clone();
                        state.report = Some(report);
                        state.phase.finish_in_flight(*generation, true);
                    } else if result.is_err() {
                        state.report = None;
                        state.phase.finish_in_flight(*generation, false);
                    }
                }
                for path in removed {
                    if !managed.contains(&path) {
                        continue;
                    }
                    if path != *project {
                        self.forget_removed_worktree(&path, &path);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn finish_worktree_completion(&mut self) {
        let projects: Vec<String> = self
            .worktree_lifecycle
            .projects
            .iter()
            .filter(|(_, state)| matches!(state.phase, ProjectPhase::RefreshDue))
            .map(|(project, _)| project.clone())
            .collect();
        for project in projects {
            self.refresh_worktree_lifecycle(&project);
        }
    }

    pub(super) fn forget_removed_worktree(&mut self, path: &str, project_path: &str) {
        let within = |candidate: &str| std::path::Path::new(candidate).starts_with(project_path);
        self.worktree_discards
            .retain(|(_, _, changes)| changes.path != path);
        self.managed_worktrees.remove(path);
        let root = self
            .project_roots
            .get(project_path)
            .or_else(|| self.project_roots.get(path))
            .cloned();
        self.projects.retain(|project| !within(&project.path));
        for session in &mut self.sessions {
            if within(&session.scope.project) {
                session.restore_archive(true, self.next_request);
            }
        }
        self.remembered
            .retain(|_, index| !within(&self.sessions[*index].scope.project));
        self.remembered_checkouts
            .retain(|_, index| !within(&self.sessions[*index].scope.project));
        self.services
            .checkouts
            .retain(|project, _| !within(project));
        self.pending_worktree_setups
            .retain(|project, _| !within(project));
        if self.active_project.as_deref().is_some_and(within) {
            let destination = root
                .filter(|root| self.projects.iter().any(|project| &project.path == root))
                .or_else(|| self.projects.first().map(|project| project.path.clone()));
            self.active_project = None;
            self.selected = None;
            if let Some(path) = destination {
                self.select_open_session_or_new(
                    &path,
                    Scope {
                        project: path.clone(),
                        provider: self.preferences.default_provider,
                    },
                );
            }
        }
    }
}

fn activity_blocks(activity: &BTreeMap<String, WorktreeActivity>, path: &str) -> bool {
    activity.iter().any(|(project, activity)| {
        std::path::Path::new(project).starts_with(path)
            && (activity.busy || activity.queued || activity.runner)
    })
}

impl Project {
    // Protected paths are reported without reserving them or dispatching a removal.
    fn automatic_skips(&self) -> Vec<(String, String)> {
        self.lifecycle
            .iter()
            .flat_map(|snapshot| &snapshot.worktrees)
            .filter(|tree| {
                tree.flags.contains(&WorktreeLifecycleFlag::Merged)
                    || tree.flags.contains(&WorktreeLifecycleFlag::Unavailable)
            })
            .filter_map(|tree| Some((tree.path.clone(), tree.inspection_blocker()?.into())))
            .collect()
    }
}

fn automatic_targets(snapshot: &WorktreeLifecycleSnapshot) -> Vec<WorktreeLifecycle> {
    snapshot
        .worktrees
        .iter()
        .filter(|worktree| {
            worktree.path != snapshot.project
                && worktree.flags.contains(&WorktreeLifecycleFlag::Merged)
                && worktree.eligible()
        })
        .cloned()
        .collect()
}

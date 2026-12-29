use std::{
    collections::{hash_map::Entry, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
};

use caelum_protocol::{GitRepositoryStatus, SessionBranchUpdate, SessionDetails};

use crate::{
    blocking_actor::BlockingActor,
    database::WorkspaceDatabase,
    git::{GitBranchContext, GitClient},
    projects::Project,
    remote::native::Access,
};

use history::History;

#[derive(Clone, Hash, PartialEq, Eq)]
struct Key {
    path: String,
    provider: String,
    session: String,
}

impl Key {
    fn new(path: &str, provider: &str, id: &str) -> Self {
        Self {
            path: path.to_owned(),
            provider: provider.to_owned(),
            session: id.to_owned(),
        }
    }
}

struct Execution {
    root: PathBuf,
    identity: Identity,
    ambiguous: bool,
}

enum Identity {
    Codex(String),
    OpenCode(Option<u64>),
    Antigravity,
}

impl Identity {
    fn same_start(&self, incoming: &Self) -> bool {
        match (self, incoming) {
            (Self::Codex(left), Self::Codex(right)) => left == right,
            (Self::OpenCode(_), Self::OpenCode(_)) | (Self::Antigravity, Self::Antigravity) => true,
            _ => false,
        }
    }

    fn accepts_end(&self, incoming: &Self) -> bool {
        match (self, incoming) {
            (Self::OpenCode(Some(start)), Self::OpenCode(Some(end))) => end >= start,
            _ => self.same_start(incoming),
        }
    }
}

struct Tracking {
    vm: Option<Arc<Access>>,
    history: History,
    active: HashMap<Key, Execution>,
}

/// Attribute checkout branches only to known, unambiguous execution.
/// Operations block and must run on synchronous background workers.
#[derive(Clone)]
pub struct SessionBranches {
    actor: BlockingActor<Tracking>,
}

impl SessionBranches {
    pub fn new(database: Option<WorkspaceDatabase>) -> Self {
        Self::with_vm(None, database)
    }

    pub(crate) fn forwarded(vm: Arc<Access>) -> Self {
        let database = vm.metadata.as_ref().map(|m| m.branches.clone());
        Self::with_vm(Some(vm), database)
    }

    fn with_vm(vm: Option<Arc<Access>>, database: Option<WorkspaceDatabase>) -> Self {
        Self {
            actor: BlockingActor::spawn(
                "caelum-session-branches",
                Tracking {
                    vm,
                    history: History::new(database),
                    active: HashMap::new(),
                },
            ),
        }
    }

    pub(crate) fn reset(&self, database: WorkspaceDatabase) -> Result<(), String> {
        self.actor
            .call(move |tracking| {
                tracking.active.clear();
                tracking.history = History::new(Some(database));
            })
            .ok_or_else(|| "Session branch worker stopped".into())
    }

    pub fn details(
        &self,
        path: &str,
        provider: &str,
        id: &str,
        details: SessionDetails,
    ) -> SessionDetails {
        let key = Key::new(path, provider, id);
        self.actor
            .call(move |tracking| match tracking.resolve_key(key) {
                Some(key) => tracking.history.details(key, details),
                None => details,
            })
            .expect("session branch worker stopped")
    }

    /// Keep an unambiguous execution's branch current while its tools are running.
    /// Idle sessions and overlapping executions retain their own recorded branches.
    pub fn refresh_checkout(&self, status: &GitRepositoryStatus) -> Vec<SessionBranchUpdate> {
        let Some(root) = status.repository_root.as_ref().map(PathBuf::from) else {
            return Vec::new();
        };
        let path = status.project_path.clone();
        self.actor
            .call(move |tracking| tracking.refresh_checkout(&path, &root))
            .flatten()
            .into_iter()
            .collect()
    }
}

impl Tracking {
    fn context(&self, path: &str) -> Option<GitBranchContext> {
        match &self.vm {
            Some(vm) if path == vm.root => vm.io.block_on(vm.branch_context()).ok(),
            Some(_) => None,
            None => GitClient::new().branch_context(path).ok().flatten(),
        }
    }

    fn resolve_key(&self, mut key: Key) -> Option<Key> {
        if key.session.is_empty() {
            return None;
        }
        let project = Project::for_provider(&key.path, self.vm.as_deref()).ok()?;
        if project.path().as_os_str() != key.path.as_str() {
            key.path = project.path().to_string_lossy().into_owned();
        }
        Some(key)
    }

    fn refresh_checkout(&mut self, path: &str, root: &Path) -> Option<SessionBranchUpdate> {
        // A second execution makes both ambiguous, so at most one can own this root.
        let (key, _) = self
            .active
            .iter()
            .find(|(_, active)| !active.ambiguous && active.root == root)?;
        let context = self.context(path).filter(|context| context.root == root)?;
        self.history.record(key, context.branch)
    }

    fn start(&mut self, key: Key, identity: Identity) -> Option<SessionBranchUpdate> {
        if self
            .active
            .get(&key)
            .is_some_and(|active| active.identity.same_start(&identity))
        {
            return None;
        }
        let context = self.context(&key.path)?;
        let mut ambiguous = false;
        for (other, active) in &mut self.active {
            if active.root == context.root && other != &key {
                active.ambiguous = true;
                ambiguous = true;
            }
        }
        let update = if ambiguous {
            None
        } else {
            self.history.record(&key, context.branch)
        };
        self.active.insert(
            key,
            Execution {
                root: context.root,
                identity,
                ambiguous,
            },
        );
        update
    }

    fn finish(&mut self, key: Key, identity: Identity) -> Option<SessionBranchUpdate> {
        let Entry::Occupied(entry) = self.active.entry(key) else {
            return None;
        };
        if !entry.get().identity.accepts_end(&identity) {
            return None;
        }
        let (key, active) = entry.remove_entry();
        if active.ambiguous {
            return None;
        }
        let context = self
            .context(&key.path)
            .filter(|context| context.root == active.root)?;
        self.history.record(&key, context.branch)
    }
}

mod events {
    use super::{Identity, Key, SessionBranches};
    use caelum_protocol::{AntigravityEvent, CodexEvent, OpenCodeEvent, SessionBranchUpdate};

    enum ExecutionEvent {
        Started(Identity),
        Finished(Identity),
    }

    impl SessionBranches {
        pub fn codex_event(&self, event: &CodexEvent) -> Option<SessionBranchUpdate> {
            let change = match event.method.as_str() {
                "codex/processExited" => {
                    self.disconnect(&event.project_path, "codex");
                    return None;
                }
                "turn/started" => ExecutionEvent::Started,
                "turn/completed" => ExecutionEvent::Finished,
                _ => return None,
            };
            let id = event.params.get("threadId")?.as_str()?;
            let turn = event
                .params
                .pointer("/turn/id")?
                .as_str()
                .filter(|id| !id.is_empty())?;
            let key = Key::new(&event.project_path, "codex", id);
            self.execution(key, change(Identity::Codex(turn.into())))
        }

        pub fn opencode_event(&self, event: &OpenCodeEvent) -> Option<SessionBranchUpdate> {
            let change = match event.event_type.as_str() {
                "server.disconnected" => {
                    self.disconnect(&event.project_path, "opencode");
                    return None;
                }
                "session.execution.started" => ExecutionEvent::Started,
                "session.execution.succeeded"
                | "session.execution.failed"
                | "session.execution.interrupted" => ExecutionEvent::Finished,
                _ => return None,
            };
            let id = event.data.get("sessionID")?.as_str()?;
            let key = Key::new(&event.project_path, "opencode", id);
            self.execution(key, change(Identity::OpenCode(event.created)))
        }

        pub fn antigravity_event(&self, event: &AntigravityEvent) -> Option<SessionBranchUpdate> {
            let change = match event.method.as_str() {
                "antigravity/processExited" => {
                    self.disconnect(&event.project_path, "antigravity");
                    return None;
                }
                "antigravity/turnStarted" => ExecutionEvent::Started,
                "antigravity/turnCompleted" => ExecutionEvent::Finished,
                _ => return None,
            };
            let id = event.session_id.as_deref()?;
            let key = Key::new(&event.project_path, "antigravity", id);
            self.execution(key, change(Identity::Antigravity))
        }

        fn execution(&self, key: Key, event: ExecutionEvent) -> Option<SessionBranchUpdate> {
            self.actor
                .call(move |tracking| {
                    let key = tracking.resolve_key(key)?;
                    match event {
                        ExecutionEvent::Started(identity) => tracking.start(key, identity),
                        ExecutionEvent::Finished(identity) => tracking.finish(key, identity),
                    }
                })
                .flatten()
        }

        fn disconnect(&self, path: &str, provider: &'static str) {
            let path = path.to_owned();
            let _ = self.actor.call(move |tracking| {
                tracking
                    .active
                    .retain(|key, _| key.path != path || key.provider != provider);
            });
        }
    }
}

mod history {
    use super::Key;
    use crate::database::{SessionBranchHistory, WorkspaceDatabase};
    use caelum_protocol::{SessionBranchUpdate, SessionDetails};
    use std::collections::HashMap;

    pub(super) struct History {
        database: Option<WorkspaceDatabase>,
        saved: HashMap<Key, SessionBranchHistory>,
    }

    impl History {
        pub(super) fn new(database: Option<WorkspaceDatabase>) -> Self {
            Self {
                database,
                saved: HashMap::new(),
            }
        }

        pub(super) fn details(&mut self, key: Key, mut details: SessionDetails) -> SessionDetails {
            if let Some(saved) = self.get(&key) {
                details.branch.clone_from(&saved.branch);
                details.branches.clone_from(&saved.branches);
            } else if details.branch_is_current {
                details.branch = None;
                details.branches.clear();
            } else if let Some(branch) = &details.branch {
                let saved = self.store(key, Some(branch.clone()));
                details.branches.clone_from(&saved.branches);
            }
            details.branch_is_current = false;
            details
        }

        pub(super) fn record(
            &mut self,
            key: &Key,
            branch: Option<String>,
        ) -> Option<SessionBranchUpdate> {
            if self.get(key).is_some_and(|saved| saved.branch == branch) {
                return None;
            }
            let saved = self.store(key.clone(), branch);
            Some(SessionBranchUpdate {
                project_path: key.path.clone(),
                provider: key.provider.clone(),
                session_id: key.session.clone(),
                branch: saved.branch.clone(),
                branches: saved.branches.clone(),
            })
        }

        fn get(&mut self, key: &Key) -> Option<&SessionBranchHistory> {
            if !self.saved.contains_key(key) {
                let saved = self
                    .database
                    .as_ref()?
                    .session_branch(&key.path, &key.provider, &key.session)
                    .ok()??;
                self.saved.insert(key.clone(), saved);
            }
            self.saved.get(key)
        }

        fn store(&mut self, key: Key, branch: Option<String>) -> &SessionBranchHistory {
            if let Some(database) = &self.database {
                let _ = database.record_session_branch(
                    &key.path,
                    &key.provider,
                    &key.session,
                    branch.as_deref(),
                );
            }
            let saved = self
                .saved
                .entry(key)
                .or_insert_with(|| SessionBranchHistory {
                    branch: None,
                    branches: Vec::new(),
                });
            if let Some(name) = &branch {
                if !saved.branches.contains(name) {
                    saved.branches.push(name.clone());
                }
            }
            saved.branch = branch;
            saved
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use caelum_protocol::{AntigravityEvent, CodexEvent, LineChanges, OpenCodeEvent};
    use serde_json::json;
    use std::{fs, process::Command};
    use tempfile::TempDir;

    struct Fixture(TempDir);

    impl Fixture {
        fn new() -> Self {
            let parent = std::env::temp_dir().canonicalize().unwrap();
            let fixture = Self(tempfile::tempdir_in(parent).unwrap());
            git(&fixture.0, &["init", "-b", "main"]);
            git(&fixture.0, &["commit", "--allow-empty", "-m", "Initial"]);
            fixture
        }

        fn database(&self) -> WorkspaceDatabase {
            WorkspaceDatabase::open(self.0.path().join("workspace.sqlite3")).unwrap()
        }

        fn path(&self) -> &str {
            self.0.path().to_str().unwrap()
        }
    }

    fn git(path: impl AsRef<Path>, args: &[&str]) {
        let result = Command::new("git")
            .current_dir(path)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    fn native(branch: Option<&str>, current: bool) -> SessionDetails {
        SessionDetails {
            branch: branch.map(str::to_owned),
            branches: Vec::new(),
            branch_is_current: current,
            changes: Some(LineChanges {
                additions: 3,
                deletions: 1,
            }),
        }
    }

    fn codex(
        tracker: &SessionBranches,
        path: &str,
        session: &str,
        turn: &str,
        method: &str,
    ) -> Option<SessionBranchUpdate> {
        tracker.codex_event(&CodexEvent {
            project_path: path.into(),
            method: method.into(),
            params: json!({"threadId": session, "turn": {"id": turn}}),
            request_id: None,
        })
    }

    fn opencode(
        tracker: &SessionBranches,
        path: &str,
        session: &str,
        event: &str,
    ) -> Option<SessionBranchUpdate> {
        tracker.opencode_event(&OpenCodeEvent {
            project_path: path.into(),
            event_type: event.into(),
            data: json!({"sessionID": session}),
            id: None,
            created: None,
            location: None,
        })
    }

    fn turn(
        tracker: &SessionBranches,
        path: &str,
        provider: &str,
        starting: bool,
    ) -> Option<SessionBranchUpdate> {
        match provider {
            "codex" => {
                let method = if starting {
                    "turn/started"
                } else {
                    "turn/completed"
                };
                codex(tracker, path, "session", "turn", method)
            }
            "opencode" => {
                let event = if starting {
                    "session.execution.started"
                } else {
                    "session.execution.succeeded"
                };
                opencode(tracker, path, "session", event)
            }
            "antigravity" => {
                let method = if starting {
                    "antigravity/turnStarted"
                } else {
                    "antigravity/turnCompleted"
                };
                tracker.antigravity_event(&AntigravityEvent {
                    project_path: path.into(),
                    session_id: Some("session".into()),
                    method: method.into(),
                    params: json!({}),
                })
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn resetting_through_one_handle_replaces_tracking_for_every_clone() {
        let fixture = Fixture::new();
        let tracker = SessionBranches::new(None);
        let clone = tracker.clone();
        let path = fixture.path();
        codex(&clone, path, "session", "old", "turn/started");
        let database = fixture.database();
        database
            .record_session_branch(path, "codex", "session", Some("restored"))
            .unwrap();
        tracker.reset(database).unwrap();
        git(&fixture.0, &["checkout", "-b", "unowned"]);
        codex(&clone, path, "session", "old", "turn/completed");
        let details = clone.details(path, "codex", "session", native(None, false));
        assert_eq!(details.branches, ["restored"]);
    }

    #[test]
    fn execution_records_new_branches_and_survives_navigation_archive_and_restart() {
        let fixture = Fixture::new();
        let database = fixture.database();
        let tracker = SessionBranches::new(Some(database.clone()));
        let path = fixture.path();
        let recorded = tracker.details(path, "codex", "same-id", native(Some("recorded"), false));
        assert_eq!(recorded.branch.as_deref(), Some("recorded"));
        let live = tracker.details(path, "opencode", "same-id", native(Some("main"), true));
        assert_eq!(live.branch, None);
        codex(&tracker, path, "same-id", "turn-1", "turn/started");
        git(
            &fixture.0,
            &["checkout", "-b", "feature/created-during-turn"],
        );
        codex(&tracker, path, "same-id", "turn-1", "turn/completed");
        git(&fixture.0, &["checkout", "-b", "feature/other-session"]);
        opencode(&tracker, path, "same-id", "session.execution.started");
        opencode(&tracker, path, "same-id", "session.execution.succeeded");
        let details = tracker.details(path, "codex", "same-id", native(Some("main"), false));
        assert_eq!(
            details.branch.as_deref(),
            Some("feature/created-during-turn")
        );
        assert!(!details.branch_is_current);
        assert_eq!(
            details.branches,
            ["recorded", "main", "feature/created-during-turn"]
        );
        assert_eq!(details.changes, native(None, false).changes);
        database
            .remember_project(&Project::open(path).unwrap().info())
            .unwrap();
        database
            .select_session(path, "opencode", Some("same-id"))
            .unwrap();
        database
            .remove_session(path, "opencode", "same-id")
            .unwrap();
        database.sync_sessions(path, "opencode", &[]).unwrap();
        drop(tracker);
        drop(database);
        git(&fixture.0, &["checkout", "main"]);
        let restored = SessionBranches::new(Some(fixture.database()));
        let first = restored.details(path, "codex", "same-id", native(Some("main"), false));
        assert_eq!(first, details);
        let second = restored.details(path, "opencode", "same-id", native(Some("main"), true));
        assert_eq!(second.branch.as_deref(), Some("feature/other-session"));
        assert_eq!(second.branches, ["feature/other-session"]);
        let unobserved =
            restored.details(path, "opencode", "unobserved", native(Some("main"), true));
        assert_eq!(unobserved.branch, None);
    }

    #[test]
    fn older_opencode_completion_cannot_end_branch_tracking_for_a_new_execution() {
        let fixture = Fixture::new();
        let tracker = SessionBranches::new(None);
        let path = fixture.path();
        let event = |kind: &str, at| {
            tracker.opencode_event(&OpenCodeEvent {
                project_path: path.into(),
                event_type: kind.into(),
                data: json!({"sessionID": "session"}),
                id: None,
                created: Some(at),
                location: None,
            })
        };
        event("session.execution.started", 200).unwrap();
        assert!(event("session.execution.succeeded", 100).is_none());

        git(&fixture.0, &["checkout", "-b", "feature/current"]);
        let updates = tracker.refresh_checkout(&GitClient::new().repository_status(path).unwrap());
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].branch.as_deref(), Some("feature/current"));
    }

    #[test]
    fn git_refresh_publishes_active_branch_changes_before_execution_finishes() {
        for provider in ["codex", "opencode", "antigravity"] {
            let fixture = Fixture::new();
            let tracker = SessionBranches::new(Some(fixture.database()));
            let path = fixture.path();
            let event = |starting| turn(&tracker, path, provider, starting);
            assert_eq!(event(true).unwrap().branch.as_deref(), Some("main"));
            let stale_status = GitClient::new().repository_status(path).unwrap();
            git(&fixture.0, &["checkout", "-b", "feature/live"]);
            assert_eq!(
                tracker.refresh_checkout(&stale_status),
                vec![SessionBranchUpdate {
                    project_path: path.into(),
                    provider: provider.into(),
                    session_id: "session".into(),
                    branch: Some("feature/live".into()),
                    branches: vec!["main".into(), "feature/live".into()],
                }]
            );
            assert!(tracker.refresh_checkout(&stale_status).is_empty());
            let live = tracker.details(path, provider, "session", native(Some("main"), false));
            assert_eq!(live.branch.as_deref(), Some("feature/live"));
            let restored = SessionBranches::new(Some(fixture.database()));
            assert_eq!(
                restored.details(path, provider, "session", native(None, false)),
                live
            );
            git(&fixture.0, &["checkout", "--detach"]);
            assert_eq!(tracker.refresh_checkout(&stale_status)[0].branch, None);
            git(&fixture.0, &["checkout", "-b", "feature/finished"]);
            assert_eq!(
                event(false).unwrap().branch.as_deref(),
                Some("feature/finished")
            );
            git(&fixture.0, &["checkout", "main"]);
            assert!(tracker.refresh_checkout(&stale_status).is_empty());
            let finished = tracker.details(path, provider, "session", native(Some("main"), false));
            assert_eq!(finished.branch.as_deref(), Some("feature/finished"));
        }
    }

    #[test]
    fn one_execution_keeps_multiple_branches_through_detach_and_a_cold_restart() {
        for provider in ["codex", "opencode", "antigravity"] {
            let fixture = Fixture::new();
            let tracker = SessionBranches::new(Some(fixture.database()));
            let path = fixture.path();
            turn(&tracker, path, provider, true).unwrap();
            let status = GitClient::new().repository_status(path).unwrap();
            for branch in ["feature/first", "feature/second", "feature/third"] {
                git(&fixture.0, &["checkout", "-b", branch]);
                let updates = tracker.refresh_checkout(&status);
                assert_eq!(updates.len(), 1);
                assert_eq!(updates[0].branch.as_deref(), Some(branch));
                assert_eq!(updates[0].branches.last().map(String::as_str), Some(branch));
            }
            git(&fixture.0, &["checkout", "feature/first"]);
            let updates = tracker.refresh_checkout(&status);
            let expected = ["main", "feature/first", "feature/second", "feature/third"];
            assert_eq!(updates[0].branches, expected);
            git(&fixture.0, &["checkout", "--detach"]);
            let updates = tracker.refresh_checkout(&status);
            assert_eq!(updates[0].branch, None);
            assert_eq!(updates[0].branches, expected);
            drop(tracker);

            let tracker = SessionBranches::new(Some(fixture.database()));
            git(&fixture.0, &["checkout", "-b", "feature/after-restart"]);
            turn(&tracker, path, provider, true).unwrap();
            let details = tracker.details(
                path,
                provider,
                "session",
                native(Some("stale-native"), false),
            );
            assert_eq!(details.branch.as_deref(), Some("feature/after-restart"));
            assert_eq!(
                details.branches,
                [
                    "main",
                    "feature/first",
                    "feature/second",
                    "feature/third",
                    "feature/after-restart",
                ]
            );
            assert!(tracker
                .details(path, provider, "unobserved", native(None, false))
                .branches
                .is_empty());
        }
    }

    #[test]
    fn overlapping_sessions_in_the_same_checkout_do_not_claim_each_others_branch() {
        let fixture = Fixture::new();
        let tracker = SessionBranches::new(Some(fixture.database()));
        let nested = fixture.0.path().join("nested");
        fs::create_dir_all(&nested).unwrap();
        let nested = nested.to_str().unwrap();
        codex(&tracker, fixture.path(), "first", "turn-1", "turn/started");
        git(&fixture.0, &["checkout", "-b", "feature/ambiguous"]);
        opencode(&tracker, nested, "second", "session.execution.started");
        let status = GitClient::new().repository_status(nested).unwrap();
        assert!(tracker.refresh_checkout(&status).is_empty());
        codex(
            &tracker,
            fixture.path(),
            "first",
            "turn-1",
            "turn/completed",
        );
        opencode(&tracker, nested, "second", "session.execution.succeeded");
        let first = tracker.details(fixture.path(), "codex", "first", native(None, false));
        let second = tracker.details(nested, "opencode", "second", native(None, false));
        assert_eq!(first.branch.as_deref(), Some("main"));
        assert_eq!(first.branches, ["main"]);
        assert_eq!(second.branch, None);
        assert!(second.branches.is_empty());
        opencode(&tracker, nested, "second", "session.execution.started");
        opencode(&tracker, nested, "second", "session.execution.failed");
        let second = tracker.details(nested, "opencode", "second", native(None, false));
        assert_eq!(second.branch.as_deref(), Some("feature/ambiguous"));
    }

    #[test]
    fn linked_worktrees_are_independent_even_with_the_same_provider_session_id() {
        let fixture = Fixture::new();
        let checkout = fixture.0.path().join("checkout");
        git(
            &fixture.0,
            &[
                "worktree",
                "add",
                "-b",
                "feature/worktree",
                checkout.to_str().unwrap(),
            ],
        );
        let tracker = SessionBranches::new(Some(fixture.database()));
        let path = checkout.to_str().unwrap();
        codex(&tracker, fixture.path(), "same-id", "a", "turn/started");
        codex(&tracker, path, "same-id", "b", "turn/started");
        git(&fixture.0, &["checkout", "-b", "feature/root"]);
        git(&checkout, &["checkout", "-b", "feature/checkout"]);
        let status = GitClient::new().repository_status(path).unwrap();
        let updates = tracker.refresh_checkout(&status);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].project_path, path);
        assert_eq!(updates[0].branch.as_deref(), Some("feature/checkout"));
        let root = tracker.details(fixture.path(), "codex", "same-id", native(None, false));
        assert_eq!(root.branch.as_deref(), Some("main"));
        codex(&tracker, fixture.path(), "same-id", "a", "turn/completed");
        codex(&tracker, path, "same-id", "b", "turn/completed");
        let root = tracker.details(fixture.path(), "codex", "same-id", native(None, false));
        let linked = tracker.details(path, "codex", "same-id", native(None, false));
        assert_eq!(root.branch.as_deref(), Some("feature/root"));
        assert_eq!(root.branches, ["main", "feature/root"]);
        assert_eq!(linked.branch.as_deref(), Some("feature/checkout"));
        assert_eq!(linked.branches, ["feature/worktree", "feature/checkout"]);
    }

    #[test]
    fn stale_completions_errors_and_detached_heads_do_not_restore_a_previous_branch() {
        let fixture = Fixture::new();
        let tracker = SessionBranches::new(Some(fixture.database()));
        let path = fixture.path();
        codex(&tracker, path, "session", "old", "turn/started");
        codex(&tracker, path, "session", "new", "turn/started");
        git(&fixture.0, &["checkout", "-b", "feature/new"]);
        codex(&tracker, path, "session", "old", "turn/completed");
        let previous = tracker.details(path, "codex", "session", native(None, false));
        assert_eq!(previous.branch.as_deref(), Some("main"));
        codex(&tracker, path, "session", "new", "turn/completed");
        codex(&tracker, path, "session", "error", "turn/started");
        let root = fixture.0.path();
        fs::rename(root.join(".git"), root.join("hidden-git")).unwrap();
        codex(&tracker, path, "session", "error", "turn/completed");
        let current = tracker.details(path, "codex", "session", native(None, false));
        assert_eq!(current.branch.as_deref(), Some("feature/new"));
        fs::rename(root.join("hidden-git"), root.join(".git")).unwrap();
        codex(&tracker, path, "session", "detach", "turn/started");
        git(&fixture.0, &["checkout", "--detach"]);
        codex(&tracker, path, "session", "detach", "turn/completed");
        let restored = SessionBranches::new(Some(fixture.database()));
        let detached = restored.details(path, "codex", "session", native(Some("main"), false));
        assert_eq!(detached.branch, None);
    }
}

mod approval_policy;
mod archive;
mod auto_resume;
#[cfg(test)]
mod auto_resume_tests;
mod bindings;
mod completion;
mod composer;
mod controls;
mod events;
mod external;
mod focus;
mod fork;
mod history;
mod home;
mod notifications;
mod paste;
mod persistence;
mod project_config;
mod projects;
mod provider_switch;
mod queue;
mod relocation;
mod remote;
mod review;
mod scratch;
mod sessions;
mod shells;
mod side_question;
mod skills;
mod subagents;
mod submission;
mod tasks;
mod templates;
mod titles;
pub(crate) mod worktree_lifecycle;
#[cfg(test)]
mod worktree_lifecycle_tests;

pub use auto_resume::AutoResume;
pub use auto_resume::AutoResumePoll;
pub use auto_resume::AutoResumeReason;
pub use auto_resume::QueueState;
pub use auto_resume::WaitingResume;
pub use external::ExternalSession;
pub use fork::FilePreview;
pub use fork::ForkBoundary;
pub use fork::ForkPicker;
pub use fork::ForkPoint;
pub use fork::HistoryAction;
pub use home::Home;
pub use home::HomeDraft;
pub use project_config::PendingWorktreeSetup;
pub use projects::ProjectMove;
pub use remote::handoff::HandoffPhase;
pub use remote::handoff::HandoffSource;
pub use remote::handoff::VmDestination;
pub use remote::handoff::VmHandoff;
pub use remote::ssh::SshLaunch;
pub use tasks::WorktreeDestination;
pub use worktree_lifecycle::WorktreePruneGuard;

use std::collections::{BTreeSet, HashMap};

use caelum_protocol::{ApprovalPrompt, ProjectInfo, ProviderChoices, QuestionPrompt};

use super::{
    Attachment, Command, Conversation, Options, Preferences, Provider, QueuedPrompt, Scope,
    Services, SessionKey, SnapshotList, Summary, Task,
};
#[cfg(test)]
pub(super) use archive::ArchiveFixture;

pub struct Session {
    /// Stable across restoration, including before provider creation.
    pub local_id: uuid::Uuid,
    provider_switch: provider_switch::State,
    vm_link: Option<crate::remote::VmLink>,
    native_handoff: Option<crate::remote::Continuation>,
    pub scope: Scope,
    pub remote_id: Option<String>,
    external: Option<ExternalSession>,
    attaching_events: Vec<(String, serde_json::Value)>,
    relocation: relocation::Relocation,
    pub title: String,
    title_state: titles::TitleState,
    focus: focus::State,
    controls: controls::Status,
    /// Last meaningful activity in Unix milliseconds; selection and token deltas do not bump it.
    pub last_activity: Option<u64>,
    pub conversation: Conversation,
    pub options: Options,
    /// None inherits provider defaults. Some(empty) revokes previously writable roots.
    pub projects: Option<Vec<super::Binding>>,
    history: history::State,
    history_epoch: uuid::Uuid,
    submission: submission::Submission,
    priority: Option<queue::Priority>,
    native_command: Option<controls::NativeCommand>,
    acp_commands: Option<Vec<caelum_protocol::OpenCodeCommandInfo>>,
    pub error: Option<String>,
    /// A failed or cancelled submission stays available without replacing a
    /// newer editor draft. The UI can explicitly restore/copy it.
    pub failed_prompt: Option<String>,
    pub draft: String,
    paste: paste::State,
    pub attachments: SnapshotList<Attachment>,
    pub attaching: usize,
    pub attachment_errors: Vec<(String, String)>,
    pub completion_caret: Option<usize>,
    pub completion_generation: u64,
    pub queue: Vec<QueuedPrompt>,
    pub inbox: super::Inbox,
    pub queue_state: QueueState,
    question_wait: Option<submission::QuestionWait>,
    archive_status: archive::Status,
    local_visibility: bool,
    pub reading: f32,
    pub unread: bool,
    pub origin: Option<caelum_protocol::SessionOrigin>,
    pub pinned: bool,
    pub unbound: bool,
    pub(crate) draft_only: bool,
    pub bookmarked_entries: Vec<String>,
    pub checkpoints: SnapshotList<crate::checkpoints::TurnCheckpoint>,
    pub shells: Vec<caelum_protocol::OpenCodeBackgroundShell>,
    pub background_tasks: Vec<crate::opencode::BackgroundTask>,
    pub background_dirty: bool,
    shell_revision: u64,
    shell_poll_failed: bool,
    pub details: Option<caelum_protocol::SessionDetails>,
    side_question: side_question::State,
    pub side_draft: String,
    pub side_attachments: Vec<Attachment>,
    pub side_completion_caret: Option<usize>,
    pub disconnected: bool,
    options_dirty: bool,
    revision: u64,
    seen_events: SeenEvents,
    usage: crate::telemetry::Tracking,
}

#[derive(Default)]
struct SeenEvents {
    order: std::collections::VecDeque<String>,
    ids: std::collections::HashSet<String>,
}

impl SeenEvents {
    fn insert(&mut self, id: &str) -> bool {
        if self.ids.contains(id) {
            return false;
        }
        let owned = id.to_owned();
        self.ids.insert(owned.clone());
        self.order.push_back(owned);
        if self.order.len() > 512 {
            if let Some(evicted) = self.order.pop_front() {
                self.ids.remove(&evicted);
            }
        }
        true
    }

    fn clear(&mut self) {
        self.order.clear();
        self.ids.clear();
    }
}

impl Session {
    pub fn turn_usage(&self, now: u64) -> Option<crate::telemetry::TurnUsage> {
        self.usage.snapshot(now)
    }

    fn new(scope: Scope) -> Self {
        Self {
            local_id: uuid::Uuid::new_v4(),
            provider_switch: Default::default(),
            vm_link: None,
            native_handoff: None,
            scope,
            remote_id: None,
            external: None,
            attaching_events: Vec::new(),
            relocation: Default::default(),
            title: "New session".into(),
            title_state: Default::default(),
            focus: Default::default(),
            controls: Default::default(),
            last_activity: None,
            conversation: Conversation::default(),
            options: Options::default(),
            projects: None,
            history: Default::default(),
            history_epoch: uuid::Uuid::new_v4(),
            submission: Default::default(),
            priority: None,
            native_command: None,
            acp_commands: None,
            error: None,
            failed_prompt: None,
            draft: String::new(),
            paste: Default::default(),
            attachments: SnapshotList::default(),
            attaching: 0,
            attachment_errors: Vec::new(),
            completion_caret: None,
            completion_generation: 0,
            queue: Vec::new(),
            inbox: Default::default(),
            queue_state: QueueState::Active,
            question_wait: None,
            archive_status: Default::default(),
            local_visibility: false,
            reading: -1.0,
            unread: false,
            origin: None,
            pinned: false,
            unbound: false,
            draft_only: false,
            bookmarked_entries: Vec::new(),
            checkpoints: SnapshotList::default(),
            shells: Vec::new(),
            background_tasks: Vec::new(),
            background_dirty: false,
            shell_revision: 0,
            shell_poll_failed: false,
            details: None,
            side_question: Default::default(),
            side_draft: String::new(),
            side_attachments: Vec::new(),
            side_completion_caret: None,
            disconnected: false,
            options_dirty: false,
            revision: 0,
            seen_events: Default::default(),
            usage: Default::default(),
        }
    }

    pub fn queue_paused(&self) -> bool {
        self.queue_state.is_paused()
    }

    pub fn pause_queue(&mut self) {
        self.queue_state = QueueState::Paused;
    }

    pub fn waiting_resume(&self) -> Option<&WaitingResume> {
        self.queue_state.waiting()
    }

    pub fn auto_resume(&self) -> AutoResume {
        self.queue_state.auto_resume()
    }

    pub fn key(&self) -> Option<SessionKey> {
        self.remote_id.as_ref().map(|id| SessionKey {
            scope: self.scope.clone(),
            id: id.clone(),
        })
    }

    pub fn working(&self) -> bool {
        self.submitting() || self.conversation.working()
    }

    pub fn is_bookmarked(&self, entry_id: &str) -> bool {
        self.bookmarked_entries.iter().any(|id| id == entry_id)
    }

    pub(crate) fn record_checkpoint(&mut self, checkpoint: crate::checkpoints::TurnCheckpoint) {
        self.checkpoints.push(checkpoint);
        if self.checkpoints.len() > crate::checkpoints::MAX_SESSION_CHECKPOINTS {
            self.checkpoints.remove(0);
        }
    }

    fn record_activity(&mut self, at: u64) {
        self.last_activity = Some(self.last_activity.unwrap_or_default().max(at));
    }

    pub fn attachment_error(&mut self, name: String, error: String) {
        self.attachment_errors.retain(|(path, _)| *path != name);
        if self.attachment_errors.len() == 16 {
            self.attachment_errors.remove(0);
        }
        self.attachment_errors.push((name, error));
    }

    fn has_context(&self) -> bool {
        self.remote_id.is_some()
            || !self.conversation.entries.is_empty()
            || !self.draft.trim().is_empty()
            || !self.attachments.is_empty()
            || !self.queue.is_empty()
            || !self.inbox.items.is_empty()
            || self.title != "New session"
    }

    pub fn can_send(&self) -> bool {
        self.scope.provider_available()
            && self.interactive()
            && !self.rewinding()
            && !self.relocation.pending()
            && !self.working()
            && self.priority.is_none()
            && self.question_wait.is_none()
            && self.loaded()
            && !self.loading()
            && !self.disconnected
            && !self.stopping()
            && !self.archived()
            && !self.forgotten()
            && !self.archiving()
            && self.attaching == 0
    }

    /// Whether a draft may be submitted, including to the queue while working.
    pub fn can_submit(&self) -> bool {
        self.scope.provider_available()
            && self.interactive()
            && !self.rewinding()
            && !self.relocation.pending()
            && !self.archived()
            && !self.forgotten()
            && !self.stopping()
            && !self.archiving()
            && self.attaching == 0
            && !self.commanding()
    }

    /// Whether a pending provider question or approval can still be answered here.
    /// The session may be mid-turn, but it must be connected and not busy with a
    /// lifecycle operation that would discard the reply.
    pub fn can_answer_request(&self) -> bool {
        self.scope.provider_available()
            && self.interactive()
            && self.remote_id.is_some()
            && !self.rewinding()
            && !self.relocation.pending()
            && self.loaded()
            && !self.loading()
            && !self.disconnected
            && !self.stopping()
            && !self.archived()
            && !self.forgotten()
            && !self.archiving()
            && !self.deleting()
    }
}

enum Pending {
    SshProbe(Box<remote::ssh::Probe>),
    ScopedApproval(approval_policy::Attempt),
    Templates,
    PreviousHistory(usize, usize),
    Remote(remote::Lane),
    ConversationControl(usize, SessionKey, controls::Operation),
    Fork(fork::Request),
    Home(home::Request),
    Inbox(usize, u64),
    Enqueue(usize, String),
    Steer(usize),
    RemoveQueued(usize, String),
    Control(usize),
    Generate(usize),
    RegenerateTitle(usize),
    SessionFocus(usize),
    Notify,
    Load,
    Save,
    Task(Task),
    Commands(Scope),
    Skills(Scope),
    Shells(usize, shells::Read),
    BackgroundTasks(usize, SessionKey),
    ShellHistory(usize, SessionKey),
    ListArchived(Scope),
    Archive(usize),
    DeleteSession(usize),
    Attachment(usize, String),
    HydratePaste(usize),
    Mention {
        index: usize,
        side: bool,
        name: String,
        generation: u64,
        draft: String,
        token: super::Completion,
        replacement: String,
    },
    Details(usize),
    Open(Option<Provider>, u64),
    List(Scope),
    Choices {
        scope: Scope,
        stale: bool,
    },
    Resume(usize),
    VerifyOpenCodeMove(usize),
    History(usize),
    Start(usize),
    CheckHandoff(usize),
    Send(usize),
    Cancel(usize),
    Request {
        approval_attempt: Option<String>,
        provider: String,
        project: String,
        session: Option<String>,
    },
}

/// View-independent workspace coordinator. Stable local session indices survive
/// first-send creation; every pending request carries its original owner.
#[derive(Default)]
pub struct Workspace {
    policy: approval_policy::State,
    pub templates: crate::templates::Catalog,
    fork: Option<ForkPicker>,
    handoff: Option<VmHandoff>,
    pub home: Home,
    pub remote: crate::remote::State,
    pub window_background: bool,
    pub conversation_hidden: bool,
    pub projects: Vec<ProjectInfo>,
    pub project_roots: std::collections::BTreeMap<String, String>,
    pub sessions: Vec<Session>,
    pub selected: Option<usize>,
    // Keep a manual reminder on the open conversation until the next selection.
    unread_hold: Option<usize>,
    pub open_tabs: Vec<super::FeedSession>,
    pub active_project: Option<String>,
    pub choices: HashMap<Scope, ProviderChoices>,
    pub skills: HashMap<Scope, Result<Vec<crate::opencode::Skill>, String>>,
    pub notices: HashMap<Scope, String>,
    dirty_checkouts: std::collections::HashSet<String>,
    refresh_after: HashMap<String, Task>,
    pub approvals: Vec<ApprovalPrompt>,
    pub questions: Vec<QuestionPrompt>,
    pub error: Option<String>,
    pub services: Services,
    pub runner: crate::runner::WorkspaceRunner,
    pub preferences: Preferences,
    notifications: notifications::State,
    pub provider_commands: HashMap<Scope, Vec<caelum_protocol::OpenCodeCommandInfo>>,
    archive_notice: Option<archive::Notice>,
    archive_revision: u64,
    archive_notice_revision: u64,
    navigation: u64,
    persistence: persistence::State,
    durable_outgoing: Vec<(u64, Command)>,
    ready_outgoing: Vec<(u64, Command)>,
    detail_queue: Vec<usize>,
    pending: HashMap<u64, Pending>,
    outgoing: Vec<(u64, Command)>,
    next_request: u64,
    project_open: Option<u64>,
    launches: HashMap<u64, (tasks::WorktreeDestination, u64)>,
    pending_ci_fixes: HashMap<u64, review::PendingCiFix>,
    pending_worktree_setups: std::collections::BTreeMap<String, PendingWorktreeSetup>,
    remembered: HashMap<String, usize>,
    remembered_checkouts: HashMap<String, usize>,
    managed_worktrees: BTreeSet<String>,
    worktree_lifecycle: worktree_lifecycle::State,
    worktree_discards: std::collections::VecDeque<(u64, String, crate::worktrees::WorktreeChanges)>,
    deferred_lists: HashMap<Scope, (u64, Vec<Summary>)>,
    /// Closing only removes open navigation. Reject earlier discovery/open replies
    /// without invalidating the stable sessions or their in-flight work.
    closed_projects: HashMap<String, u64>,
}

impl Workspace {
    pub fn run_checkout_command(&mut self, project: String, command: String) -> Option<u64> {
        if self.native_checkout(&project).is_some() {
            return None;
        }
        if let Some(blocker) = self.worktree_prune_blocker(&project) {
            self.services.checkouts.entry(project).or_default().error = Some(blocker.into());
            return None;
        }
        let (run_id, command) = self.runner.start(&project, command)?;
        self.next_request += 1;
        let id = self.next_request;
        self.outgoing.push((
            id,
            Command::RunCommand {
                project,
                run_id,
                command,
            },
        ));
        Some(run_id)
    }

    pub fn stop_checkout_command(&mut self, project: &str) -> bool {
        if self.native_checkout(project).is_some() {
            return false;
        }
        let Some(run_id) = self.runner.running_id(project) else {
            return false;
        };
        self.next_request += 1;
        let id = self.next_request;
        self.outgoing.push((
            id,
            Command::StopCommand {
                project: project.to_owned(),
                run_id,
            },
        ));
        true
    }

    pub fn attach_runner_output(&mut self, session_index: usize, project: &str) -> bool {
        let Some(run) = self.runner.get(project) else {
            return false;
        };
        let Some(command) = run.state.command() else {
            return false;
        };
        let Some((output, truncated)) = run.state.output() else {
            return false;
        };
        let Some(session) = self.sessions.get_mut(session_index) else {
            return false;
        };
        let status = match &run.state {
            crate::runner::RunState::Running { .. } => "running".to_owned(),
            crate::runner::RunState::Exited { code: Some(c), .. } => format!("exit {c}"),
            crate::runner::RunState::Exited { code: None, .. } => "exited".to_owned(),
            crate::runner::RunState::Cancelled { .. } => "stopped".to_owned(),
            _ => String::new(),
        };
        let label = format!("Command output: {command}");
        let body = format!("$ {command} ({status})\n\n{output}");
        session
            .attachments
            .push(super::Attachment::new(label, body, None, truncated));
        true
    }

    pub fn dismiss_session_error(&mut self, index: usize) {
        if let Some(session) = self.sessions.get_mut(index) {
            session.error = None;
        }
    }

    fn record_usage(&mut self, row: crate::telemetry::Record) {
        self.next_request += 1;
        self.outgoing
            .push((self.next_request, Command::RecordUsage(row)));
    }

    fn request(&mut self, command: Command, pending: Pending) -> u64 {
        if matches!(command, Command::Notify(..)) && self.preferences.sound_volume > 0 {
            self.request(
                Command::Sound(self.preferences.sound_volume),
                Pending::Notify,
            );
        }
        let id = self.next_request_id();
        self.queue_request(id, command, pending);
        id
    }

    fn next_request_id(&mut self) -> u64 {
        self.next_request += 1;
        self.next_request
    }

    fn queue_request(&mut self, id: u64, mut command: Command, pending: Pending) {
        self.track_native_request(id, &mut command, &pending);
        crate::diagnostics::command("created", id, &command);
        self.pending.insert(id, pending);
        self.outgoing.push((id, command));
    }
}

fn update_summary(session: &mut Session, summary: Summary, request: u64) {
    if !session.working() || session.last_activity.is_none() || session.revision == 0 {
        if let Some(at) = summary.updated_at {
            session.record_activity(at);
        }
    }
    if session.title_state.allows_snapshot(request) {
        if let Some(title) = summary
            .title
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
        {
            session.title = title.to_owned();
        }
    }
    if !session.options_dirty {
        // Session listings have neither field. A resumed model with no tier
        // inherits its own default, even when the previous turn used Fast.
        if summary.options.model.is_some() || summary.options.service_tier.is_some() {
            session.options.service_tier = summary.options.service_tier;
        }
        if summary.options.model.is_some() {
            session.options.model = summary.options.model;
            session.options.effort = summary.options.effort;
        }
        if summary.options.agent.is_some() {
            session.options.agent = summary.options.agent;
        }
    } else if session.options.service_tier.is_none()
        && session.options.model == summary.options.model
    {
        // An older snapshot may be missing the tier. Never import a tier for
        // a model the user has already switched away from.
        session.options.service_tier = summary.options.service_tier;
    }
    // Multi-project turns force "never" to disable escalation, regardless of the preset.
    if let Some(permissions) = summary.options.permissions {
        if session.projects.is_none()
            && (!session.options_dirty || session.options.permissions.is_none())
        {
            session.options.permissions = Some(permissions);
        }
    }
}

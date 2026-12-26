use crate::application::{Preferences, Provider};
use crate::github;
use caelum_protocol::*;
use std::collections::BTreeMap;

fn default_usage_provider() -> Provider {
    Provider::OpenCode
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Task {
    Shell {
        project: String,
        session: String,
        id: String,
        stop: bool,
    },
    #[serde(skip)]
    Reveal {
        project: String,
        path: String,
    },
    EncodeImage {
        project: String,
        bytes: Vec<u8>,
    },
    #[serde(skip)]
    Updates,
    #[serde(skip)]
    Update(crate::updates::Job),
    #[serde(skip)]
    HostStats,
    #[serde(skip)]
    InstalledProviders,
    Image {
        project: String,
        source: String,
    },
    Usage {
        project: String,
        #[serde(default = "default_usage_provider")]
        provider: crate::application::Provider,
    },
    VmChatGptLoginStart {
        project: String,
    },
    VmChatGptLoginPoll {
        project: String,
        attempt_id: String,
    },
    Stats {
        project: String,
        filter: OpenCodeStatsFilter,
    },
    AttachPullRequest {
        project: String,
        url: String,
    },
    HydratePaste {
        project: String,
        text: String,
    },
    Completions {
        project: String,
        query: String,
    },
    Templates {
        project: String,
    },
    ProjectConfig {
        project: String,
    },
    Directory {
        project: String,
        path: String,
        offset: usize,
    },
    File {
        project: String,
        path: String,
    },
    Search {
        project: String,
        query: String,
        mode: ProjectSearchMode,
    },
    Git {
        project: String,
    },
    SwitchBranch {
        project: String,
        branch: String,
    },
    Diff {
        project: String,
        path: String,
    },
    CheckpointDiff {
        project: String,
        tree_oid: String,
    },
    RestoreCheckpoint {
        project: String,
        tree_oid: String,
        expected_worktree: Option<String>,
        /// `None` restores the whole checkpoint diff; `Some` keeps other edits.
        paths: Option<Vec<String>>,
        /// Turn-recorded patches. When present, Undo verifies every after-image first.
        edits: Option<Vec<crate::checkpoints::TurnEdit>>,
    },
    Worktrees {
        project: String,
        directory: String,
    },
    CreateWorktree {
        project: String,
        branch: String,
        base: String,
        directory: String,
    },
    RemoveWorktree {
        project: String,
        path: String,
        /// Only the local user can confirm discarding a freshly inspected checkout.
        #[serde(skip)]
        discard: Option<crate::worktrees::WorktreeChanges>,
    },
    RenameWorktree {
        project: String,
        path: String,
        name: String,
        directory: String,
    },
    WorktreeLifecycle {
        project: String,
        managed: std::collections::BTreeSet<String>,
        idle_days: u32,
        activity: BTreeMap<String, WorktreeActivity>,
        generation: u64,
    },
    PruneMerged {
        project: String,
        managed: std::collections::BTreeSet<String>,
        targets: Vec<WorktreeLifecycle>,
        automatic: bool,
        generation: u64,
        #[serde(skip)]
        guard: Option<crate::application::WorktreePruneGuard>,
    },
    Discover {
        project: String,
        branch: String,
    },
    Details {
        project: String,
        url: String,
    },
    ReviewCache {
        project: String,
        url: String,
    },
    ReviewFiles {
        project: String,
        url: String,
        head: String,
        base: String,
        page: u32,
    },
    Feedback {
        project: String,
        url: String,
        head: String,
        kind: GitHubFeedbackKind,
        cursor: Option<String>,
        thread: Option<String>,
    },
    Merge {
        project: String,
        url: String,
        head: String,
        method: GitHubMergeMethod,
    },
    SetAutoMerge {
        project: String,
        url: String,
        head: String,
        /// `Some(method)` enables auto-merge; `None` disables it.
        method: Option<GitHubMergeMethod>,
    },
    UpdateBranch {
        project: String,
        url: String,
        head: String,
    },
    WriteReview {
        project: String,
        url: String,
        head: String,
        base: String,
        action: GitHubReviewWrite,
    },
    CheckLogs {
        project: String,
        url: String,
        head: String,
        check_name: String,
        details_url: String,
    },
    #[serde(skip)]
    ImportSettings {
        path: String,
    },
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub enum TaskReply {
    Templates(Vec<crate::templates::Template>),
    ProjectConfig(Option<crate::project_config::ProjectConfig>),
    Shell(String),
    ShellEnded(crate::opencode::ShellEnd, String),
    #[serde(skip)]
    Updates(UpdateCheck),
    #[serde(skip)]
    Update(crate::updates::Reply),
    #[serde(skip)]
    HostStats(crate::host_stats::HostSample),
    #[serde(skip)]
    InstalledProviders(Vec<crate::application::Provider>),
    Image(String),
    Usage(serde_json::Value),
    VmChatGptLogin(VmChatGptLoginAttempt),
    VmChatGptLoginStatus(VmChatGptLoginStatus),
    Stats(OpenCodeStats),
    Directory(ProjectDirectoryListing),
    File(ProjectFileContent),
    Binary {
        size: u64,
        prefix: Vec<u8>,
    },
    PdfPage(String),
    Hydrated(crate::application::Attachment),
    Search(ProjectSearchResults),
    Git(GitRepositoryStatus, Vec<SessionBranchUpdate>),
    Diff(GitFileDiff),
    CheckpointDiff(crate::checkpoints::CheckpointDiff),
    CheckpointRestored(Vec<String>),
    Worktrees(Option<GitWorktrees>),
    Worktree(GitWorktree),
    #[serde(skip)]
    WorktreeChanges(crate::worktrees::WorktreeChanges),
    /// Branches checked out elsewhere on this host are navigation choices,
    /// never filesystem paths for the laptop's worktree manager.
    #[serde(skip)]
    SshBranches {
        listing: GitWorktrees,
        checked_out: BTreeMap<String, String>,
    },
    /// A new physical directory on the request's SSH host, never a local project.
    #[serde(skip)]
    SshWorktree(String),
    WorktreeLifecycle(WorktreeLifecycleSnapshot),
    WorktreePruned(WorktreePruneReport),
    Discovered(Option<GitHubPullRequest>),
    Details(Box<GitHubPullRequestDetails>),
    ReviewCache(Option<Box<github::CachedReview>>),
    ReviewFiles(GitHubPullRequestFiles),
    Feedback(GitHubPullRequestFeedback),
    AutoMerge(GitHubAutoMergeResult),
    ReviewWritten(GitHubReviewWriteResult),
    CheckLogs(GitHubCheckLogs),
    #[serde(skip)]
    Preferences(Box<Preferences>),
    Done,
}

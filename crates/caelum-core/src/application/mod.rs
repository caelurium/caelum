//! Framework-independent application boundary. Blocking provider work belongs to
//! `Runtime`; `Workspace` owns scoped requests and conversation reconciliation.

pub mod commands;
mod composer;
mod conversation;
mod export;
mod feed;
pub mod forms;
pub mod handoff;
mod inbox;
mod notifications;
pub(crate) mod paste;
mod persistence;
pub mod presentation;
mod runtime;
mod services;
pub mod subagents;
mod workspace;

pub(crate) use composer::provider_prompt;
pub use composer::{
    skill_mentions, split_context, Attachment, AttachmentKind, Completion, CompletionKind,
    QueuedPrompt,
};
pub use conversation::{
    ContextBreakdown, ContextCategory, ContextCategoryShare, ContextItem, ContextLevel,
    ContextThresholds, Conversation, Entry, EntryKind, TaskRail, TaskStep, TaskStepStatus,
    TokenUsage, ToolLatency, TurnLatencyBreakdown,
};
pub use export::ExportFormat;
pub use feed::ActivityHistogram;
pub use feed::OverviewActivity;
pub use feed::SessionBucket;
pub use feed::SessionScope;
pub use feed::{FeedSession, StreamProgress};
pub use inbox::{Inbox, InboxPrompt, SavedInboxPrompt};
pub use notifications::Notification;
pub use paste::PasteKind;
pub use persistence::{
    MonitorKind, MonitorPreferences, Preferences, RecoveryCopy, RecoveryPreview, SavedSession,
    Snapshot, SnapshotList, Store, StoreLock, TranscriptDensity,
};
pub use runtime::{Command, Event, OpenCodeMove, ProviderRuntime, Reply, Runtime, Steering};
pub use services::{Checkout, Review, Services, Task, TaskReply};
#[cfg(test)]
use workspace::ArchiveFixture;
pub use workspace::AutoResume;
pub use workspace::AutoResumePoll;
pub use workspace::AutoResumeReason;
pub use workspace::ExternalSession;
pub use workspace::FilePreview;
pub use workspace::ForkBoundary;
pub use workspace::ForkPicker;
pub use workspace::ForkPoint;
pub use workspace::HandoffPhase;
pub use workspace::HandoffSource;
pub use workspace::HistoryAction;
pub use workspace::Home;
pub use workspace::HomeDraft;
pub use workspace::PendingWorktreeSetup;
pub use workspace::ProjectMove;
pub use workspace::QueueState;
pub use workspace::Session;
pub use workspace::SshLaunch;
pub use workspace::VmDestination;
pub use workspace::VmHandoff;
pub use workspace::WaitingResume;
pub use workspace::Workspace;
pub use workspace::WorktreeDestination;
#[doc(hidden)]
pub use workspace::WorktreePruneGuard;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Codex,
    OpenCode,
    Antigravity,
}

impl Provider {
    pub const ALL: [Self; 3] = [Self::Codex, Self::OpenCode, Self::Antigravity];

    pub fn supports_skills(self) -> bool {
        matches!(self, Self::Codex | Self::OpenCode | Self::Antigravity)
    }

    pub fn for_project(project: Option<&str>) -> &'static [Self] {
        if project.is_some_and(crate::remote::native::runner_project) {
            return &[Self::OpenCode];
        }
        if project
            .and_then(crate::remote::native::checkout_id)
            .is_some()
        {
            &[Self::Codex]
        } else {
            &Self::ALL
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Antigravity => "Antigravity",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Antigravity => "antigravity",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Scope {
    pub project: String,
    pub provider: Provider,
}

impl Scope {
    pub fn for_project(project: &str) -> impl Iterator<Item = Self> + '_ {
        Provider::for_project(Some(project))
            .iter()
            .map(move |&provider| Self {
                project: project.to_owned(),
                provider,
            })
    }

    pub fn provider_available(&self) -> bool {
        Provider::for_project(Some(&self.project)).contains(&self.provider)
    }

    fn for_new_session(mut self) -> Self {
        if !self.provider_available() {
            self.provider = Provider::for_project(Some(&self.project))[0];
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionKey {
    pub scope: Scope,
    pub id: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CodexPermissions {
    #[default]
    Ask,
    AutoReview,
    AutoWorkspace,
    FullAccess,
}

impl CodexPermissions {
    pub const ALL: [Self; 4] = [
        Self::Ask,
        Self::AutoReview,
        Self::AutoWorkspace,
        Self::FullAccess,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::AutoReview => "auto-review",
            Self::AutoWorkspace => "auto-workspace",
            Self::FullAccess => "full-access",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "ask" => Some(Self::Ask),
            "auto-review" => Some(Self::AutoReview),
            "auto-workspace" => Some(Self::AutoWorkspace),
            "full-access" => Some(Self::FullAccess),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ask => "Ask before running",
            Self::AutoReview => "Auto-review with Guardian",
            Self::AutoWorkspace => "Auto-approve workspace",
            Self::FullAccess => "Full access",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::AutoReview => "Auto-review",
            Self::AutoWorkspace => "Auto (workspace)",
            Self::FullAccess => "Full access",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Ask | Self::AutoWorkspace => "Workspace writes and network access",
            Self::AutoReview => "Reviews requests outside the sandbox",
            Self::FullAccess => "No approvals or sandbox restrictions",
        }
    }

    pub(crate) fn approval_policy(self) -> &'static str {
        match self {
            Self::Ask => "untrusted",
            Self::AutoReview => "on-request",
            Self::AutoWorkspace | Self::FullAccess => "never",
        }
    }

    pub(crate) fn approvals_reviewer(self) -> &'static str {
        match self {
            Self::AutoReview => "auto_review",
            _ => "user",
        }
    }

    pub(crate) fn sandbox(self) -> &'static str {
        match self {
            Self::Ask | Self::AutoReview | Self::AutoWorkspace => "workspace-write",
            Self::FullAccess => "danger-full-access",
        }
    }

    pub(crate) fn sandbox_policy(self) -> serde_json::Value {
        match self {
            Self::Ask | Self::AutoWorkspace => {
                serde_json::json!({ "type": "workspaceWrite", "networkAccess": true })
            }
            Self::AutoReview => {
                serde_json::json!({ "type": "workspaceWrite", "networkAccess": false })
            }
            Self::FullAccess => serde_json::json!({ "type": "dangerFullAccess" }),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Omitted inherits Codex's tier; "default" explicitly selects standard speed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permissions: Option<CodexPermissions>,
}

impl Options {
    fn apply_model_defaults(&mut self, choices: &caelum_protocol::ProviderChoices) {
        if self.model.is_none() {
            self.model.clone_from(&choices.default_model);
        }
        if let Some(model) = choices
            .models
            .iter()
            .find(|m| Some(&m.id) == self.model.as_ref())
        {
            self.service_tier = self
                .service_tier
                .as_deref()
                .and_then(|id| model.service_tier_id(id))
                .or(model.default_service_tier.as_deref())
                .map(str::to_owned);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub worktree: String,
    pub access: Access,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Read,
    Write,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectGroup {
    pub worktree: String,
    pub projects: Vec<Binding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Summary {
    /// Provider activity time in Unix milliseconds.
    pub updated_at: Option<u64>,
    pub key: SessionKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub title: String,
    pub working: bool,
    pub options: Options,
}

#[cfg(test)]
mod parity_tests;
#[cfg(test)]
mod tests;

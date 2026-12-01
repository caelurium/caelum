//! A swarm belongs to one OpenCode lead. Worker identities include their checkout.
use super::{Options, SessionKey};
use caelum_protocol::ProjectInfo;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod backend;
mod changes;
mod evidence;
mod lifecycle;
mod mail;
mod messages;
mod notebook;
mod pool;
mod reports;
mod task;
pub use evidence::FinalReport;
pub use evidence::Recovery;
pub use evidence::WorkerAction;
pub(crate) use mail::BatchState;
pub(crate) use mail::Items;
pub use mail::MailRead;
pub use mail::MailState;
pub use mail::Mailbox;
pub(crate) use messages::Assignment;
pub(crate) use messages::AssignmentContents;
pub use messages::Message;
pub use messages::MessageId;
pub use messages::MessageKind;
pub use messages::MessageStatus;
pub use messages::Peer;
pub use notebook::Notebook;
pub(crate) use notebook::NotebookPage;
pub use pool::{suggested_vms, Delivery, Handoff, PendingRunner, Runner, MAX_PROVISION_VMS};
pub use reports::Confirmation;
pub(crate) use task::assignment_id;
pub use task::Task;
#[cfg(test)]
mod tests;

pub const MAX_WORKERS: usize = 64;
pub const MAX_GOAL_BYTES: usize = 8192;
pub const DEFAULT_CONCURRENCY: usize = 4;

fn default_concurrency() -> usize {
    DEFAULT_CONCURRENCY
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub id: Option<String>,
    pub effort: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pool: Vec<Runner>,
    pub workers: usize,
    pub writers: usize,
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
    pub default_model: Model,
    pub explorer_model: Model,
    pub writer_model: Model,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            pool: Vec::new(),
            workers: 4,
            writers: 0,
            concurrency: DEFAULT_CONCURRENCY,
            default_model: Model::default(),
            explorer_model: Model::default(),
            writer_model: Model::default(),
        }
    }
}

impl Setup {
    pub fn effective_concurrency(&self) -> usize {
        self.concurrency.clamp(1, self.workers.max(1))
    }
    pub fn validate(&self, goal: &str) -> Result<(), String> {
        if goal.trim().is_empty() || goal.len() > MAX_GOAL_BYTES {
            return Err("Enter a swarm goal of up to 8 KiB.".into());
        }
        if !(1..=MAX_WORKERS).contains(&self.workers) || self.writers > self.workers {
            return Err(format!(
                "Choose 1–{MAX_WORKERS} workers, with at most one writer per worker."
            ));
        }
        self.check_capacity()
    }

    pub fn model(&self, role: Role) -> &Model {
        let selected = match role {
            Role::Explore => &self.explorer_model,
            Role::Write => &self.writer_model,
        };
        if selected.id.is_some() {
            selected
        } else {
            &self.default_model
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    Explore,
    Write,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Self::Explore => "Explorer",
            Self::Write => "Writer",
        }
    }

    pub(crate) fn agent(self) -> &'static str {
        match self {
            Self::Explore => "explore",
            Self::Write => "general",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Turn {
    Assigned,
    Undelivered,
    Running,
    Complete,
    Failed(String),
    Interrupted,
    Unconfirmed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkerState {
    Queued,
    Preparing,
    Child { key: SessionKey, turn: Turn },
    Failed(String),
    Stopped,
}

impl WorkerState {
    pub fn key(&self) -> Option<&SessionKey> {
        match self {
            Self::Child { key, .. } => Some(key),
            _ => None,
        }
    }

    pub fn settled(&self) -> bool {
        matches!(
            self,
            Self::Child {
                turn: Turn::Complete | Turn::Failed(_) | Turn::Interrupted | Turn::Undelivered,
                ..
            } | Self::Failed(_)
                | Self::Stopped
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worker {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    pub title: String,
    pub brief: String,
    pub role: Role,
    pub model: Model,
    pub state: WorkerState,
    pub report: String,
}

impl Worker {
    pub(super) fn prompt(&self, goal: &str) -> String {
        let instructions = match self.role {
            Role::Explore => "Your current directory is the prepared reading checkout. Investigate here without editing files. Return concise findings with paths and line references.",
            Role::Write => "Caelum has already created your worktree and checked out the pinned commit. Your current directory is that worktree. Make and test changes here. Do not create another worktree, switch branches, or edit the lead checkout. Report changed paths, checks and any blockers. Leave integration to the lead.",
        };
        format!(
            "Swarm goal: {goal}\n\nYour assignment: {}\n{}\n\n{instructions}",
            self.title, self.brief
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Planning,
    Verifying {
        base: String,
        remaining: std::collections::BTreeSet<usize>,
    },
    Paused {
        base: String,
        reader: Option<String>,
    },
    Ready {
        base: String,
        reader: Option<String>,
    },
    Stopped {
        base: Option<String>,
    },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub at: u64,
    pub worker: Option<usize>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    #[serde(default, skip_serializing_if = "Mailbox::is_empty")]
    pub mailbox: Mailbox,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notebook: Option<Notebook>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub paused_runners: std::collections::BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub retired_runners: std::collections::BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handoffs: Vec<Handoff>,
    pub id: String,
    pub started: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub goal: String,
    pub setup: Setup,
    pub phase: Phase,
    pub workers: Vec<Worker>,
    pub activity: Vec<Activity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explorer_confirmation: Option<Confirmation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writer_confirmation: Option<Confirmation>,
}

impl Run {
    pub fn display_title(&self) -> &str {
        self.title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(&self.goal)
    }

    pub fn orchestrator_context(&self) -> String {
        let phase = match &self.phase {
            Phase::Planning => "Planning",
            Phase::Verifying { .. } => "Verifying runners",
            Phase::Ready { .. } if self.active() => "Running",
            Phase::Ready { .. } => "Finished",
            Phase::Paused { .. } => "Paused",
            Phase::Stopped { .. } => "Stopped",
            Phase::Failed(_) => "Failed",
        };
        let mut out = format!(
            "You are the lead orchestrator for an active Caelum agent swarm.\nTitle: {}\nGoal: {}\nPhase: {phase}\nWorkers: {} total ({} explorers, {} writers)\n",
            self.display_title(),
            self.goal,
            self.setup.workers,
            self.setup.workers.saturating_sub(self.setup.writers),
            self.setup.writers
        );
        if !self.setup.pool.is_empty() {
            let hosts = self
                .setup
                .pool
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("Runners: {hosts}\n"));
        }
        if let Some(note) = self
            .confirmation_text(Role::Explore)
            .filter(|_| !self.group_needs_report())
        {
            let snippet: String = note.trim().chars().take(4000).collect();
            out.push_str(&format!("\nExplorer findings:\n{snippet}\n"));
        }
        if let Some(note) = self.confirmation_text(Role::Write) {
            let snippet: String = note.trim().chars().take(1200).collect();
            out.push_str(&format!("\nWriter confirmation:\n{snippet}\n"));
        }
        if !self.workers.is_empty() {
            out.push_str("\nWorker status:\n");
            for (slot, w) in self.workers.iter().enumerate() {
                let status = match &w.state {
                    WorkerState::Queued => self.wait_reason(slot).unwrap_or("Queued"),
                    WorkerState::Preparing => "Provisioning",
                    WorkerState::Child { turn, .. } => match turn {
                        Turn::Assigned => "Assigned",
                        Turn::Undelivered => "Undelivered",
                        Turn::Running => "Running",
                        Turn::Complete => w.evidence_blocker().unwrap_or("Complete"),
                        Turn::Failed(_) => "Failed",
                        Turn::Interrupted => "Stopped",
                        Turn::Unconfirmed => "Unconfirmed",
                    },
                    WorkerState::Failed(_) => "Failed",
                    WorkerState::Stopped => "Stopped",
                };
                out.push_str(&format!(
                    "- #{:02} [{}] {} — {}",
                    slot + 1,
                    w.role.label(),
                    w.title,
                    status
                ));
                if !w.report.trim().is_empty() {
                    let snippet: String = w.report.trim().chars().take(320).collect();
                    out.push_str(&format!(" | Report: {snippet}"));
                } else if let WorkerState::Failed(e)
                | WorkerState::Child {
                    turn: Turn::Failed(e),
                    ..
                } = &w.state
                {
                    out.push_str(&format!(" | Error: {e}"));
                }
                out.push('\n');
            }
        }
        if !self.handoffs.is_empty() {
            out.push_str("\nHandoffs:\n");
            for h in self.handoffs.iter().take(16) {
                out.push_str(&format!(
                    "- #{:02} -> #{:02} ({:?}): {}\n",
                    h.from + 1,
                    h.to + 1,
                    h.delivery,
                    h.text
                ));
            }
        }
        out
    }

    pub fn explorers_pending(&self) -> bool {
        self.workers.iter().enumerate().any(|(slot, w)| {
            w.role == Role::Explore
                && (self.mail_state(slot).is_some()
                    || w.recovering()
                    || matches!(
                        w.state,
                        WorkerState::Queued
                            | WorkerState::Preparing
                            | WorkerState::Child {
                                turn: Turn::Assigned | Turn::Running | Turn::Unconfirmed,
                                ..
                            }
                    ))
        })
    }

    pub fn active(&self) -> bool {
        match self.phase {
            Phase::Planning | Phase::Verifying { .. } => true,
            Phase::Ready { .. } | Phase::Paused { .. } => {
                self.mail_pending()
                    || self
                        .workers
                        .iter()
                        .any(|w| !w.state.settled() || w.recovering())
                    || self.group_report_due()
                    || self
                        .handoffs
                        .iter()
                        .any(|h| matches!(h.delivery, Delivery::Pending | Delivery::Sending))
            }
            Phase::Stopped { .. } | Phase::Failed(_) => false,
        }
    }

    pub fn base(&self) -> Option<&str> {
        match &self.phase {
            Phase::Ready { base, .. }
            | Phase::Paused { base, .. }
            | Phase::Stopped { base: Some(base) } => Some(base),
            _ => None,
        }
    }

    pub(crate) fn record(&mut self, worker: Option<usize>, text: impl Into<String>) {
        if self.activity.len() >= 384 {
            self.activity.remove(0);
        }
        self.activity.push(Activity {
            at: super::presentation::now(),
            worker,
            text: text.into(),
        });
    }

    pub(crate) fn restore(&mut self) {
        if !self.valid_mailbox() {
            self.mailbox = Mailbox::default();
            self.phase = Phase::Failed(
                "Saved follow-up mail does not match its worker or assignment.".into(),
            );
            return;
        }
        if matches!(self.phase, Phase::Stopped { .. }) {
            self.stop_scheduling();
            return;
        }
        if let Err(e) = task::validate(&self.workers) {
            self.phase = Phase::Failed(e);
            return;
        }
        if !self.setup.pool.is_empty() && self.setup.validate(&self.goal).is_err() {
            self.phase = Phase::Failed("The saved runner pool is invalid.".into());
            return;
        }
        self.pause_mail();
        for h in &mut self.handoffs {
            h.detach();
            if self.mailbox.get(h.to).is_none()
                && h.followup.is_none()
                && matches!(h.delivery, Delivery::Unconfirmed | Delivery::Delivered)
                && !self
                    .setup
                    .placement(h.to)
                    .is_some_and(|r| self.retired_runners.contains(&r.project))
            {
                if let Some(Worker {
                    state:
                        WorkerState::Child {
                            turn: t @ Turn::Complete,
                            ..
                        },
                    ..
                }) = self.workers.get_mut(h.to)
                {
                    *t = Turn::Unconfirmed;
                }
            }
        }
        if matches!(self.phase, Phase::Planning | Phase::Verifying { .. }) {
            self.phase =
                Phase::Failed("Planning was interrupted. Start a new run to try again.".into());
        }
        if let Phase::Ready { base, reader } = &self.phase {
            if self.notebook.as_ref().is_some_and(|b| b.queued_questions())
                || self
                    .handoffs
                    .iter()
                    .any(|h| h.delivery == Delivery::Pending)
                || self.workers.iter().any(|w| {
                    matches!(w.state, WorkerState::Queued | WorkerState::Preparing)
                        || w.recovery() == Some(&Recovery::Queued)
                })
            {
                self.phase = Phase::Paused {
                    base: base.clone(),
                    reader: reader.clone(),
                };
            }
        }
        for (slot, w) in self.workers.iter_mut().enumerate() {
            if w.recovery() == Some(&Recovery::Checking) {
                w.interrupt_recovery("Evidence request interrupted; its result was not confirmed.");
            }
            if !self.retired_runners.is_empty()
                && self
                    .setup
                    .placement(slot)
                    .is_some_and(|r| self.retired_runners.contains(&r.project))
            {
                continue;
            }
            match &mut w.state {
                WorkerState::Preparing => w.state = WorkerState::Queued,
                WorkerState::Child {
                    turn: t @ (Turn::Running | Turn::Assigned | Turn::Undelivered),
                    ..
                } => *t = Turn::Unconfirmed,
                _ => {}
            }
        }
    }
}

#[derive(Default)]
pub struct State {
    pub run: Option<Arc<Run>>,
    pub review: Review,
}

#[derive(Default)]
pub enum Review {
    #[default]
    Idle,
    Loading(u64),
    Gathering(PoolReview),
    Loaded(Changes),
    Failed(String),
}

#[derive(Default)]
pub struct PoolReview {
    pub(crate) pending: std::collections::BTreeMap<u64, String>,
    pub(crate) completed: std::collections::BTreeMap<String, Result<Changes, String>>,
}

impl Review {
    pub fn loading(&self) -> bool {
        matches!(self, Self::Loading(_) | Self::Gathering(_))
    }
}

#[derive(Debug, Default)]
pub struct Changes {
    pub runners: Vec<RunnerDiff>,
    pub(crate) paths: std::collections::BTreeMap<String, Vec<usize>>,
    pub patch: String,
    pub contributors: Vec<(usize, usize)>,
    pub conflicts: Vec<String>,
    pub truncated: bool,
}

#[derive(Debug)]
pub struct RunnerDiff {
    pub project: String,
    pub name: String,
    pub slots: Vec<usize>,
    pub patch: String,
}

#[derive(Debug, Clone)]
pub enum Operation {
    DeliverQuestions {
        child: SessionKey,
        parent: String,
        attempt: u32,
        revision: u64,
        text: String,
    },
    InspectMail {
        child: SessionKey,
        parent: String,
        role: Role,
        message: String,
    },
    Evidence {
        child: SessionKey,
        parent: String,
        role: Role,
        prompt: String,
    },
    Notebook {
        child: SessionKey,
        parent: String,
        attempt: u32,
        revision: u64,
        text: String,
    },
    GroupReport {
        child: SessionKey,
        parent: String,
        prompt: String,
    },
    Verify {
        project: String,
        run: String,
        base: String,
        setup: Setup,
        index: usize,
    },
    Handoff {
        child: SessionKey,
        parent: String,
        role: Role,
        message: String,
        text: String,
        lookup: bool,
    },
    Reconnect {
        lead: SessionKey,
        child: SessionKey,
        role: Role,
        slot: usize,
        attempt: u32,
    },
    Plan {
        lead: SessionKey,
        id: String,
        goal: String,
        setup: Setup,
        directory: String,
    },
    Create {
        lead: SessionKey,
        id: String,
        slot: usize,
        role: Role,
        model: Model,
        base: String,
        reader: Option<String>,
        directory: String,
    },
    Review {
        project: String,
        base: String,
        writers: Vec<(usize, String, String)>,
    },
    Confirm {
        lead: SessionKey,
        stage: Role,
        prompt: String,
    },
}

#[derive(Debug)]
pub enum Outcome {
    QuestionsSent,
    Mail(MailRead),
    Evidence(String),
    NotebookSent,
    Verified {
        reader: Model,
        writer: Model,
    },
    Handoff(bool),
    Reconnected {
        key: SessionKey,
        turn: Turn,
        report: Option<FinalReport>,
    },
    Plan {
        title: Option<String>,
        base: String,
        reader: Option<ProjectInfo>,
        workers: Vec<Worker>,
    },
    Created {
        fresh: bool,
        project: ProjectInfo,
        key: SessionKey,
        options: Options,
    },
    Changes(Changes),
    Confirmation(Role, String),
}

pub(crate) fn branch(id: &str, slot: Option<usize>) -> String {
    format!(
        "swarm/{id}/{}",
        slot.map_or_else(|| "explore".into(), |n| format!("worker-{:02}", n + 1))
    )
}

//! A swarm belongs to one OpenCode lead. Worker identities include their checkout.
use super::{Options, SessionKey};
use caelum_protocol::ProjectInfo;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod backend;
mod changes;
#[cfg(test)]
mod tests;

pub const MAX_WORKERS: usize = 64;
pub const MAX_GOAL_BYTES: usize = 8192;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub id: Option<String>,
    pub effort: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    pub workers: usize,
    pub writers: usize,
    pub default_model: Model,
    pub explorer_model: Model,
    pub writer_model: Model,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            workers: 4,
            writers: 0,
            default_model: Model::default(),
            explorer_model: Model::default(),
            writer_model: Model::default(),
        }
    }
}

impl Setup {
    pub fn validate(&self, goal: &str) -> Result<(), String> {
        if goal.trim().is_empty() || goal.len() > MAX_GOAL_BYTES {
            return Err("Enter a swarm goal of up to 8 KiB.".into());
        }
        if !(1..=MAX_WORKERS).contains(&self.workers) || self.writers > self.workers {
            return Err(format!(
                "Choose 1–{MAX_WORKERS} workers, with at most one writer per worker."
            ));
        }
        Ok(())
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
    pub id: String,
    pub started: u64,
    pub goal: String,
    pub setup: Setup,
    pub phase: Phase,
    pub workers: Vec<Worker>,
    pub activity: Vec<Activity>,
}

impl Run {
    pub fn active(&self) -> bool {
        matches!(self.phase, Phase::Planning)
            || matches!(
                self.phase,
                Phase::Ready { .. } | Phase::Paused { .. } | Phase::Stopped { .. }
            ) && self.workers.iter().any(|w| !w.state.settled())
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
        if self.phase == Phase::Planning {
            self.phase =
                Phase::Failed("Planning was interrupted. Start a new run to try again.".into());
        }
        if let Phase::Ready { base, reader } = &self.phase {
            if self
                .workers
                .iter()
                .any(|w| matches!(w.state, WorkerState::Queued | WorkerState::Preparing))
            {
                self.phase = Phase::Paused {
                    base: base.clone(),
                    reader: reader.clone(),
                };
            }
        }
        for w in &mut self.workers {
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
    Loaded(Changes),
    Failed(String),
}

#[derive(Debug, Default)]
pub struct Changes {
    pub patch: String,
    pub contributors: Vec<(usize, usize)>,
    pub conflicts: Vec<String>,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub enum Operation {
    Reconnect {
        lead: SessionKey,
        child: SessionKey,
        role: Role,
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
}

#[derive(Debug)]
pub enum Outcome {
    Reconnected {
        key: SessionKey,
        turn: Turn,
        report: String,
    },
    Plan {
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
}

pub(crate) fn branch(id: &str, slot: Option<usize>) -> String {
    format!(
        "swarm/{id}/{}",
        slot.map_or_else(|| "explore".into(), |n| format!("worker-{:02}", n + 1))
    )
}

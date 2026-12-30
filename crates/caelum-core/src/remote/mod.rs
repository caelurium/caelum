//! Machine identities and operations are independent of local project paths and coding providers.
mod boat;
mod chat;
mod checkout;
mod credentials;
mod git;
mod harness;
mod lifetime;
mod models;
pub mod native;
mod runtime;
mod shell;
mod ssh;
mod stats;
mod tools;

pub use chat::Chat;
pub use chat::Continuation;
pub use chat::Message;
pub(crate) use chat::RecentChat;
pub(crate) use checkout::github_slug;
pub(crate) use checkout::valid_root;
pub use checkout::BranchPublication;
pub use checkout::ProviderDefaults;
pub use checkout::PublishedBase;
pub(crate) use checkout::SshSource;
pub use checkout::VmLink;
pub use checkout::{valid_branch, Checkout, Job, Phase, Picker, Plan, Saved, Size, Source, Target};
pub use git::{Changes, GitAction, Review, Revision};
pub use harness::VmProvider;
pub use harness::{Line, Page, Prompt, Run, RunStatus, Speaker, Thread, ToolState, Turn, TurnEnd};
pub use lifetime::Lifetime;
pub use models::ModelCatalogue;
pub use models::ModelLists;
pub(crate) use runtime::Backend;
pub use ssh::SshMachine;
pub use stats::{Activity, Monitor, Process, Sample};
pub use tools::ToolCall;
pub use tools::ToolInspection;
pub use tools::ToolLoad;
pub use tools::ToolOutput;
pub use tools::ToolSource;

use serde::{Deserialize, Serialize};
use std::{fmt, sync::Arc};
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct Credential(Arc<Zeroizing<String>>);

impl Credential {
    pub fn new(key: String) -> Self {
        Self(Arc::new(Zeroizing::new(key)))
    }
}

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Host {
    Boat,
    Ssh,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MachineId {
    pub host: Host,
    pub account: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub key: MachineId,
    pub name: String,
    pub state: String,
    #[serde(default)]
    pub auto_stop_unix: Option<i64>,
}

impl Machine {
    pub fn is_ready(&self) -> bool {
        matches!(self.state.as_str(), "idle" | "ready" | "running")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    pub account: String,
    pub account_label: Option<String>,
    pub machines: Vec<Machine>,
}

trait Machines {
    async fn inventory(&self) -> Result<Inventory, String>;
    async fn create(&self, source: &Source, plan: &Plan) -> Result<Machine, String>;
    async fn power(&self, machine: &MachineId, resume: bool) -> Result<Machine, String>;
    async fn prepare(
        &self,
        target: &Target,
        base: &str,
        branch: Option<&str>,
    ) -> Result<Outcome, String>;
}

#[derive(Clone, Debug)]
pub enum Operation {
    Connect(Option<Credential>),
    Inventory,
    Models,
    Disconnect,
    Discover(String),
    DiscoverHandoff(String),
    MatchCheckout(String, Target, Option<(BranchPublication, String)>),
    Create(Source, Plan),
    Prepare(Target, String, Option<String>),
    Power(MachineId, bool),
    Delete(MachineId),
    Lifetime(MachineId, Lifetime),
    Prompt(Target, Prompt),
    Follow(Target, Run, Option<String>),
    InspectTool(MachineId, ToolSource),
    Interrupt(Target, Run),
    Recover(Target, VmProvider, Option<String>, String),
    Git(Target, GitAction),
    Templates(Target),
    Stats(MachineId),
}

#[derive(Debug)]
pub enum Outcome {
    Inventory(Inventory),
    Models(ModelLists),
    Disconnected,
    Deleted(MachineId),
    Source(Source),
    Machine(Machine),
    Waiting(Machine),
    Prepared {
        machine: Machine,
        branch: String,
        root: String,
    },
    Lifetime(Machine),
    Accepted(Run),
    Rejected(String),
    Page(Page),
    ToolOutput(ToolOutput),
    Interrupted,
    Review(Review),
    Templates(Vec<crate::templates::Template>),
    Stats(Sample),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnRecovery {
    Reconnect,
    ConfirmSubmission,
}

impl State {
    pub fn turn_recovery(&self, id: &str) -> Option<TurnRecovery> {
        let checkout = self.saved.checkouts.get(id)?;
        let feed = self.feeds.get(id);
        match checkout.thread.turn() {
            Turn::Submitting if !matches!(feed, Some(Job::Busy(_))) => {
                Some(TurnRecovery::ConfirmSubmission)
            }
            turn if turn.run().is_some() && matches!(feed, Some(Job::Failed(_))) => {
                Some(TurnRecovery::Reconnect)
            }
            _ => None,
        }
    }

    pub fn following(&self, id: &str) -> bool {
        self.saved.checkouts.get(id).is_some_and(|c| {
            matches!(c.phase, Phase::Ready { .. })
                && c.thread.turn().run().is_some()
                && matches!(self.feeds.get(id), Some(Job::Busy(_) | Job::Wait(_)))
        })
    }
}

#[derive(Debug, Default)]
pub struct State {
    pub inventory: Option<Inventory>,
    pub models: ModelCatalogue,
    pub connection: Connection,
    pub saved: Saved,
    pub picker: Option<Picker>,
    pub jobs: std::collections::HashMap<String, Job>,
    pub feeds: std::collections::HashMap<String, Job>,
    pub interrupts: std::collections::HashMap<String, u64>,
    pub changes: std::collections::HashMap<String, Changes>,
    pub monitor: Monitor,
    pub tool: Option<ToolInspection>,
    pub lifetimes: std::collections::HashMap<String, Job>,
    pub delete_errors: std::collections::HashMap<String, String>,
    pub removed: Vec<String>,
    pub(crate) deleted_during_inventory: Vec<MachineId>,
    pub(crate) native_requests: std::collections::BTreeMap<u64, String>,
    pub(crate) branch_checks: std::collections::HashMap<String, String>,
}

#[derive(Debug, Default)]
pub enum Connection {
    #[default]
    Idle,
    SignedOut,
    Loading(u64),
    Failed(String),
}

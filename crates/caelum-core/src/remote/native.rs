//! Native workspace protocol. Agent/provider processes and project operations live on the VM.
//! The desktop owns editors, its workspace snapshot, and Boat lifecycle credentials.
mod automation;
mod binding;
mod client;
mod commands;
mod profile;
mod runner;
mod ssh;
pub mod terminal;
mod workspace;

pub(crate) use automation::delete_environment as automation_delete_environment;
pub(crate) use automation::diagnostic as automation_diagnostic;
pub(crate) use automation::AutomationSession;
pub(crate) use automation::Output as AutomationOutput;
pub use binding::checkout_id;
pub use binding::lane;
pub use binding::project_key;
pub use binding::runner_project;
pub use binding::Binding;
pub(crate) use binding::{worktree_project, worktree_root};
pub use client::Client;
pub use client::Notice;
pub use client::Status;
pub(crate) use profile::retire;
pub(super) use runner::prepare_runner;
pub use ssh::diagnose;
pub(crate) use ssh::Access;
pub use ssh::{
    add_ssh_worktree, browse_ssh_directory, create_ssh_checkout, inspect_ssh_worktrees,
    monitor_ssh_machine, SshCheckoutRequest, SshCheckoutSource, SshDirectory, SshDirectoryRequest,
    SshStatsRequest, SshWorktree,
};

use super::{
    checkout::{repo_name, valid_root},
    Host, MachineId,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Blocked {
    Removed,
    Account,
    Stopped,
    SshRemoved,
}

impl Blocked {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Removed => "VM checkout removed.",
            Self::Account => "Connect the Boat account that owns this session in Settings.",
            Self::Stopped => "VM stopped. Your draft is saved.",
            Self::SshRemoved => "Saved SSH machine removed.",
        }
    }
}

/// Reopening keeps the saved session's identity. Only a new draft chooses today's VM provider.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SessionIntent {
    #[default]
    Reopen,
    New,
}

/// Stable across SSH reauthorization and VM resume. Never use an IP as workspace identity.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NativeTarget {
    pub machine: MachineId,
    pub repository: String,
    pub checkout_root: String,
}

impl NativeTarget {
    pub fn root(&self) -> Result<String, String> {
        let machine = &self.machine;
        let valid_id = (1..=256).contains(&machine.id.len())
            && machine
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
        if !valid_id || (machine.host == Host::Boat && machine.account.trim().is_empty()) {
            return Err(match machine.host {
                Host::Boat => "A native workspace needs an identified Boat machine.",
                Host::Ssh => "A native workspace needs an identified SSH machine.",
            }
            .into());
        }
        if machine.host == Host::Boat
            && !(self.repository == super::Source::WORKSPACE
                && self.checkout_root == self.repository)
        {
            repo_name(&self.repository)?;
        }
        if !valid_root(&self.checkout_root) {
            return Err("Refresh the VM checkout to verify its directory.".into());
        }
        Ok(self.checkout_root.clone())
    }
}

fn digest(data: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(data) {
        write!(hex, "{byte:02x}").expect("write to string");
    }
    hex
}

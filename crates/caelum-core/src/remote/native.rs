//! Native workspace protocol. Agent/provider processes and project operations live on the VM.
//! The desktop owns editors, its workspace snapshot, and Boat lifecycle credentials.
mod binding;
mod client;
mod commands;
mod profile;
mod runner;
mod ssh;
pub mod terminal;
mod workspace;

pub use binding::checkout_id;
pub use binding::lane;
pub use binding::project_key;
pub use binding::runner_project;
pub use binding::Binding;
pub use client::Client;
pub use client::Notice;
pub use client::Status;
pub(crate) use profile::retire;
pub(super) use runner::prepare_runner;
pub(crate) use ssh::Access;

use super::{
    checkout::{repo_name, valid_root},
    Host, MachineId,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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
        match self.machine.host {
            Host::Boat => {
                if self.machine.account.trim().is_empty()
                    || self.machine.id.is_empty()
                    || self.machine.id.len() > 256
                    || !self
                        .machine
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                {
                    return Err("A native workspace needs an identified Boat machine.".into());
                }
                repo_name(&self.repository)?;
            }
            // A personal checkout is identified by its machine UUID and exact
            // physical directory, which need not look like a GitHub slug.
            Host::Ssh => {
                if self.machine.id.is_empty()
                    || self.machine.id.len() > 256
                    || !self
                        .machine
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                {
                    return Err("A native workspace needs an identified SSH machine.".into());
                }
            }
        }
        if !valid_root(&self.checkout_root) {
            return Err("Refresh the VM checkout to verify its directory.".into());
        }
        Ok(self.checkout_root.clone())
    }
}

fn digest(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

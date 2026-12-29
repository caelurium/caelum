#![forbid(unsafe_code)]

pub mod antigravity;
pub mod application;
pub mod approvals;
pub mod automations;
mod blocking_actor;
pub mod checkpoints;
pub mod codex;
pub mod database;
pub mod desktop;
pub mod diagnostics;
mod executable;
pub mod files;
pub mod git;
pub mod github;
pub mod host_stats;
mod images;
mod json_lines;
pub mod opencode;
pub mod processes;
pub mod project_config;
pub mod projects;
pub mod questions;
pub mod remote;
pub mod runner;
pub mod session_branches;
mod session_title;
pub mod side_questions;
pub mod telemetry;
pub mod templates;
pub mod updates;
pub mod worktrees;

#[cfg(test)]
mod test_support;

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(encoded, "{byte:02x}").expect("writing to a String cannot fail");
    }
    encoded
}

fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex(&Sha256::digest(bytes))
}

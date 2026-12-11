//! PTY-capable shells on the VM checkout that the existing SSH master has already verified.
//!
//! The terminal process is an ordinary local OpenSSH client multiplexed over the master's
//! control socket. It never opens a second authenticated connection, never carries an
//! identity or host-key file of its own, and cannot fall back to an unverified direct
//! connection when the master disappears.
use crate::remote::checkout::valid_root;
use std::{
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

/// A local argv that attaches a PTY to an interactive shell in one exact VM checkout.
///
/// The launch is deliberately only program and arguments: the owning terminal backend
/// supplies the local PTY and keeps the native [`super::Client`] connection alive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Launch {
    program: String,
    args: Vec<String>,
    root: String,
}

impl Launch {
    pub(in crate::remote::native) fn for_access(
        socket: &Path,
        host: &str,
        root: &str,
        live: &AtomicBool,
    ) -> Result<Self, String> {
        if !live.load(Ordering::Acquire) {
            return Err("The VM terminal connection closed. Reopen the terminal.".into());
        }
        if !valid_root(root) {
            return Err("Refresh the VM checkout to verify its directory.".into());
        }
        let socket = socket
            .to_str()
            .ok_or("Invalid SSH control path for the VM terminal.")?;
        let root_arg = crate::remote::boat::checkout_quote(root);
        let remote = format!(
            "cd -P {root_arg} && test \"$PWD\" = {root_arg} && exec \"${{SHELL:-/bin/sh}}\" -l"
        );
        let args = vec![
            "-F".into(),
            "/dev/null".into(),
            "-S".into(),
            socket.into(),
            "-o".into(),
            "ProxyCommand=false".into(),
            "-o".into(),
            "BatchMode=yes".into(),
            "-o".into(),
            "StrictHostKeyChecking=yes".into(),
            "-o".into(),
            "HostKeyAlias=caelum-boat".into(),
            "-o".into(),
            "GlobalKnownHostsFile=/dev/null".into(),
            "-o".into(),
            "UserKnownHostsFile=/dev/null".into(),
            "-o".into(),
            "IdentitiesOnly=yes".into(),
            "-o".into(),
            "IdentityAgent=none".into(),
            "-o".into(),
            "ForwardAgent=no".into(),
            "-o".into(),
            "ConnectTimeout=10".into(),
            "-o".into(),
            "ServerAliveInterval=10".into(),
            "-o".into(),
            "ServerAliveCountMax=2".into(),
            "-tt".into(),
            "--".into(),
            host.into(),
            remote,
        ];
        Ok(Self {
            program: "ssh".into(),
            args,
            root: root.into(),
        })
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    /// The local process to run under a PTY. No local working directory is set: the
    /// checkout path is only used by the remote shell command.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        command
    }
}

#[cfg(test)]
mod tests;

//! A user-owned SSH destination. Authentication stays in the user's SSH agent
//! and configuration; Caelum stores only the address and an optional port.
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshMachine {
    pub name: String,
    pub destination: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

impl SshMachine {
    pub fn display_address(&self) -> String {
        let Some(port) = self.port else {
            return self.destination.clone();
        };
        let host = self.destination.rsplit('@').next().unwrap_or_default();
        if host.contains(':') && !host.starts_with('[') {
            let login = &self.destination[..self.destination.len() - host.len()];
            format!("{login}[{host}]:{port}")
        } else {
            format!("{}:{port}", self.destination)
        }
    }

    /// Validation permits brackets only around an IPv6 literal. OpenSSH takes
    /// the port separately and treats brackets in the hostname as literal text.
    pub(super) fn openssh_destination(&self) -> String {
        self.destination.replace(['[', ']'], "")
    }

    pub fn validate(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Give this SSH machine a name.".into());
        }
        if name.len() > 200 || self.name.chars().any(char::is_control) {
            return Err("The SSH machine name contains unsupported characters.".into());
        }
        validate_destination(&self.destination)?;
        if self.port == Some(0) {
            return Err("The SSH port must be between 1 and 65535.".into());
        }
        Ok(())
    }
}

fn validate_destination(destination: &str) -> Result<(), String> {
    if destination.is_empty() {
        return Err("Enter an SSH host, alias, or IP address.".into());
    }
    if destination.len() > 320
        || destination
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("The SSH destination contains unsupported characters.".into());
    }
    let host = match destination.split_once('@') {
        Some((user, host)) => {
            if host.contains('@') {
                return Err("The SSH destination has more than one user.".into());
            }
            validate_user(user)?;
            host
        }
        None => destination,
    };
    let (host, bracketed) = match host.strip_prefix('[') {
        Some(host) => (
            host.strip_suffix(']')
                .ok_or("The SSH IPv6 address has an unmatched bracket.")?,
            true,
        ),
        None => {
            if host.contains(['[', ']']) {
                return Err("The SSH IPv6 address has an unmatched bracket.".into());
            }
            (host, false)
        }
    };
    if host.is_empty() {
        return Err("Enter an SSH host, alias, or IP address.".into());
    }
    if bracketed {
        return if host.parse::<Ipv6Addr>().is_ok() {
            Ok(())
        } else {
            Err("The bracketed SSH address is not an IPv6 address.".into())
        };
    }
    if host.parse::<Ipv4Addr>().is_ok() || host.parse::<Ipv6Addr>().is_ok() {
        return Ok(());
    }
    if host.contains(':') {
        return Err("The SSH address is not a valid IPv6 address.".into());
    }
    validate_hostname(host)
}

fn validate_user(user: &str) -> Result<(), String> {
    let mut chars = user.chars();
    let first = chars.next().ok_or("The SSH login name is empty.")?;
    if user.len() > 64
        || !(first.is_ascii_alphanumeric() || first == '_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Err("The SSH login name contains unsupported characters.".into());
    }
    Ok(())
}

fn validate_hostname(host: &str) -> Result<(), String> {
    if host.len() > 253 {
        return Err("The SSH host name is too long.".into());
    }
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err("The SSH host name contains unsupported characters.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

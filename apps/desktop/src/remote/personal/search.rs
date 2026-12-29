//! One result per saved SSH host. A unique checkout match can be focused without opening it.
use super::{checkout, checkout_root, machine_checkouts};
use crate::{live::Live, remote::native};
use caelum_core::remote::SshMachine;

/// Display and keyboard order should never depend on saved UUIDs.
pub(crate) fn ssh_machines(l: &Live) -> impl Iterator<Item = (&String, &SshMachine)> {
    let mut machines: Vec<_> = l.app.remote.saved.ssh_machines.iter().collect();
    machines.sort_by_cached_key(|(_, m)| (m.name.to_lowercase(), &m.destination, m.port));
    machines.into_iter()
}

pub(crate) struct Match<'a> {
    pub id: &'a str,
    pub machine: &'a SshMachine,
    pub checkout: Option<&'a str>,
}

pub(crate) fn matching_ssh_machines<'a>(
    l: &'a Live,
    query: &str,
) -> impl Iterator<Item = Match<'a>> {
    ssh_machines(l).filter_map(move |(id, machine)| {
        let mut hit = Match {
            id,
            machine,
            checkout: None,
        };
        if query.is_empty() {
            return Some(hit);
        }
        let host = format!("ssh {} {}", machine.name, machine.display_address()).to_lowercase();
        let terms: Vec<_> = query
            .split_whitespace()
            .filter(|&word| !host.contains(word))
            .collect();
        if terms.is_empty() {
            return Some(hit);
        }
        let mut folders = machine_checkouts(&l.app, id).filter_map(|(key, checkout)| {
            let provider = native::personal_provider(&l.app, key);
            let lane = native::personal_lane(&l.app, key, Some(provider));
            let folder = checkout_root(checkout);
            let branch = checkout::branch(&l.app, checkout, &lane).unwrap_or("");
            let details = format!("{} {folder} {branch}", provider.name()).to_lowercase();
            terms
                .iter()
                .all(|&term| details.contains(term))
                .then_some(key.as_str())
        });
        let first = folders.next()?;
        hit.checkout = folders.next().is_none().then_some(first);
        Some(hit)
    })
}

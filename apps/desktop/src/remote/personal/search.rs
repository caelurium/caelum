//! One result per saved SSH host. A unique checkout match can be focused without opening it.
use crate::live::Live;
use caelum_core::remote::{SshMachine, native::project_key};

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
        let matches = |details: &str| {
            query
                .split_whitespace()
                .all(|word| host.contains(word) || details.contains(word))
        };
        if matches("") {
            return Some(hit);
        }
        let mut folders = l
            .app
            .remote
            .saved
            .checkouts
            .iter()
            .filter_map(|(key, checkout)| {
                if checkout.ssh_machine_id() != Some(id.as_str()) {
                    return None;
                }
                let provider = crate::remote::native::personal_provider(&l.app, key);
                let lane = crate::remote::native::personal_lane(&l.app, key, Some(provider));
                let folder = checkout
                    .root
                    .as_deref()
                    .unwrap_or(&checkout.source.repository);
                let branch = crate::checkouts::branch_label(&l.app, &project_key(&lane))
                    .or_else(|| checkout.branch())
                    .unwrap_or("");
                matches(&format!("{} {folder} {branch}", provider.name()).to_lowercase())
                    .then_some(key.as_str())
            });
        let first = folders.next()?;
        hit.checkout = folders.next().is_none().then_some(first);
        Some(hit)
    })
}

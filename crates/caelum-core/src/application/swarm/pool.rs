use super::{Assignment, Role, Run, Setup, MAX_WORKERS};
use crate::{
    application::{Provider, Scope, SessionKey},
    remote::{native, MachineId},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};

pub const MAX_PROVISION_VMS: usize = 8;

/// Recommended runner VM count for a swarm based on total workers and writers.
/// Targets at most 4 workers and 2 writers per VM, bounded to `1..=MAX_PROVISION_VMS`.
pub fn suggested_vms(workers: usize, writers: usize) -> usize {
    workers
        .div_ceil(4)
        .max(writers.div_ceil(2))
        .clamp(1, MAX_PROVISION_VMS)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRunner {
    pub id: String,
    pub name: String,
    pub status: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runner {
    pub project: String,
    pub machine: MachineId,
    pub name: String,
    pub repository: String,
    pub readers: usize,
    pub writers: usize,
}

impl Runner {
    pub(crate) fn parent(&self, run: &str) -> SessionKey {
        SessionKey {
            scope: Scope {
                project: self.project.clone(),
                provider: Provider::OpenCode,
            },
            id: format!("ses_pool{run}"),
        }
    }
}

impl Setup {
    pub fn check_capacity(&self) -> Result<(), String> {
        if self.pool.is_empty() {
            return Ok(());
        }
        if self.pool.len() > MAX_WORKERS {
            return Err("Too many runners selected.".into());
        }
        let mut machines = HashSet::new();
        let mut projects = HashSet::new();
        for r in &self.pool {
            if !native::checkout_id(&r.project).is_some_and(|id| {
                !id.is_empty() && r.project == native::project_key(&format!("{id}/opencode"))
            }) || !machines.insert(&r.machine)
                || !projects.insert(&r.project)
                || !r.repository.eq_ignore_ascii_case(&self.pool[0].repository)
                || r.machine.account != self.pool[0].machine.account
                || r.readers.max(r.writers) > MAX_WORKERS
                || r.readers + r.writers == 0
            {
                return Err("Select distinct Boat runners for the same repository and account, with capacity on each.".into());
            }
        }
        let readers = self
            .workers
            .saturating_sub(self.writers)
            .saturating_sub(self.pool.iter().map(|r| r.readers).sum());
        let writers = self
            .writers
            .saturating_sub(self.pool.iter().map(|r| r.writers).sum());
        if readers + writers > 0 {
            return Err(format!(
                "Pool needs {readers} more explorer slots and {writers} more writer slots."
            ));
        }
        Ok(())
    }

    /// Distributes explorer and writer slots evenly across the selected runner pool.
    pub fn balance_pool(&mut self) {
        let count = self.pool.len();
        if count == 0 {
            return;
        }
        let writers = self.writers.min(self.workers);
        let explorers = self.workers.saturating_sub(writers);
        for (idx, runner) in self.pool.iter_mut().enumerate() {
            runner.readers = explorers / count + usize::from(idx < explorers % count);
            runner.writers = writers / count + usize::from(idx < writers % count);
        }
    }
    pub fn placement(&self, slot: usize) -> Option<&Runner> {
        if slot >= self.workers {
            return None;
        }
        let readers = self.workers.checked_sub(self.writers)?;
        let (role, mut left) = if slot < readers {
            (Role::Explore, slot)
        } else {
            (Role::Write, slot - readers)
        };
        for level in 0..MAX_WORKERS {
            for r in &self.pool {
                if level
                    < match role {
                        Role::Explore => r.readers,
                        Role::Write => r.writers,
                    }
                {
                    if left == 0 {
                        return Some(r);
                    }
                    left -= 1;
                }
            }
        }
        None
    }
}

impl Run {
    pub(crate) fn assignment(&self, slot: usize) -> Assignment {
        self.assignment_for(slot, self.workers[slot].attempt())
    }

    pub(crate) fn assignment_for(&self, slot: usize, attempt: u32) -> Assignment {
        let w = &self.workers[slot];
        let mut assignment = Assignment {
            text: w.prompt(&self.goal),
            ..Default::default()
        };
        let prompt = &mut assignment.text;
        self.task_prompt(
            slot,
            attempt,
            prompt,
            &mut assignment.contents.prerequisites,
        );
        if w.role == Role::Explore {
            if let Some(book) = &self.notebook {
                assignment.contents.addressed_notes =
                    book.assignment(&self.workers, slot, attempt, prompt);
            }
        }
        if w.role == Role::Write {
            if let Some(confirmed) = self
                .confirmation_text(Role::Explore)
                .filter(|_| !self.group_needs_report())
            {
                let snippet: String = confirmed.trim().chars().take(4_000).collect();
                prompt.push_str(if self.notebook.is_some() {
                    "\n\nExplorer group report:\n"
                } else {
                    "\n\nOrchestrator-confirmed explorer findings & guidance:\n"
                });
                prompt.push_str(&snippet);
            }
            for (n, h) in self
                .handoffs
                .iter()
                .enumerate()
                .filter(|(_, h)| h.to == slot)
            {
                if assignment.contents.handoffs.is_empty() {
                    prompt.push_str("\n\nDirect handoffs addressed to you:");
                }
                assignment.contents.handoffs.push(n);
                prompt.push_str(&format!("\n- From #{:02}: {}", h.from + 1, h.text));
            }
        }
        if w.role == Role::Write && w.task.is_none() {
            let mut findings = String::new();
            const MAX_FINDINGS_BYTES: usize = 12_000;
            for (n, peer) in self.workers.iter().enumerate() {
                if peer.role != Role::Explore || peer.report.trim().is_empty() {
                    continue;
                }
                let excerpt: String = peer.report.trim().chars().take(1_200).collect();
                let entry = format!("\n\n### Explorer #{:02} — {}\n{excerpt}", n + 1, peer.title);
                if findings.len() + entry.len() > MAX_FINDINGS_BYTES {
                    break;
                }
                findings.push_str(&entry);
            }
            if !findings.is_empty() {
                prompt.push_str(
                    "\n\nCompleted explorer findings (use these verified findings to guide your implementation instead of duplicating exploration):",
                );
                prompt.push_str(&findings);
            }
        }
        if !self.setup.pool.is_empty() && self.workers.len() > 1 {
            if self.notebook.is_some() && w.role == Role::Explore {
                if self.setup.writers == 0 {
                    return assignment;
                }
                prompt.push_str("\n\nFor a writer, put at most one HANDOFF #N: path:line — finding per recipient at the start of your final report. Writers:");
            } else if w.role == Role::Explore && w.task.is_none() {
                prompt.push_str("\n\nExplorers run before writers; Caelum passes your final report to the writers before they start editing. Include concrete file/line references and root causes. For findings targeted at a specific teammate, put a line at the start of your final report: HANDOFF #N: finding with file/line and evidence. Other assignments:");
            } else {
                prompt.push_str("\n\nIf another worker needs one of your findings, put a line at the start of your final report in this format: HANDOFF #N: finding with file/line and relevant evidence. Use a listed worker number. Caelum delivers at most one finding per recipient from you in this run. Report blockers and scope changes to the orchestrator. Other assignments:");
            }
            for (n, peer) in self.workers.iter().enumerate().filter(|(n, _)| *n != slot) {
                if self.notebook.is_some() && w.role == Role::Explore && peer.role == Role::Explore
                {
                    continue;
                }
                prompt.push_str(&format!(
                    "\n#{} ({}): {}",
                    n + 1,
                    peer.role.label(),
                    peer.title
                ));
            }
        }
        assignment
    }
    pub(crate) fn owner(&self, slot: usize, lead: &SessionKey) -> Option<SessionKey> {
        if self.setup.pool.is_empty() {
            Some(lead.clone())
        } else {
            self.setup.placement(slot).map(|r| r.parent(&self.id))
        }
    }
}

pub(super) fn verify(
    rt: &crate::application::ProviderRuntime,
    project: &str,
    run: &str,
    base: &str,
    setup: &Setup,
    index: usize,
) -> Result<super::Outcome, String> {
    let vm = rt
        .vm
        .as_deref()
        .filter(|vm| vm.runner && vm.root == project)
        .ok_or("Pool verification requires the selected VM.")?;
    let r = setup
        .pool
        .get(index)
        .ok_or("Runner is no longer selected.")?;
    let git = |args: &[&str]| super::changes::read(Some(vm), project, args);
    let origin = git(&["remote", "get-url", "origin"])?;
    if !crate::remote::github_slug(&origin).is_some_and(|s| s.eq_ignore_ascii_case(&r.repository)) {
        return Err("origin does not match the project repository.".into());
    }
    let refs = git(&["ls-remote", "origin", "HEAD", "refs/heads/*", "refs/tags/*"])?;
    let refs: std::collections::BTreeMap<_, _> = refs
        .lines()
        .filter_map(|l| l.split_once('\t').map(|(sha, r)| (r, sha)))
        .collect();
    let mut published = false;
    if let Some((ref_name, _)) = refs.iter().find(|(_, &sha)| sha == base) {
        if git(&["cat-file", "-e", base]).is_err() {
            let _ = git(&[
                "fetch",
                "--no-tags",
                "--no-write-fetch-head",
                "--refmap=",
                "origin",
                ref_name,
            ]);
        }
        published = git(&["cat-file", "-e", base]).is_ok();
    }
    if !published {
        if git(&["cat-file", "-e", base]).is_err() {
            let _ = git(&[
                "fetch",
                "--no-tags",
                "--no-write-fetch-head",
                "origin",
                base,
            ]);
        }
        let mut candidates = vec!["HEAD".to_owned()];
        if let Ok(tracking) = git(&[
            "for-each-ref",
            "--contains",
            base,
            "--format=%(refname:strip=3)",
            "refs/remotes/origin",
        ]) {
            candidates.extend(
                tracking
                    .lines()
                    .filter(|r| *r != "HEAD")
                    .map(|r| format!("refs/heads/{r}")),
            );
        }
        for ref_name in refs.keys() {
            if ref_name.starts_with("refs/heads/") && !candidates.iter().any(|c| c == ref_name) {
                candidates.push((*ref_name).to_owned());
            }
        }
        published = candidates.iter().any(|r| {
            let Some(&tip) = refs.get(r.as_str()) else {
                return false;
            };
            if !matches!(tip.len(), 40 | 64) || !tip.bytes().all(|b| b.is_ascii_hexdigit()) {
                return false;
            }
            if git(&["cat-file", "-e", tip]).is_err()
                && git(&[
                    "fetch",
                    "--no-tags",
                    "--no-write-fetch-head",
                    "--refmap=",
                    "origin",
                    r,
                ])
                .is_err()
            {
                return false;
            }
            git(&["merge-base", "--is-ancestor", base, tip]).is_ok()
        });
    }
    if !published {
        return Err(
            "The orchestrator’s current commit is not on origin. Push your branch before launching."
                .into(),
        );
    }
    let head = git(&["rev-parse", "--verify", "HEAD^{commit}"])?;
    if head != base {
        if !git(&["status", "--porcelain"])?.trim().is_empty() {
            return Err(
                "has uncommitted changes and cannot switch to the orchestrator’s pinned commit."
                    .into(),
            );
        }
        git(&["checkout", "--detach", base])?;
        let synced = git(&["rev-parse", "--verify", "HEAD^{commit}"])?;
        if synced != base {
            return Err("is not at the orchestrator’s pinned commit.".into());
        }
    }
    let mut parent = r.parent(run);
    parent.scope.project = project.into();
    let oc = &rt.opencode;
    let events = oc.subscribe();
    oc.ensure_pool_parent(&parent).map_err(|e| e.to_string())?;
    let models = || {
        let choices = oc.choices(project).map_err(|e| e.to_string())?;
        let (mut reader, mut writer) =
            oc.swarm_models(&parent, setup).map_err(|e| e.to_string())?;
        for (role, model) in [(Role::Explore, &mut reader), (Role::Write, &mut writer)] {
            if !(0..setup.workers).any(|slot| {
                setup.placement(slot) == Some(r)
                    && (slot < setup.workers - setup.writers) == (role == Role::Explore)
            }) {
                continue;
            }
            if model.id.is_none() {
                model.id.clone_from(&choices.default_model);
            }
            if !choices.models.iter().any(|m| {
                Some(&m.id) == model.id.as_ref()
                    && model
                        .effort
                        .as_deref()
                        .is_none_or(|e| e == "default" || m.efforts.iter().any(|v| v.id == e))
            }) {
                return Err(format!(
                    "{} does not offer the selected {} model/effort ({} / {}).",
                    r.name,
                    role.label(),
                    model.id.as_deref().unwrap_or("no default"),
                    model.effort.as_deref().unwrap_or("default")
                ));
            }
        }
        Ok(super::Outcome::Verified { reader, writer })
    };
    // A newly opened OpenCode location warms its model and agent catalogues asynchronously.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        match models() {
            Ok(out) => return Ok(out),
            Err(e) if std::time::Instant::now() >= deadline => return Err(e),
            Err(_) => {}
        }
        loop {
            match events.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            {
                Ok(e)
                    if e.project_path == project
                        && matches!(
                            e.event_type.as_str(),
                            "model.updated" | "agent.updated" | "provider.updated"
                        ) =>
                {
                    break
                }
                Ok(_) if std::time::Instant::now() < deadline => continue,
                _ => return models(),
            }
        }
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handoff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) followup: Option<(super::MailState, Arc<str>)>,
    pub from: usize,
    pub to: usize,
    pub text: Arc<str>,
    pub delivery: Delivery,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) posted: Option<Post>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) in_assignment: Option<u32>,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Post {
    pub at: u64,
    pub attempt: u32,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delivery {
    Pending,
    Sending,
    Unconfirmed,
    Delivered,
    NotDelivered,
}

impl Handoff {
    pub(crate) fn new(
        from: usize,
        attempt: u32,
        to: usize,
        text: Arc<str>,
        delivery: Delivery,
    ) -> Self {
        Self {
            followup: None,
            from,
            to,
            text,
            delivery,
            posted: Some(Post {
                at: crate::application::presentation::now(),
                attempt,
            }),
            in_assignment: None,
        }
    }
    pub(super) fn stop(&mut self) {
        if self.delivery == Delivery::Pending {
            self.delivery = Delivery::NotDelivered;
        } else {
            self.detach();
        }
    }

    pub(crate) fn detach(&mut self) {
        if self.delivery == Delivery::Sending {
            self.delivery = Delivery::Unconfirmed;
        }
    }
    pub(crate) fn message(&self, run: &str) -> String {
        format!("msg_swarm{run}h{}w{}", self.from, self.to)
    }
}

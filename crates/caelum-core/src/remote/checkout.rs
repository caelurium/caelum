use super::{Machine, MachineId};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Instant};

/// Boat uses a published GitHub repository or a VM-only workspace. Personal SSH
/// checkouts keep their physical path or an explicitly supplied clone URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub project: String,
    pub account: String,
    pub repository: String,
    pub base: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish: Option<BranchPublication>,
    /// The published tip captured from the selected worktree before provisioning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_tip: Option<String>,
    pub environment: Option<String>,
}

/// A new VM needs a cloneable ref before Boat allocates it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BranchPublication {
    Named(String),
    OnMain,
    Detached,
}

impl BranchPublication {
    pub(crate) fn destination(&self, token: &str) -> String {
        match self {
            Self::Named(name) => name.clone(),
            Self::OnMain | Self::Detached => format!("caelum/{token}"),
        }
    }

    pub(crate) fn local_branch(&self) -> Option<&str> {
        match self {
            Self::Named(name) => Some(name),
            Self::OnMain => Some("main"),
            Self::Detached => None,
        }
    }
}

impl Source {
    // An absolute path cannot collide with a GitHub owner/repository. Keep it
    // in the persisted repository field so targets retain the same identity.
    pub(crate) const WORKSPACE: &str = "/home/user/workspace";

    pub fn empty_workspace(account: String) -> Self {
        Self {
            project: super::native::project_key(&uuid::Uuid::new_v4().to_string()),
            account,
            repository: Self::WORKSPACE.into(),
            base: "main".into(),
            publish: None,
            published_tip: None,
            environment: None,
        }
    }

    pub fn is_workspace(&self) -> bool {
        self.repository == Self::WORKSPACE && self.project.starts_with("boat://checkout/")
    }

    /// Older persisted plans may name a separate working branch.
    pub(crate) fn valid_plan_branch(&self, branch: &str) -> bool {
        if self.is_workspace() {
            return branch == "main"
                && self.base == branch
                && self.publish.is_none()
                && self.published_tip.is_none()
                && self.environment.is_none();
        }
        valid_branch(&self.base)
            && valid_branch(branch)
            && self
                .published_tip
                .as_deref()
                .map_or(self.base != branch, valid_tip)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Size {
    Small,
    #[default]
    Standard,
    Large,
    Xlarge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub token: String,
    pub branch: String,
    pub size: Size,
    #[serde(default, rename = "minutes")]
    pub lifetime: super::Lifetime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Create(Plan),
    Prepare {
        machine: Machine,
        new_branch: Option<String>,
    },
    Ready {
        machine: Machine,
        branch: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkout {
    pub source: Source,
    pub phase: Phase,
    /// Opt-in at creation. A legacy managed OpenCode chat is not a runner.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opencode_runner: bool,
    #[serde(default)]
    pub lifetime: super::Lifetime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defaults: Option<ProviderDefaults>,
    /// Canonical Git worktree on this VM. Older snapshots resolve it on refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    #[serde(default)]
    pub thread: super::Thread,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_threads: Vec<super::Thread>,
    #[serde(default)]
    pub pinned_stats: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderDefaults {
    pub(crate) provider: crate::application::Provider,
    pub(crate) options: BTreeMap<String, crate::application::Options>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) focus_models: BTreeMap<String, String>,
    pub(crate) favorites: BTreeMap<String, Vec<String>>,
}

impl Checkout {
    /// A personal checkout never belongs to Boat, even if an incomplete saved
    /// record retains only its checkout ID or its project URI.
    pub fn is_personal(&self, id: &str) -> bool {
        self.ssh_machine_id().is_some()
            || id.starts_with("ssh-")
            || self.source.project.starts_with("ssh://checkout/")
    }

    /// The saved endpoint ID when this checkout has an SSH machine.
    pub fn ssh_machine_id(&self) -> Option<&str> {
        let machine = self.machine()?;
        (machine.key.host == super::Host::Ssh).then_some(machine.key.id.as_str())
    }

    /// The human folder name of a personal checkout's exact physical root.
    pub fn personal_folder(&self) -> Option<&str> {
        self.ssh_machine_id()?;
        self.root.as_deref()?.rsplit('/').next()
    }

    pub fn has_conversation_editor(&self, id: &str) -> bool {
        !self.is_personal(id)
            && !self.shows_runner_setup()
            && match &self.phase {
                Phase::Ready { .. } => true,
                Phase::Prepare {
                    machine,
                    new_branch: None,
                } => matches!(machine.state.as_str(), "archived" | "stopped"),
                _ => false,
            }
    }

    pub fn shows_runner_setup(&self) -> bool {
        self.opencode_runner
            && self.thread.provider == super::VmProvider::OpenCode
            && self.thread.is_placeholder()
    }

    pub fn native_target(&self) -> Option<super::native::NativeTarget> {
        let target = super::native::NativeTarget {
            machine: self.machine()?.key.clone(),
            repository: self.source.repository.clone(),
            checkout_root: self.root.clone()?,
        };
        target.root().ok()?;
        Some(target)
    }

    pub(crate) fn open_thread(&mut self, mut thread: super::Thread) {
        thread.record_activity();
        let prior = std::mem::replace(&mut self.thread, thread);
        if !prior.is_placeholder() {
            self.other_threads.push(prior);
        }
    }

    pub(crate) fn threads(&self) -> impl Iterator<Item = &super::Thread> {
        std::iter::once(&self.thread).chain(&self.other_threads)
    }

    pub fn machine(&self) -> Option<&Machine> {
        match &self.phase {
            Phase::Create(_) => None,
            Phase::Prepare { machine, .. } | Phase::Ready { machine, .. } => Some(machine),
        }
    }
    pub fn title(&self) -> &str {
        self.machine().map_or("VM setup", |m| &m.name)
    }
    pub fn branch(&self) -> Option<&str> {
        match &self.phase {
            Phase::Create(p) => Some(&p.branch),
            Phase::Prepare { new_branch, .. } => new_branch.as_deref(),
            // A personal checkout learns its branch from the verified SSH session.
            Phase::Ready { branch, .. } => (!branch.is_empty()).then_some(branch.as_str()),
        }
    }
    pub fn target(&self) -> Option<Target> {
        Some(Target {
            opencode_runner: self.opencode_runner,
            machine: self.machine()?.key.clone(),
            repository: self.source.repository.clone(),
            root: self.root.clone(),
            required_base: self
                .thread
                .continuation()
                .filter(|_| self.thread.conversation().is_none())
                .and_then(|c| c.base.clone())
                .or_else(|| match &self.phase {
                    Phase::Prepare {
                        new_branch: Some(branch),
                        ..
                    } if branch == &self.source.base => Some(PublishedBase {
                        branch: branch.clone(),
                        tip: self.source.published_tip.clone()?,
                    }),
                    _ => None,
                }),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub opencode_runner: bool,
    pub machine: MachineId,
    pub repository: String,
    pub root: Option<String>,
    pub required_base: Option<PublishedBase>,
}

pub(crate) fn valid_root(path: &str) -> bool {
    path.len() <= 4096
        && !path.chars().any(char::is_control)
        && path
            .strip_prefix('/')
            .is_some_and(|p| p.split('/').all(|part| !matches!(part, "" | "." | "..")))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedBase {
    pub branch: String,
    pub tip: String,
}

impl PublishedBase {
    pub(super) fn valid(&self) -> bool {
        valid_branch(&self.branch) && valid_tip(&self.tip)
    }
}

pub(super) fn valid_tip(tip: &str) -> bool {
    matches!(tip.len(), 40 | 64) && tip.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct VmLink {
    pub checkout: String,
    pub thread: String,
}

impl VmLink {
    pub fn resolve<'a>(&self, saved: &'a Saved) -> Option<(&'a Checkout, &'a super::Thread)> {
        let c = saved.checkouts.get(&self.checkout)?;
        let t = c
            .threads()
            .find(|t| t.editor_key(&self.checkout) == self.thread)?;
        Some((c, t))
    }
}

/// Linked worktrees share the return path without replacing the checkout
/// opened when the user next picks this machine from the laptop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SshSource {
    pub project: String,
    pub primary: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub(crate) imported_profiles: std::collections::BTreeSet<String>,
    /// Stable opaque machine IDs, independent of their editable destination.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ssh_machines: BTreeMap<String, super::SshMachine>,
    /// Last explicitly selected provider for a personal checkout. This is
    /// separate from `opencode_runner`, which only records lane eligibility.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ssh_providers: BTreeMap<String, super::VmProvider>,
    /// Personal checkout ID → exact local worktree selected for this host.
    /// This is a navigation link, never the checkout's command owner.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) ssh_sources: BTreeMap<String, SshSource>,
    pub checkouts: BTreeMap<String, Checkout>,
    pub selected: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub expanded: BTreeMap<String, bool>,
}

impl Saved {
    /// A machine ID is a navigation key, never a local path or a provider lane.
    pub(crate) fn ssh_group(&self, project: &str) -> Option<&str> {
        let checkout = self.checkouts.get(super::native::checkout_id(project)?)?;
        let machine = checkout.ssh_machine_id()?;
        self.ssh_machines.contains_key(machine).then_some(machine)
    }

    pub(crate) fn ssh_checkout_at(&self, machine: &str, root: &str) -> Option<&str> {
        let root = root.trim_end_matches('/');
        self.checkouts.iter().find_map(|(id, checkout)| {
            (checkout.ssh_machine_id() == Some(machine)
                && checkout
                    .root
                    .as_deref()
                    .unwrap_or(&checkout.source.repository)
                    == root)
                .then_some(id.as_str())
        })
    }

    /// Linked worktrees share a navigation link, but can't be recreated by cloning.
    pub fn ssh_checkout_source(&self, id: &str) -> Option<super::native::SshCheckoutSource> {
        use super::native::SshCheckoutSource;

        let checkout = self.checkouts.get(id)?;
        checkout.ssh_machine_id()?;
        let project = self.ssh_sources.get(id);
        if project.is_some_and(|s| !s.primary) {
            return None;
        }
        let repository = &checkout.source.repository;
        Some(if !repository.starts_with('/') {
            SshCheckoutSource::Repository(repository.clone())
        } else if let Some(source) = project {
            SshCheckoutSource::Project(source.project.clone())
        } else {
            SshCheckoutSource::Workspace
        })
    }
}

#[derive(Debug)]
pub enum Job {
    Busy(u64),
    Deleting(u64),
    Wait(Instant),
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum Picker {
    Loading { request: u64, project: String },
    Ready(Source),
    Failed { project: String, error: String },
}

pub fn valid_branch(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 200
        && value != "HEAD"
        && !value.starts_with('-')
        && !value.contains("..")
        && !value.ends_with('.')
        && value
            .split('/')
            .all(|p| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock"))
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-_.".contains(&b))
}

pub(super) fn repo_name(slug: &str) -> Result<&str, String> {
    let (owner, repo) = slug
        .split_once('/')
        .ok_or("Expected a GitHub owner/repository")?;
    for part in [owner, repo] {
        if part.is_empty()
            || part.starts_with('.')
            || !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err("Invalid GitHub repository name".into());
        }
    }
    Ok(repo)
}

pub(crate) fn github_slug(url: &str) -> Option<String> {
    let path = if let Some(path) = url.trim().strip_prefix("git@github.com:") {
        path.to_owned()
    } else {
        let url = reqwest::Url::parse(url.trim()).ok()?;
        if url.host_str()? != "github.com" || !matches!(url.scheme(), "ssh" | "https") {
            return None;
        }
        url.path().trim_start_matches('/').to_owned()
    };
    let path = path.trim_end_matches('/');
    let slug = path.strip_suffix(".git").unwrap_or(path);
    repo_name(slug).ok()?;
    Some(slug.to_owned())
}

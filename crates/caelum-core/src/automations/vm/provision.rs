//! Preflight, provisioning and guaranteed deletion of one automation VM.

use super::super::super::remote::{
    native::{AutomationSession, NativeTarget},
    valid_branch, Backend, Host, Lifetime, Machine, Operation, Outcome, Plan, PublishedBase, Size,
    Source, Target,
};
use crate::git::GitClient;
use std::{
    path::Path,
    time::{Duration, Instant},
};

const PREPARE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const PREPARE_INTERVAL: Duration = Duration::from_secs(2);

pub(super) struct Checkout {
    pub source: Source,
    pub plan: Plan,
    pub base: PublishedBase,
    pub pin: String,
    pull_request: Option<u64>,
    expected_name: String,
}

impl Checkout {
    pub(super) fn new(
        project: &Path,
        base_oid: Option<&str>,
        event_repository: Option<&str>,
        pull_request: Option<u64>,
    ) -> Result<Self, String> {
        let project_string = project
            .to_str()
            .ok_or("Automation projects must use a UTF-8 path.")?
            .to_owned();
        let git = GitClient::new();
        let repository = git.github_origin(&project_string)?;
        if let Some(event_repository) = event_repository {
            if !repository.eq_ignore_ascii_case(event_repository) {
                return Err(format!(
                    "The project origin {repository} does not match the event repository {event_repository}; refusing to provision a VM."
                ));
            }
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| format!("Start Git preflight: {error}"))?;
        let base = runtime
            .block_on(git.handoff_base(&project_string))
            .map_err(|error| format!("The automation VM needs a published base branch: {error}"))?;
        if !valid_branch(&base.branch) || !valid_base(&base) {
            return Err("The published base branch is not safe for a VM checkout.".into());
        }
        let pin = match base_oid {
            Some(oid) => {
                if !valid_oid(oid) {
                    return Err("The automation base commit is invalid.".into());
                }
                // GitHub event triggers pin a PR head that is not on the
                // published base branch. The VM fetches and verifies the exact
                // commit before any provider can start.
                oid.to_owned()
            }
            None => base.tip.clone(),
        };
        let token = uuid::Uuid::new_v4().to_string();
        let name = repository
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .ok_or("The GitHub repository name is invalid.")?;
        let expected_name = format!(
            "{}-{}",
            &name[..name.len().min(32)],
            &token.replace('-', "")[..8]
        );
        Ok(Self {
            source: Source {
                project: project_string,
                account: String::new(),
                repository,
                base: base.branch.clone(),
                publish: None,
                published_tip: Some(base.tip.clone()),
                environment: None,
            },
            plan: Plan {
                token,
                branch: base.branch.clone(),
                size: Size::Small,
                lifetime: Lifetime::TwoHours,
            },
            base,
            pin,
            pull_request,
            expected_name,
        })
    }
}

pub(super) struct Vm {
    backend: Backend,
    account: String,
    expected_name: String,
    machine: Option<Machine>,
    session: Option<AutomationSession>,
    environment: Option<String>,
    cleaned: bool,
    _storage: tempfile::TempDir,
}

impl Vm {
    pub(super) fn create(checkout: &mut Checkout) -> Result<Self, String> {
        let storage = tempfile::Builder::new()
            .prefix("caelum-automation-vm-")
            .tempdir()
            .map_err(|error| format!("Create automation VM state: {error}"))?;
        let backend = Backend::default();
        let inventory = match backend.execute(&Operation::Inventory)? {
            Outcome::Inventory(inventory) => inventory,
            _ => return Err("Boat did not return the connected account.".into()),
        };
        if inventory.account.trim().is_empty() {
            return Err("Boat did not return an identified account.".into());
        }
        checkout.source.account = inventory.account.clone();
        let account = inventory.account;
        let expected_name = checkout.expected_name.clone();
        let environment = checkout
            .source
            .environment
            .is_none()
            .then(|| format!("caelum-{}", checkout.plan.token));
        let machine = match backend.execute(&Operation::Create(
            checkout.source.clone(),
            checkout.plan.clone(),
        )) {
            Ok(Outcome::Machine(machine)) => {
                match owned_machine(&account, &expected_name, &machine) {
                    Ok(()) => machine,
                    Err(error) => {
                        if machine.key.account == account && machine.name == expected_name {
                            let _ = backend.execute(&Operation::Delete(machine.key));
                        } else {
                            recover(&backend, &account, &expected_name);
                        }
                        if let Some(environment) = &environment {
                            let _ =
                                crate::remote::native::automation_delete_environment(environment);
                        }
                        return Err(error);
                    }
                }
            }
            Ok(_) => {
                if let Some(environment) = &environment {
                    let _ = crate::remote::native::automation_delete_environment(environment);
                }
                return Err("Boat returned an unexpected VM create response.".into());
            }
            Err(error) => {
                recover(&backend, &account, &expected_name);
                if let Some(environment) = &environment {
                    let _ = crate::remote::native::automation_delete_environment(environment);
                }
                return Err(format!("Could not create the automation VM: {error}"));
            }
        };
        Ok(Self {
            backend,
            account,
            expected_name,
            machine: Some(machine),
            session: None,
            environment,
            cleaned: false,
            _storage: storage,
        })
    }

    pub(super) fn prepare(&mut self, checkout: &Checkout) -> Result<(Machine, String), String> {
        let machine = self
            .machine
            .clone()
            .ok_or("The automation VM is not owned by this run.")?;
        owned_machine(&self.account, &self.expected_name, &machine)?;
        let target = Target {
            opencode_runner: false,
            machine: machine.key.clone(),
            repository: checkout.source.repository.clone(),
            root: None,
            required_base: Some(checkout.base.clone()),
        };
        let deadline = Instant::now() + PREPARE_TIMEOUT;
        loop {
            if Instant::now() >= deadline {
                return Err(
                    "The automation VM did not finish checking out the repository in time.".into(),
                );
            }
            match self.backend.execute(&Operation::Prepare(
                target.clone(),
                checkout.base.branch.clone(),
                None,
            ))? {
                Outcome::Waiting(machine) => {
                    owned_machine(&self.account, &self.expected_name, &machine)?;
                    self.machine = Some(machine);
                }
                Outcome::Prepared { machine, root, .. } => {
                    owned_machine(&self.account, &self.expected_name, &machine)?;
                    self.machine = Some(machine.clone());
                    return Ok((machine, root));
                }
                Outcome::Machine(machine) => {
                    owned_machine(&self.account, &self.expected_name, &machine)?;
                    return Err(format!(
                        "The automation VM stopped before setup completed ({})",
                        machine.state
                    ));
                }
                _ => return Err("Boat returned an unexpected VM prepare response.".into()),
            }
            std::thread::sleep(PREPARE_INTERVAL);
        }
    }

    pub(super) fn open(
        &mut self,
        checkout: &Checkout,
        machine: &Machine,
        root: &str,
        transcript: &Path,
    ) -> Result<(), String> {
        let owned = self
            .machine
            .as_ref()
            .ok_or("The automation VM is not owned by this run.")?;
        if owned.key != machine.key || owned.name != machine.name {
            return Err("Boat returned a different machine for this automation run.".into());
        }
        owned_machine(&self.account, &self.expected_name, machine)?;
        let target = NativeTarget {
            machine: machine.key.clone(),
            repository: checkout.source.repository.clone(),
            checkout_root: root.to_owned(),
        };
        target.root()?;
        let session = AutomationSession::open(&target, self._storage.path(), Some(transcript))?;
        pin(
            &session,
            root,
            &checkout.pin,
            &checkout.base.branch,
            checkout.pull_request,
        )?;
        self.session = Some(session);
        Ok(())
    }

    pub(super) fn session(&self) -> Result<&AutomationSession, String> {
        self.session
            .as_ref()
            .ok_or_else(|| "The automation VM SSH connection is unavailable.".into())
    }

    pub(super) fn cleanup(&mut self) -> Result<(), String> {
        if self.cleaned {
            return Ok(());
        }
        self.cleaned = true;
        self.session.take();
        let mut errors = Vec::new();
        if let Some(machine) = self.machine.take() {
            match owned_machine(&self.account, &self.expected_name, &machine) {
                Ok(()) => match self.backend.execute(&Operation::Delete(machine.key)) {
                    Ok(Outcome::Deleted(_)) => {}
                    Ok(_) => {
                        errors.push("Boat did not confirm the automation VM deletion".to_owned())
                    }
                    Err(error) => {
                        errors.push(format!("Boat could not delete the automation VM: {error}"))
                    }
                },
                Err(error) => errors.push(error),
            }
        }
        if let Some(environment) = self.environment.take() {
            if let Err(error) = crate::remote::native::automation_delete_environment(&environment) {
                errors.push(format!(
                    "Boat could not delete the automation VM environment: {error}"
                ));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}

fn owned_machine(account: &str, name: &str, machine: &Machine) -> Result<(), String> {
    if machine.key.host != Host::Boat
        || machine.key.account != account
        || machine.name != name
        || machine.key.id.is_empty()
        || machine.key.id.len() > 256
        || !machine
            .key
            .id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("Boat returned a VM that this automation run does not own.".into());
    }
    Ok(())
}

fn pin(
    session: &AutomationSession,
    root: &str,
    oid: &str,
    branch: &str,
    pull_request: Option<u64>,
) -> Result<(), String> {
    let script = pin_script(root, oid, branch, pull_request);
    let output = session.exec(&script, Duration::from_secs(120), 8 * 1024)?;
    if output.code != 0 {
        return Err(format!(
            "The automation VM could not pin the checkout to {oid}. The reported pull request or commit is no longer available; Caelum does not publish automation refs or transfer local objects."
        ));
    }
    Ok(())
}

fn pin_script(root: &str, oid: &str, branch: &str, pull_request: Option<u64>) -> String {
    let fetch = match pull_request {
        Some(number) => format!(
            "git fetch --no-tags origin {}",
            super::quote(&format!("refs/pull/{number}/head"))
        ),
        None => format!(
            "git fetch --no-tags origin {oid} || git fetch --no-tags origin {branch}",
            oid = super::quote(oid),
            branch = super::quote(branch)
        ),
    };
    format!(
        "set -eu\ncd -P {root}\ntest \"$PWD\" = {root}\nif ! git cat-file -e {oid}^{{commit}} 2>/dev/null; then {fetch}; fi\ngit cat-file -e {oid}^{{commit}}\ngit switch --detach {oid}\ntest \"$(git rev-parse HEAD)\" = {oid}\n",
        root = super::quote(root),
        oid = super::quote(oid),
        fetch = fetch,
    )
}

fn recover(backend: &Backend, account: &str, name: &str) {
    if let Ok(Outcome::Inventory(inventory)) = backend.execute(&Operation::Inventory) {
        for machine in inventory
            .machines
            .into_iter()
            .filter(|machine| machine.key.account == account && machine.name == name)
        {
            let _ = backend.execute(&Operation::Delete(machine.key));
        }
    }
}

fn valid_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_base(base: &PublishedBase) -> bool {
    valid_oid(&base.tip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::MachineId;

    #[test]
    fn a_pin_fetches_and_verifies_the_exact_event_commit() {
        let oid = "a".repeat(40);
        let script = pin_script("/workspace/repo", &oid, "main", None);
        let quoted = format!("'{oid}'");
        assert!(script.contains(&format!("git fetch --no-tags origin {quoted}")));
        assert!(script.contains("git cat-file -e"));
        assert!(script.contains("git switch --detach"));
        assert!(script.contains("git rev-parse HEAD"));
        assert!(script.contains(&quoted));
        assert!(script.contains("test \"$PWD\" = '/workspace/repo'"));
    }

    #[test]
    fn pull_request_pins_fetch_the_validated_head_ref_before_verifying() {
        let oid = "b".repeat(40);
        let script = pin_script("/workspace/repo", &oid, "main", Some(381));
        assert!(script.contains("git fetch --no-tags origin 'refs/pull/381/head'"));
        assert!(!script.contains("git fetch --no-tags origin 'main'"));
        assert!(script.contains("git cat-file -e 'b"));
        assert!(script.contains("git rev-parse HEAD"));
    }

    #[test]
    fn rejects_short_and_non_hex_pins() {
        assert!(valid_oid(&"a".repeat(40)));
        assert!(!valid_oid("main"));
        assert!(!valid_oid(&"z".repeat(40)));
    }

    #[test]
    fn only_full_base_tips_are_valid() {
        assert!(valid_base(&PublishedBase {
            branch: "main".into(),
            tip: "a".repeat(40),
        }));
        assert!(!valid_base(&PublishedBase {
            branch: "main".into(),
            tip: "a".repeat(39),
        }));
    }

    #[test]
    fn only_the_machine_created_for_this_run_is_owned() {
        let machine = |account: &str, name: &str| Machine {
            key: MachineId {
                host: Host::Boat,
                account: account.into(),
                id: "vm-123".into(),
            },
            name: name.into(),
            state: "ready".into(),
            auto_stop_unix: None,
        };
        assert!(owned_machine("acct", "repo-12345678", &machine("acct", "repo-12345678")).is_ok());
        assert!(
            owned_machine("other", "repo-12345678", &machine("acct", "repo-12345678")).is_err()
        );
        assert!(owned_machine("acct", "repo-12345678", &machine("acct", "shared-vm")).is_err());
    }
}

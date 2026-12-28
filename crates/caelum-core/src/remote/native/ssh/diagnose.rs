//! Read-only prerequisites. Never enter session startup, runner setup or VM lifecycle code.
use super::{credentials, exec::capped_output, request::SshRequest, start_master, Login, Tunnel};
use crate::remote::native::runner::VERSION;
use crate::{
    application::{Provider, Scope, Workspace},
    remote::{boat::Boat, native::checkout_id, shell::quote, MachineId, SshMachine},
};
use std::{process::Stdio, sync::Arc, time::Duration};
use tokio::{process::Command, time::timeout};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Destination {
    Local,
    Ssh(SshMachine),
    Boat(MachineId),
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    scope: Scope,
    destination: Destination,
    root: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    Ready,
    Unavailable,
    Incompatible,
    Unsupported,
    TimedOut,
    #[default]
    NotChecked,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::Unavailable => "Unavailable",
            Self::Incompatible => "Incompatible",
            Self::Unsupported => "Unsupported",
            Self::TimedOut => "Timed out",
            Self::NotChecked => "Not checked",
        }
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub machine: Outcome,
    pub checkout: Outcome,
    pub provider: Outcome,
    pub version: Outcome,
    pub auth: Outcome,
}

pub type Request = SshRequest<Report>;

impl Target {
    pub fn new(app: &Workspace, scope: Scope) -> Self {
        let project = &scope.project;
        let destination = match checkout_id(project) {
            None => Destination::Local,
            Some(id) => app
                .native_checkout(project)
                .and_then(|checkout| {
                    if checkout.is_personal(id) {
                        app.remote
                            .saved
                            .ssh_machines
                            .get(checkout.ssh_machine_id()?)
                            .cloned()
                            .map(Destination::Ssh)
                    } else {
                        Some(Destination::Boat(checkout.machine()?.key.clone()))
                    }
                })
                .unwrap_or(Destination::Missing),
        };
        let root = app.checkout_directory(project).into_owned();
        Self {
            scope,
            destination,
            root,
        }
    }

    pub fn start(self, wake: impl FnOnce() + Send + 'static) -> Result<Request, String> {
        Request::start("provider-check", async move { Ok(self.run().await) }, wake)
    }

    pub fn rows(&self, report: &Report) -> [(&'static str, Outcome, &'static str); 5] {
        let machine = match self.destination {
            Destination::Local => "Retry the local check.",
            Destination::Ssh(_) => "Check the address, host key and SSH login in Remote machines.",
            Destination::Boat(_) => "Check Boat sign-in and VM power in Remote machines.",
            Destination::Missing => "Select a saved checkout in Remote machines.",
        };
        let (cli, version) = match self.scope.provider {
            Provider::Codex => (
                "Check codex on PATH.",
                "Update Codex for app-server --listen support.",
            ),
            Provider::OpenCode if matches!(self.destination, Destination::Boat(_)) => (
                "Refresh the OpenCode runner checkout in Remote machines.",
                "Refresh the checkout to use the pinned OpenCode version.",
            ),
            Provider::OpenCode => (
                "Check the OpenCode service or CLI on PATH.",
                "Use OpenCode v2.",
            ),
            Provider::Antigravity => (
                "Check agy on PATH or CAELUM_ANTIGRAVITY_BIN.",
                "Check agy --version.",
            ),
        };
        [
            ("Machine", report.machine, machine),
            (
                "Checkout",
                report.checkout,
                "Check the folder path and read, write and traversal permissions.",
            ),
            ("Provider", report.provider, cli),
            ("Version", report.version, version),
            (
                "Authentication",
                report.auth,
                "Run codex login on this machine.",
            ),
        ]
    }

    // Only allow-listed labels leave the UI. Never copy paths, hosts, errors or CLI output.
    pub fn summary(&self, report: &Report) -> String {
        let kind = match self.destination {
            Destination::Local => "Local",
            Destination::Ssh(_) => "SSH",
            Destination::Boat(_) => "Boat",
            Destination::Missing => "Remote",
        };
        let mut result = format!("{} · {kind}", self.scope.provider.name());
        for (name, status, _) in self.rows(report) {
            result.push_str(&format!("\n{name}: {}", status.label()));
        }
        result
    }

    async fn connect(&self) -> Result<Connection, Outcome> {
        match &self.destination {
            Destination::Local => Ok(Connection::Local),
            Destination::Ssh(machine) => {
                machine.validate().map_err(|_| Outcome::Unavailable)?;
                start_master(Login::Personal(machine), "")
                    .await
                    .map(|tunnel| Connection::Ssh(Box::new(tunnel)))
                    .map_err(|_| Outcome::Unavailable)
            }
            Destination::Boat(key) => {
                let boat = credentials::saved()
                    .await
                    .map_err(|_| Outcome::Unavailable)?
                    .boat;
                boat.owns(key).map_err(|_| Outcome::Unavailable)?;
                let connection = Connection::Boat(boat, key.id.clone());
                connection.command("true").await?;
                Ok(connection)
            }
            Destination::Missing => Err(Outcome::Unavailable),
        }
    }

    async fn run(self) -> Report {
        let mut report = Report::default();
        let connection = match timeout(Duration::from_secs(10), self.connect())
            .await
            .unwrap_or(Err(Outcome::TimedOut))
        {
            Ok(connection) => connection,
            Err(status) => {
                report.machine = status;
                return report;
            }
        };
        report.machine = Outcome::Ready;
        let root = quote(&self.root);
        let checkout =
            format!("test -d {root} && test -r {root} && test -w {root} && test -x {root}");
        report.checkout = outcome(connection.probe(&checkout).await);
        match timeout(
            Duration::from_secs(5),
            connection.lookup(self.scope.provider),
        )
        .await
        {
            Ok(Ok(Some(prefix))) => self.check_provider(&connection, &prefix, &mut report).await,
            Ok(Ok(None)) => {
                report.provider = Outcome::Ready;
                report.version = Outcome::Ready;
                report.auth = Outcome::Unsupported;
            }
            Ok(Err(_)) => report.provider = Outcome::Unavailable,
            Err(_) => report.provider = Outcome::TimedOut,
        }
        report
    }

    async fn check_provider(&self, connection: &Connection, prefix: &str, report: &mut Report) {
        let provider = self.scope.provider;
        report.provider = outcome(
            connection
                .probe(&format!("{prefix} test -f \"$bin\" && test -x \"$bin\""))
                .await,
        );
        if report.provider != Outcome::Ready {
            return;
        }
        report.auth = Outcome::Unsupported;
        if provider == Provider::Antigravity {
            // ACP compatibility and sign-in require starting the agent.
            report.version = Outcome::Unsupported;
            return;
        }
        let version = connection
            .probe(&format!("{prefix} exec \"$bin\" --version"))
            .await;
        report.version = match (provider, version) {
            (_, Err(status)) => status,
            (Provider::OpenCode, Ok(text)) => {
                opencode_version(&text, matches!(self.destination, Destination::Boat(_)))
            }
            (Provider::Codex, Ok(_)) => match connection
                .probe(&format!("{prefix} exec \"$bin\" app-server --help"))
                .await
            {
                Ok(help) if help.contains("--listen") => Outcome::Ready,
                Err(Outcome::TimedOut) => Outcome::TimedOut,
                _ => Outcome::Incompatible,
            },
            (Provider::Antigravity, _) => Outcome::Unsupported,
        };
        if provider == Provider::Codex {
            report.auth = outcome(
                connection
                    .probe(&format!(
                        "{prefix} exec \"$bin\" login status >/dev/null 2>&1"
                    ))
                    .await,
            );
        }
    }
}

#[cfg(test)]
mod tests;

fn opencode_version(text: &str, pinned: bool) -> Outcome {
    match text
        .split_whitespace()
        .last()
        .and_then(|s| semver::Version::parse(s.trim_start_matches('v')).ok())
    {
        Some(v) if v.major == 2 && (!pinned || v.to_string() == VERSION) => Outcome::Ready,
        Some(_) => Outcome::Incompatible,
        None => Outcome::Unavailable,
    }
}

fn outcome(result: Result<String, Outcome>) -> Outcome {
    result.err().unwrap_or(Outcome::Ready)
}

enum Connection {
    Local,
    Ssh(Box<Tunnel>),
    Boat(Arc<Boat>, String),
}

impl Connection {
    // A verified service needs no CLI. Discovery must never start one.
    async fn lookup(&self, provider: Provider) -> Result<Option<String>, ()> {
        let bin = if provider == Provider::Antigravity {
            "agy"
        } else {
            provider.as_str()
        };
        match self {
            Self::Local => {
                return tokio::task::spawn_blocking(move || -> Result<Option<String>, ()> {
                    if provider == Provider::OpenCode && crate::opencode::registered_service_ready()
                    {
                        return Ok(None);
                    }
                    let configured = (provider == Provider::Antigravity)
                        .then(|| std::env::var_os("CAELUM_ANTIGRAVITY_BIN"))
                        .flatten()
                        .filter(|p| !p.is_empty())
                        .map(std::path::PathBuf::from);
                    let path = configured
                        .or_else(|| crate::executable::find(bin))
                        .ok_or(())?;
                    Ok(Some(format!(
                        "PATH={}; export PATH; bin={};",
                        quote(&crate::executable::path(&path).to_string_lossy()),
                        quote(&path.to_string_lossy())
                    )))
                })
                .await
                .map_err(|_| ())?
            }
            Self::Ssh(tunnel) if provider == Provider::OpenCode => {
                if tunnel
                    .access
                    .find_opencode_endpoint(true)
                    .await
                    .map_err(|_| ())?
                    .is_some()
                {
                    return Ok(None);
                }
            }
            Self::Boat(..) if provider == Provider::OpenCode => {
                return Ok(Some(format!("bin=\"$HOME/.local/lib/caelum/opencode/{VERSION}/opencode\"; [ -x \"$bin\" ] || bin=$(command -v opencode);")));
            }
            _ => {}
        }
        Ok(Some(format!(
            "{}\nbin=$(command -v {bin});",
            include_str!("diagnose/path.sh")
        )))
    }

    async fn probe(&self, script: &str) -> Result<String, Outcome> {
        timeout(Duration::from_secs(5), self.command(script))
            .await
            .unwrap_or(Err(Outcome::TimedOut))
    }

    async fn command(&self, script: &str) -> Result<String, Outcome> {
        let failed = Outcome::Unavailable;
        match self {
            Self::Local => {
                let mut command = Command::new("/bin/sh");
                command
                    .args(["-c", script])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped());
                let output = capped_output(command, 8192).await.map_err(|_| failed)?;
                if !output.status.success() {
                    return Err(failed);
                }
                String::from_utf8(output.stdout).map_err(|_| failed)
            }
            Self::Ssh(tunnel) => {
                let output = tunnel
                    .access
                    .exec("sh", &["-c", script])
                    .await
                    .map_err(|_| failed)?;
                output.text().map(str::to_owned).map_err(|_| failed)
            }
            Self::Boat(boat, id) => {
                let mut request =
                    boat_sdk::commands::CommandRequest::new(format!("sh -c {}", quote(script)));
                request.timeout_seconds = Some(4);
                let output = boat
                    .client
                    .run_command(id, &request)
                    .await
                    .map_err(|_| failed)?;
                if output.timed_out {
                    return Err(Outcome::TimedOut);
                }
                if !output.success
                    || output.exit_code != Some(0)
                    || output.stdout_truncated == Some(true)
                    || output.stdout.len() > 8192
                {
                    return Err(failed);
                }
                Ok(output.stdout)
            }
        }
    }
}

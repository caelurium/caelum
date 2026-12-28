use super::NativeTarget;
mod access;
mod browse;
mod create;
pub mod diagnose;
pub(super) mod exec;
mod inventory;
mod request;
mod stats;
use crate::remote::{
    boat::{api, Boat},
    credentials, SshMachine,
};
pub(crate) use access::Access;
use base64::{engine::general_purpose::STANDARD, Engine};
use boat_sdk::access::models::{SshKeyRequest, SshKeyResponse};
pub use browse::{browse_ssh_directory, SshDirectory, SshDirectoryRequest};
pub use create::{create_ssh_checkout, SshCheckoutRequest, SshCheckoutSource};
pub use inventory::{add_ssh_worktree, inspect_ssh_worktrees, SshWorktree};
pub use stats::{monitor_ssh_machine, SshStatsRequest};
use std::{
    fs,
    net::{IpAddr, SocketAddr},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    process::{Child, Command},
};

pub(super) struct Tunnel {
    pub child: Child,
    // Child::wait closes its stdin; keep the master session's lifetime distinct
    // from its exit observer.
    _keepalive: tokio::process::ChildStdin,
    pub access: std::sync::Arc<Access>,
    _control_dir: tempfile::TempDir,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.access.close();
    }
}

impl Tunnel {
    pub(super) async fn bind_worktree(&mut self, root: &str) -> Result<(), String> {
        if !self.access.linked_worktree(root).await? {
            return Err(format!(
                "The VM could not verify the Git worktree at '{root}'."
            ));
        }
        let access = std::sync::Arc::get_mut(&mut self.access).ok_or("VM attachment is in use.")?;
        root.clone_into(&mut access.root);
        Ok(())
    }
}

fn identity(directory: &Path) -> Result<(PathBuf, String), String> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)
        .map_err(|e| e.to_string())?;
    let key = directory.join("id_ed25519");
    if !key.exists() {
        let temp = tempfile::tempdir_in(directory).map_err(|e| e.to_string())?;
        let path = temp.path().join("identity");
        let status = std::process::Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "caelum-vm", "-f"])
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("Could not create this workspace’s SSH identity.".into());
        }
        // Never overwrite an identity already installed by another client.
        if let Err(e) = fs::hard_link(path, &key) {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(e.to_string());
            }
        }
    }
    let output = std::process::Command::new("ssh-keygen")
        .args(["-y", "-P", "", "-f"])
        .arg(&key)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let public = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
    if !output.status.success() || !public.starts_with("ssh-ed25519 ") {
        return Err("Could not read this workspace’s SSH identity.".into());
    }
    Ok((key, public.trim().to_owned()))
}

async fn authorize(
    boat: &Boat,
    target: &NativeTarget,
    public: String,
) -> Result<SshKeyResponse, String> {
    boat.owns(&target.machine)?;
    boat.client
        .add_ssh_key(&target.machine.id, &SshKeyRequest { key: public })
        .await
        .map_err(|e| {
            if matches!(&e,boat_sdk::Error::Api{status,..} if status.as_u16()==403) {
                "The Boat key needs the ssh action to open a native workspace.".into()
            } else {
                format!("Could not authorize SSH on Boat: {}", api(e))
            }
        })
}

struct Endpoint {
    host: String,
    port: u16,
    user: String,
    pin: String,
}
impl Endpoint {
    fn new(r: SshKeyResponse) -> Result<Self, String> {
        if !r.ok || r.success == Some(false) {
            return Err("Boat did not authorize this SSH connection.".into());
        }
        let (host, port) = Self::address(&r)?;
        let user = r.ssh_user.unwrap_or_else(|| "user".into());
        if port == 0
            || user.is_empty()
            || user.starts_with('-')
            || !user
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err("Invalid Boat SSH login".into());
        }
        let key = r.host_key.ok_or("Boat did not return a host key")?;
        Ok(Self {
            host,
            port,
            user,
            pin: Self::pin(&key)?,
        })
    }

    fn address(r: &SshKeyResponse) -> Result<(String, u16), String> {
        let Some(endpoint) = r.ssh_endpoint.as_deref().filter(|s| !s.is_empty()) else {
            let ip: IpAddr = r
                .machine_ip
                .as_deref()
                .ok_or("Boat did not return a machine IP")?
                .parse()
                .map_err(|_| "Invalid Boat machine IP")?;
            return Ok((ip.to_string(), 22));
        };
        if let Ok(s) = endpoint.parse::<SocketAddr>() {
            return Ok((s.ip().to_string(), s.port()));
        }
        let (host, port) = endpoint
            .rsplit_once(':')
            .ok_or("Invalid Boat SSH endpoint")?;
        if host.is_empty()
            || host.starts_with('-')
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        {
            return Err("Invalid Boat SSH host".into());
        }
        Ok((
            host.into(),
            port.parse().map_err(|_| "Invalid Boat SSH port")?,
        ))
    }

    fn pin(key: &str) -> Result<String, String> {
        if key.contains(['\r', '\n', '\0']) {
            return Err("Invalid Boat SSH host key".into());
        }
        let mut parts = key.split_ascii_whitespace();
        let kind = parts.next().unwrap_or("");
        let blob = parts.next().ok_or("Invalid Boat SSH host key")?;
        if blob.len() > 16 * 1024 {
            return Err("Invalid Boat SSH host key".into());
        }
        let decoded = STANDARD.decode(blob).ok().filter(|key| {
            key.get(..4) == Some(&(kind.len() as u32).to_be_bytes())
                && key[4..].starts_with(kind.as_bytes())
                && key.len() > 4 + kind.len()
        });
        if !matches!(
            kind,
            "ssh-ed25519"
                | "ssh-rsa"
                | "ecdsa-sha2-nistp256"
                | "ecdsa-sha2-nistp384"
                | "ecdsa-sha2-nistp521"
        ) || decoded.is_none()
        {
            return Err("Invalid Boat SSH host key".into());
        }
        Ok(format!("caelum-boat {kind} {blob}\n"))
    }
}

pub(super) async fn open(target: &NativeTarget, parent_store: &Path) -> Result<Tunnel, String> {
    let owner = target.clone();
    let parent = parent_store.to_owned();
    let local_setup = async {
        tokio::task::spawn_blocking(move || {
            owner.with_live_profile(&parent, || {
                let store = owner.store_path(&parent);
                let dir = store.parent().expect("workspace directory");
                Ok((
                    identity(&dir.join("ssh"))?,
                    access::Metadata::open(&owner, &parent, &store)?,
                ))
            })
        })
        .await
        .map_err(|e| e.to_string())?
    };
    let authenticate = async {
        tokio::time::timeout(Duration::from_secs(60), async {
            credentials::saved().await.map(|session| session.boat)
        })
        .await
        .map_err(|_| "Boat timed out verifying the account for SSH.".to_owned())?
    };
    let (((key, public), metadata), boat) = tokio::try_join!(local_setup, authenticate)?;
    let mut tunnel = authorized_tunnel(&boat, target, key, public).await?;
    std::sync::Arc::get_mut(&mut tunnel.access)
        .expect("new SSH attempt")
        .metadata = Some(std::sync::Arc::new(metadata));
    Ok(tunnel)
}

/// A personal machine trusts the user's own OpenSSH configuration, agent and
/// known_hosts. Caelum never supplies a private key or weakens host checking.
pub(super) async fn personal(
    target: &NativeTarget,
    machine: &SshMachine,
    parent_store: &Path,
    source: Option<&SshCheckoutSource>,
) -> Result<Tunnel, String> {
    // Client::start_ssh validated this immutable target and destination.
    let root = &target.checkout_root;
    let owner = target.clone();
    let parent = parent_store.to_owned();
    let metadata = tokio::task::spawn_blocking(move || {
        owner.with_live_profile(&parent, || {
            let store = owner.store_path(&parent);
            access::Metadata::open(&owner, &parent, &store)
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    let mut tunnel = start_master(Login::Personal(machine), root).await?;
    verify_personal(&tunnel.access, &machine.destination, root, source).await?;
    std::sync::Arc::get_mut(&mut tunnel.access)
        .expect("new personal SSH attempt")
        .metadata = Some(std::sync::Arc::new(metadata));
    Ok(tunnel)
}

enum Login<'a> {
    Boat { key: PathBuf, endpoint: Endpoint },
    Personal(&'a SshMachine),
}

impl<'a> Login<'a> {
    fn configure(
        self,
        command: &mut Command,
        directory: &Path,
    ) -> Result<(String, Option<&'a SshMachine>), String> {
        match self {
            Login::Boat { key, endpoint } => {
                let known = directory.join("known_hosts");
                fs::write(&known, &endpoint.pin).map_err(|e| e.to_string())?;
                command
                    .args([
                        "-F",
                        "/dev/null",
                        "-o",
                        "HostKeyAlias=caelum-boat",
                        "-o",
                        "GlobalKnownHostsFile=/dev/null",
                        "-o",
                        "IdentitiesOnly=yes",
                        "-o",
                        "IdentityAgent=none",
                    ])
                    .arg("-o")
                    .arg(format!("UserKnownHostsFile=\"{}\"", known.display()))
                    .arg("-i")
                    .arg(key)
                    .arg("-p")
                    .arg(endpoint.port.to_string())
                    .arg("-l")
                    .arg(&endpoint.user);
                Ok((endpoint.host, None))
            }
            Login::Personal(machine) => {
                // The smoke fixture supplies an isolated user configuration.
                #[cfg(test)]
                if let Some(config) = std::env::var_os("CAELUM_NATIVE_SSH_CONFIG") {
                    command.arg("-F").arg(config);
                }
                if let Some(port) = machine.port {
                    command.arg("-p").arg(port.to_string());
                }
                Ok((machine.openssh_destination(), Some(machine)))
            }
        }
    }
}

async fn start_master(login: Login<'_>, root: &str) -> Result<Tunnel, String> {
    let control_dir = tempfile::Builder::new()
        .prefix("caelum-")
        .tempdir_in("/tmp")
        .map_err(|e| e.to_string())?;
    let socket = control_dir.path().join("control");
    let mut command = Command::new("ssh");
    let (destination, personal) = login.configure(&mut command, control_dir.path())?;
    let mut child = command
        .args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "UpdateHostKeys=no",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ServerAliveInterval=10",
            "-o",
            "ServerAliveCountMax=2",
            "-M",
            "-S",
        ])
        .arg(&socket)
        .arg("--")
        .arg(&destination)
        .arg("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Start OpenSSH: {e}"))?;
    #[cfg(test)]
    if let (Some(_), Some(path), Some(pid)) = (
        personal,
        std::env::var_os("CAELUM_NATIVE_SSH_MASTER_PID_FILE"),
        child.id(),
    ) {
        let _ = fs::write(path, pid.to_string());
    }
    let stderr = child.stderr.take().expect("piped stderr");
    let stderr_task =
        tokio::spawn(async move { read_diagnostic(stderr).await.unwrap_or_default() });
    if exec::handshake(&mut child).await.is_err() {
        let _ = child.kill().await;
        let (_, stderr_bytes) = tokio::join!(child.wait(), stderr_task);
        let detail = diagnostic_text(&stderr_bytes.unwrap_or_default());
        let message = match personal {
            None => "Could not establish the verified SSH master.".into(),
            Some(machine) => personal_failure(&destination, machine.port, &detail),
        };
        return Err(if detail.is_empty() {
            message
        } else {
            format!("{message} {detail}")
        });
    }
    // Dropping the JoinHandle leaves the stderr drain running until the child exits.
    Ok(Tunnel {
        _keepalive: child.stdin.take().expect("piped stdin"),
        child,
        access: std::sync::Arc::new(Access::new(socket, destination, root.to_owned())),
        _control_dir: control_dir,
    })
}

async fn verify_personal(
    access: &Access,
    destination: &str,
    root: &str,
    source: Option<&SshCheckoutSource>,
) -> Result<(), String> {
    let reply = access
        .exec("git", &["-C", root, "rev-parse", "--show-toplevel"])
        .await
        .map_err(|e| {
            format!("Could not inspect the Git checkout at {root} on {destination}: {e}")
        })?;
    if reply.code == 127 {
        return Err(format!(
            "Git is not available to a non-interactive SSH session on {destination}. Install Git for that account or add it to the non-interactive PATH, then reconnect."
        ));
    }
    if reply.code != 0 {
        // Recreate only the exact managed checkout for this worktree/URL.
        // Custom paths and linked worktrees are never implicitly replaced.
        if let Some(source) =
            source.filter(|s| root.ends_with(&format!("/.caelum/checkouts/{}", s.leaf())))
        {
            create::prepare(access, source).await?;
            return Ok(());
        }
        return Err(format!(
            "{root} is not a Git checkout on {destination}. Choose a checkout folder or enter a Git URL to clone on this machine."
        ));
    }
    let top = reply.text()?.trim_end_matches('\n');
    if top != root || !top.starts_with('/') {
        return Err(format!(
            "{root} is not the verified Git top-level on {destination} (Git reports {top}). Use the absolute top-level directory and reconnect."
        ));
    }
    Ok(())
}

fn personal_failure(destination: &str, port: Option<u16>, detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    let command = match port {
        Some(port) => format!("ssh -p {port} -- {destination}"),
        None => format!("ssh -- {destination}"),
    };
    if lower.contains("remote host identification has changed")
        || (lower.contains("host key") && lower.contains("changed"))
    {
        format!(
            "The host key for {destination} has changed. Verify the new fingerprint with the machine owner and remove only the stale known_hosts entry yourself; Caelum will not accept a changed key. Run `{command}` to inspect it."
        )
    } else if lower.contains("host key verification failed")
        || (lower.contains("no ") && lower.contains(" host key is known"))
    {
        format!(
            "SSH does not trust {destination} yet. In Terminal, run `{command}` once, compare the host key fingerprint with the machine owner, then reconnect. Caelum will not accept an unknown host key automatically."
        )
    } else if lower.contains("permission denied")
        || lower.contains("authentication failed")
        || lower.contains("no such identity")
    {
        format!(
            "SSH could not sign in to {destination}. Check the user, key and agent in your OpenSSH config with `{command}`."
        )
    } else {
        format!(
            "Could not open the verified SSH master to {destination}. Check the host, port and OpenSSH config with `{command}`."
        )
    }
}

pub(super) async fn runner_tunnel(
    boat: &Boat,
    target: &NativeTarget,
    parent: PathBuf,
) -> Result<Tunnel, String> {
    target.root()?;
    let owner = target.clone();
    let (key, public) = tokio::task::spawn_blocking(move || {
        owner.with_live_profile(&parent, || {
            let store = owner.store_path(&parent);
            identity(&store.parent().expect("workspace directory").join("ssh"))
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    authorized_tunnel(boat, target, key, public).await
}

async fn authorized_tunnel(
    boat: &Boat,
    target: &NativeTarget,
    key: PathBuf,
    public: String,
) -> Result<Tunnel, String> {
    let endpoint = tokio::time::timeout(Duration::from_secs(60), async {
        Endpoint::new(authorize(boat, target, public).await?)
    })
    .await
    .map_err(|_| "Boat timed out returning the VM’s verified SSH endpoint.")??;
    connect(key, endpoint, &target.repository, &target.checkout_root).await
}

async fn connect(
    key: PathBuf,
    endpoint: Endpoint,
    repository: &str,
    root: &str,
) -> Result<Tunnel, String> {
    let tunnel = start_master(Login::Boat { key, endpoint }, root).await?;
    let toplevel = ["-C", root, "rev-parse", "--show-toplevel"];
    if repository == crate::remote::Source::WORKSPACE && root == repository {
        let top = tunnel.access.exec("git", &toplevel).await?;
        if top.text()?.strip_suffix('\n') != Some(root) {
            return Err("SSH could not verify the VM workspace directory.".into());
        }
        return Ok(tunnel);
    }
    let upstream = ["-C", root, "remote", "get-url", "origin"];
    let (top, origin) = tokio::try_join!(
        tunnel.access.exec("git", &toplevel),
        tunnel.access.exec("git", &upstream)
    )?;
    if top.text()?.strip_suffix('\n') != Some(root)
        || !crate::remote::github_slug(origin.text()?.trim_end())
            .is_some_and(|slug| slug.eq_ignore_ascii_case(repository))
    {
        return Err("SSH could not verify the VM host key and Git checkout. Check the machine and refresh its connection.".into());
    }
    Ok(tunnel)
}

async fn read_diagnostic(
    mut reader: impl tokio::io::AsyncRead + Unpin,
) -> std::io::Result<Vec<u8>> {
    const LIMIT: usize = 8192;
    let mut saved = Vec::new();
    let mut buffer = [0; 1024];
    loop {
        let read = reader.read(&mut buffer).await?;
        if read == 0 {
            return Ok(saved);
        }
        let remaining = LIMIT.saturating_sub(saved.len());
        saved.extend_from_slice(&buffer[..read.min(remaining)]);
    }
}

fn diagnostic_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .filter(|c| !c.is_control())
        .take(512)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests;

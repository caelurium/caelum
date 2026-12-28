mod forward;

use super::{diagnostic_text, exec};
use crate::remote::{shell::quote, Host};
use crate::{database::WorkspaceDatabase, github::cache::Cache, remote::native::NativeTarget};
use std::{
    collections::HashMap,
    fmt::Write,
    future::Future,
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};
use tokio::{
    process::Command,
    runtime::Handle,
    sync::{watch, Mutex},
};

pub(crate) struct Metadata {
    pub(crate) branches: WorkspaceDatabase,
    target: NativeTarget,
    parent: PathBuf,
    cache: Cache,
}
impl Metadata {
    pub(super) fn open(target: &NativeTarget, parent: &Path, store: &Path) -> Result<Self, String> {
        Ok(Self {
            branches: WorkspaceDatabase::open(store.with_file_name("branches.sqlite3"))
                .map_err(|e| e.to_string())?,
            target: target.clone(),
            parent: parent.into(),
            cache: Cache::for_store(store),
        })
    }
    pub(crate) fn review<T>(&self, f: impl FnOnce(&Cache) -> T) -> Option<T> {
        self.target
            .with_live_profile(&self.parent, || Ok(f(&self.cache)))
            .ok()
    }
}

/// Operations can only use this authenticated master; OpenSSH must not fall back
/// to a fresh connection when its control socket disappears.
pub(crate) struct Access {
    socket: PathBuf,
    host: String,
    forwards: Arc<Mutex<HashMap<SocketAddr, u16>>>,
    pub(crate) root: String,
    pub(crate) io: Handle,
    pub(crate) metadata: Option<Arc<Metadata>>,
    pub(crate) codex_used: AtomicBool,
    pub(crate) opencode_used: AtomicBool,
    pub(crate) runner: bool,
    pub(crate) live: Arc<AtomicBool>,
    shutdown: watch::Sender<bool>,
}

impl Access {
    pub(crate) fn side_codex(&self, root: &str) -> Result<std::process::Command, String> {
        if root != self.root || !self.live.load(std::sync::atomic::Ordering::Acquire) {
            return Err("The side question belongs to a disconnected checkout.".into());
        }
        let mut cmd = self.channel(&[]).into_std();
        let root = quote(root);
        cmd.arg(format!(
            "cd -P {root} && test \"$PWD\" = {root} && exec sh -c {} caelum-vm --side",
            quote(include_str!("codex.sh"))
        ));
        Ok(cmd)
    }
    pub(crate) fn new(socket: PathBuf, host: String, root: String) -> Self {
        Self {
            socket,
            host,
            forwards: Default::default(),
            root,
            io: Handle::current(),
            metadata: None,
            codex_used: Default::default(),
            opencode_used: Default::default(),
            runner: false,
            live: Arc::new(AtomicBool::new(true)),
            shutdown: watch::Sender::new(false),
        }
    }
    pub(in crate::remote::native) fn host_kind(&self) -> Host {
        self.metadata
            .as_ref()
            .map_or(Host::Boat, |m| m.target.machine.host)
    }
    pub(in crate::remote::native) fn personal_destination(&self) -> Option<&str> {
        (self.host_kind() == Host::Ssh).then_some(self.host.as_str())
    }
    pub(in crate::remote::native) fn channel(&self, options: &[&str]) -> Command {
        let mut cmd = Command::new("ssh");
        cmd.args(["-F", "/dev/null", "-S"])
            .arg(&self.socket)
            .args(["-o", "ProxyCommand=false", "-o", "BatchMode=yes", "-T"])
            .args(options)
            .arg("--")
            .arg(&self.host)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        cmd
    }

    pub(crate) fn close(&self) {
        self.live.store(false, std::sync::atomic::Ordering::Release);
        self.shutdown.send_replace(true);
    }

    /// A terminal uses this already verified master instead of carrying an identity
    /// or host key of its own.
    pub(crate) fn terminal_launch(
        &self,
    ) -> Result<crate::remote::native::terminal::Launch, String> {
        crate::remote::native::terminal::Launch::for_access(
            &self.socket,
            &self.host,
            &self.root,
            &self.live,
        )
    }

    pub(in crate::remote::native) async fn bounded<T>(
        &self,
        duration: Duration,
        operation: impl Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        self.until_closed(duration, "Remote file access timed out.", operation)
            .await
    }

    async fn until_closed<T>(
        &self,
        duration: Duration,
        timeout_error: &str,
        operation: impl Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        let mut closing = self.shutdown.subscribe();
        if *closing.borrow() {
            return Err("The SSH connection closed.".into());
        }
        tokio::select! {
            _ = closing.changed() => Err("The SSH connection closed.".into()),
            result = tokio::time::timeout(duration, operation) => {
                result.unwrap_or_else(|_| Err(timeout_error.into()))
            }
        }
    }

    pub(in crate::remote::native) async fn run(
        &self,
        script: &str,
        limit: usize,
        codes: &[i32],
    ) -> Result<Vec<u8>, String> {
        self.run_with_input(script, limit, codes, None).await
    }

    async fn run_with_input(
        &self,
        script: &str,
        limit: usize,
        codes: &[i32],
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        if !self.live.load(std::sync::atomic::Ordering::Acquire) {
            return Err("The SSH connection closed.".into());
        }
        let mut child = self
            .spawn_script(script, input.is_some())
            .map_err(|e| e.to_string())?;
        self.until_closed(Duration::from_secs(35), "SSH command timed out.", async {
            let result = exec::collect(
                &mut child,
                input,
                limit,
                "Remote output exceeds the preview limit.",
            )
            .await;
            let output = match result {
                Ok(output) => output,
                Err(error) => {
                    let _ = child.kill().await;
                    return Err(error.to_string());
                }
            };
            let status = output.status;
            if !status.code().is_some_and(|c| codes.contains(&c)) {
                let detail = diagnostic_text(&output.stderr);
                return Err(if detail.is_empty() {
                    format!("SSH command failed ({status}).")
                } else {
                    format!("SSH command failed ({status}): {detail}")
                });
            }
            Ok(output.stdout)
        })
        .await
    }

    pub(crate) fn codex(&self) -> Result<String, String> {
        let cmd = format!(
            "cd -P {} && sh -c {}",
            quote(&self.root),
            quote(include_str!("codex.sh"))
        );
        let bytes = self.io.block_on(self.run(&cmd, 16, &[0]))?;
        let remote = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|s| s.trim().parse::<u16>().ok())
            .filter(|p| *p > 0)
            .ok_or("Invalid Codex listener port.")?;
        let port = self
            .io
            .block_on(self.forward((Ipv4Addr::LOCALHOST, remote).into()))?;
        Ok(format!("ws://127.0.0.1:{port}"))
    }

    pub(crate) fn gh<'a>(
        &self,
        args: impl Iterator<Item = &'a std::ffi::OsStr>,
        timeout: Duration,
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        let mut script = format!(
            "cd -P {} && unset GH_REPO && PATH=\"$HOME/.local/bin:$HOME/.nix-profile/bin:$HOME/.opencode/bin:$HOME/.npm-global/bin:$HOME/.volta/bin:$HOME/.bun/bin:$HOME/.cargo/bin:$HOME/.local/share/mise/shims:$HOME/.asdf/shims:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:$PATH\" GH_PROMPT_DISABLED=1 GH_SPINNER_DISABLED=1 GH_PAGER=cat GH_NO_UPDATE_NOTIFIER=1 gh",
            quote(&self.root)
        );
        for arg in args {
            let arg = arg.to_str().ok_or("Invalid gh argument")?;
            write!(script, " {}", quote(arg)).expect("write to string");
        }
        self.io.block_on(async {
            tokio::time::timeout(
                timeout,
                self.run_with_input(&script, 1024 * 1024, &[0], input),
            )
            .await
            .map_err(|_| "GitHub timed out on the VM.")?
        })
    }
}

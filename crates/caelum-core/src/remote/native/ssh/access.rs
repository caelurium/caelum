use super::{diagnostic_text, read_diagnostic};
use crate::remote::{
    shell::{quote, quote_args},
    Host,
};
use crate::{database::WorkspaceDatabase, github::cache::Cache, remote::native::NativeTarget};
use std::{
    collections::HashMap,
    future::Future,
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    runtime::Handle,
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

enum Capture {
    Complete(usize),
    Tail(usize),
}

impl Capture {
    async fn read(self, mut stdout: impl tokio::io::AsyncRead + Unpin) -> Result<Vec<u8>, String> {
        let mut data = Vec::new();
        match self {
            Self::Complete(limit) => {
                stdout
                    .take(limit as u64 + 1)
                    .read_to_end(&mut data)
                    .await
                    .map_err(|e| e.to_string())?;
                if data.len() > limit {
                    return Err("Remote output exceeds the preview limit.".into());
                }
            }
            Self::Tail(limit) => {
                let mut buffer = [0; 8192];
                loop {
                    let n = stdout.read(&mut buffer).await.map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(&buffer[..n]);
                    data.drain(..data.len().saturating_sub(limit));
                }
            }
        }
        Ok(data)
    }
}

enum ForwardMsg {
    Ensure {
        remote: SocketAddr,
        reply: tokio::sync::oneshot::Sender<Result<u16, String>>,
    },
    Release {
        remote: SocketAddr,
        local: u16,
    },
}

/// Operations can only use this authenticated master; OpenSSH must not fall back
/// to a fresh connection when its control socket disappears.
pub(crate) struct Access {
    socket: PathBuf,
    host: String,
    forwards: tokio::sync::mpsc::Sender<ForwardMsg>,
    pub(crate) root: String,
    pub(crate) io: Handle,
    pub(crate) metadata: Option<std::sync::Arc<Metadata>>,
    pub(crate) codex_used: std::sync::atomic::AtomicBool,
    pub(crate) opencode_used: std::sync::atomic::AtomicBool,
    pub(crate) runner: bool,
    pub(crate) live: std::sync::Arc<std::sync::atomic::AtomicBool>,
    shutdown: tokio::sync::watch::Sender<bool>,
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
        let (shutdown, _) = tokio::sync::watch::channel(false);
        let live = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let io = Handle::current();
        let (forwards, mailbox) = tokio::sync::mpsc::channel(32);
        io.spawn(run_forwarder(
            socket.clone(),
            host.clone(),
            shutdown.clone(),
            live.clone(),
            forwards.clone(),
            mailbox,
        ));
        Self {
            socket,
            host,
            forwards,
            root,
            io,
            metadata: None,
            codex_used: Default::default(),
            opencode_used: Default::default(),
            runner: false,
            live,
            shutdown,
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
        let mut closing = self.shutdown.subscribe();
        if *closing.borrow() {
            return Err("The SSH connection closed.".into());
        }
        tokio::select! {
            _ = closing.changed() => Err("The SSH connection closed.".into()),
            result = tokio::time::timeout(duration, operation) => {
                result.unwrap_or_else(|_| Err("Remote file access timed out.".into()))
            }
        }
    }

    pub(in crate::remote::native) async fn run(
        &self,
        script: &str,
        limit: usize,
        codes: &[i32],
    ) -> Result<Vec<u8>, String> {
        self.run_with_input(script, Capture::Complete(limit), codes, None)
            .await
    }

    async fn run_with_input(
        &self,
        script: &str,
        capture: Capture,
        codes: &[i32],
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        if !self.live.load(std::sync::atomic::Ordering::Acquire) {
            return Err("The SSH connection closed.".into());
        }
        let mut child = self
            .channel(&[])
            .arg(format!("sh -c {} caelum-vm", quote(script)))
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .spawn()
            .map_err(|e| e.to_string())?;
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let mut closing = self.shutdown.subscribe();
        if *closing.borrow() {
            return Err("The SSH connection closed.".into());
        }
        tokio::select! {
            _ = closing.changed() => Err("The SSH connection closed.".into()),
            result = tokio::time::timeout(Duration::from_secs(35), async {
                let mut stdin = child.stdin.take();
                let send = async move {
                    if let (Some(pipe), Some(bytes)) = (&mut stdin, input) {
                        pipe.write_all(bytes).await.map_err(|e| e.to_string())?;
                    }
                    Ok(())
                };
                let result = tokio::try_join!(
                    send,
                    capture.read(stdout),
                    async { read_diagnostic(stderr).await.map_err(|e| e.to_string()) },
                    async { child.wait().await.map_err(|e| e.to_string()) },
                );
                let ((), data, diagnostics, status) = match result {
                    Ok(output) => output,
                    Err(error) => {
                        let _ = child.kill().await;
                        return Err(error);
                    }
                };
                if !status.code().is_some_and(|c| codes.contains(&c)) {
                    let detail = diagnostic_text(&diagnostics);
                    return Err(if detail.is_empty() {
                        format!("SSH command failed ({status}).")
                    } else {
                        format!("SSH command failed ({status}): {detail}")
                    });
                }
                Ok(data)
            }) => result.map_err(|_| String::from("SSH command timed out."))?
        }
    }

    pub(in crate::remote::native) async fn forward(
        &self,
        remote: SocketAddr,
    ) -> Result<u16, String> {
        if !remote.ip().is_loopback() || remote.port() == 0 {
            return Err("Expected a VM loopback listener.".into());
        }
        let (reply, result) = tokio::sync::oneshot::channel();
        self.forwards
            .send(ForwardMsg::Ensure { remote, reply })
            .await
            .map_err(|_| "The SSH connection closed.".to_owned())?;
        result
            .await
            .map_err(|_| "The SSH connection closed.".to_owned())?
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
        self.gh_output(args, timeout, input, Capture::Complete(1024 * 1024))
    }

    pub(crate) fn gh_tail<'a>(
        &self,
        args: impl Iterator<Item = &'a std::ffi::OsStr>,
        timeout: Duration,
        limit: usize,
    ) -> Result<Vec<u8>, String> {
        self.gh_output(args, timeout, None, Capture::Tail(limit))
    }

    fn gh_output<'a>(
        &self,
        args: impl Iterator<Item = &'a std::ffi::OsStr>,
        timeout: Duration,
        input: Option<&[u8]>,
        capture: Capture,
    ) -> Result<Vec<u8>, String> {
        let args = args
            .map(|a| a.to_str().ok_or("Invalid gh argument"))
            .collect::<Result<Vec<_>, _>>()?;
        let args = quote_args(args);
        let script=format!("cd -P {} && unset GH_REPO && PATH=\"$HOME/.local/bin:$HOME/.nix-profile/bin:$HOME/.opencode/bin:$HOME/.npm-global/bin:$HOME/.volta/bin:$HOME/.bun/bin:$HOME/.cargo/bin:$HOME/.local/share/mise/shims:$HOME/.asdf/shims:/opt/homebrew/bin:/usr/local/bin:/run/current-system/sw/bin:/usr/bin:/bin:$PATH\" GH_PROMPT_DISABLED=1 GH_SPINNER_DISABLED=1 GH_PAGER=cat GH_NO_UPDATE_NOTIFIER=1 gh {args}",quote(&self.root));
        self.io.block_on(async {
            tokio::time::timeout(timeout, self.run_with_input(&script, capture, &[0], input))
                .await
                .map_err(|_| "GitHub timed out on the VM.")?
        })
    }
}

#[cfg(test)]
#[tokio::test]
async fn large_remote_logs_keep_the_final_error_only_in_tail_mode() {
    let mut log = vec![b'x'; 1_100_000];
    log.extend_from_slice(b"final error");
    assert!(Capture::Complete(1024 * 1024).read(&log[..]).await.is_err());
    let tail = Capture::Tail(8193).read(&log[..]).await.unwrap();
    assert_eq!(tail, log[log.len() - 8193..]);
    assert_eq!(
        Capture::Tail(8193).read(&log[..42]).await.unwrap(),
        log[..42]
    );
}

async fn run_forwarder(
    socket: PathBuf,
    host: String,
    shutdown: tokio::sync::watch::Sender<bool>,
    live: std::sync::Arc<std::sync::atomic::AtomicBool>,
    sender: tokio::sync::mpsc::Sender<ForwardMsg>,
    mut mailbox: tokio::sync::mpsc::Receiver<ForwardMsg>,
) {
    let mut forwards: HashMap<SocketAddr, u16> = HashMap::new();
    let mut closing = shutdown.subscribe();
    loop {
        if *closing.borrow() {
            break;
        }
        tokio::select! {
            _ = closing.changed() => break,
            message = mailbox.recv() => match message {
                Some(ForwardMsg::Release { remote, local }) => {
                    if forwards.get(&remote) == Some(&local) {
                        forwards.remove(&remote);
                    }
                }
                Some(ForwardMsg::Ensure { remote, reply }) => {
                    let result = if let Some(port) = forwards.get(&remote) {
                        Ok(*port)
                    } else if forwards.len() >= 8 {
                        Err("The provider listener has changed repeatedly. Reconnect over SSH.".into())
                    } else {
                        match tokio::net::TcpListener::bind(("127.0.0.1", 0))
                            .await
                            .and_then(|listener| listener.local_addr().map(|addr| (listener, addr.port())))
                        {
                            Ok((listener, local)) => {
                                forwards.insert(remote, local);
                                spawn_forward_listener(
                                    listener,
                                    remote,
                                    local,
                                    socket.clone(),
                                    host.clone(),
                                    shutdown.clone(),
                                    live.clone(),
                                    sender.clone(),
                                );
                                Ok(local)
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    };
                    let _ = reply.send(result);
                }
                None => break,
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_forward_listener(
    listener: tokio::net::TcpListener,
    remote: SocketAddr,
    local: u16,
    socket: PathBuf,
    host: String,
    shutdown: tokio::sync::watch::Sender<bool>,
    live: std::sync::Arc<std::sync::atomic::AtomicBool>,
    forwards: tokio::sync::mpsc::Sender<ForwardMsg>,
) {
    tokio::spawn(async move {
        let mut closing = shutdown.subscribe();
        let (failed, mut failures) = tokio::sync::mpsc::unbounded_channel();
        let (retired, _) = tokio::sync::watch::channel(false);
        loop {
            if *closing.borrow() {
                break;
            }
            tokio::select! {
                _ = closing.changed() => break,
                Some(()) = failures.recv() => break,
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) if live.load(std::sync::atomic::Ordering::Acquire) => {
                        let socket = socket.clone();
                        let host = host.clone();
                        let shutdown = shutdown.clone();
                        let failed = failed.clone();
                        let retired = retired.clone();
                        tokio::spawn(async move {
                            let mut command = Command::new("ssh");
                            command
                                .args(["-F", "/dev/null", "-S"])
                                .arg(socket)
                                .args(["-o", "ProxyCommand=false", "-o", "BatchMode=yes", "-T", "-W"])
                                 .arg(remote.to_string())
                                .arg("--")
                                .arg(host)
                                .stdin(Stdio::piped())
                                .stdout(Stdio::piped())
                                .stderr(Stdio::null())
                                .kill_on_drop(true);
                            let Ok(mut child) = command.spawn() else {
                                let _ = failed.send(());
                                return;
                            };
                            let (Some(mut stdin), Some(mut stdout)) =
                                (child.stdin.take(), child.stdout.take())
                            else {
                                return;
                            };
                            let (mut reader, mut writer) = tokio::io::split(stream);
                            let mut closing = shutdown.subscribe();
                            let mut retiring = retired.subscribe();
                            if *closing.borrow() || *retiring.borrow() {
                                let _ = child.kill().await;
                                return;
                            }
                            // A short-lived HTTP connection can exit before its
                            // last response bytes have been read from ssh -W.
                            // Drain stdout to EOF before reaping the child.
                            let copy = async {
                                let upload = async {
                                    tokio::io::copy(&mut reader, &mut stdin).await?;
                                    stdin.shutdown().await
                                };
                                let download = tokio::io::copy(&mut stdout, &mut writer);
                                tokio::pin!(download);
                                tokio::select! {
                                    result = &mut download => result,
                                    result = upload => {
                                        result?;
                                        download.await
                                    }
                                }
                            };
                            tokio::pin!(copy);
                            tokio::select! {
                                _ = closing.changed() => {
                                    let _ = child.kill().await;
                                },
                                _ = retiring.changed() => {
                                    let _ = child.kill().await;
                                },
                                status = child.wait() => {
                                    // ssh -W can exit with the last HTTP response
                                    // still buffered in stdout. Finish the same copy
                                    // before closing the local end of the tunnel.
                                    let _ = tokio::time::timeout(Duration::from_secs(3), &mut copy).await;
                                    if !matches!(status,Ok(status) if status.success()) {
                                        let _ = failed.send(());
                                    }
                                },
                                result = &mut copy => {
                                    if result.is_err() {
                                        let _ = child.kill().await;
                                    } else {
                                        match tokio::time::timeout(Duration::from_secs(3),child.wait()).await {
                                            Ok(Ok(status)) if status.success()=>{},
                                            Err(_)=>{let _=child.kill().await;},
                                            _=>{let _=failed.send(());}
                                        }
                                    }
                                }
                            }
                        });
                    }
                    Ok(_) => break,
                    Err(_) => break,
                }
            }
        }
        retired.send_replace(true);
        let _ = forwards.send(ForwardMsg::Release { remote, local }).await;
    });
}

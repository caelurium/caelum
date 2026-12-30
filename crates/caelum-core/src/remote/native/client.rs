use super::{commands, ssh, NativeTarget};
use crate::{
    application::{Command, Event, ProviderRuntime, Runtime},
    remote::{Host, SshMachine},
};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{mpsc, watch, Notify};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Status {
    Connecting,
    Connected,
    Disconnected(String),
}

pub enum Notice {
    Status(Status),
    Event(Box<Event>),
}

type Link = mpsc::Sender<(u64, Command)>;
enum Message {
    Connecting,
    Connected(Link, Option<crate::remote::native::terminal::Launch>),
    Disconnected(String),
    Event(Box<Event>),
}
struct ActiveAttempt {
    pending: BTreeSet<u64>,
    requests: mpsc::Receiver<(u64, Command)>,
}

enum Attempt {
    Connecting,
    Active(ActiveAttempt),
}

impl Attempt {
    fn activate(&mut self) -> (&mut ActiveAttempt, Link) {
        let (writer, requests) = mpsc::channel(128);
        *self = Self::Active(ActiveAttempt {
            pending: BTreeSet::new(),
            requests,
        });
        let Self::Active(active) = self else {
            unreachable!();
        };
        (active, writer)
    }

    fn retire(self) -> Option<BTreeSet<u64>> {
        let Self::Active(mut active) = self else {
            return None;
        };
        active.requests.close();
        while let Ok((id, _)) = active.requests.try_recv() {
            active.pending.insert(id);
        }
        Some(active.pending)
    }
}

enum BrokerSync {
    Pending,
    Attached,
}
struct Output {
    tx: mpsc::Sender<Message>,
    wake: Arc<dyn Fn() + Send + Sync>,
}
impl Output {
    async fn event(&self, event: Event) {
        self.publish(Message::Event(Box::new(event))).await;
    }
    async fn publish(&self, message: Message) {
        if self.tx.send(message).await.is_ok() {
            (self.wake)()
        }
    }
}

/// A connection accepts commands only after SSH verifies the checkout. No outbox
/// survives a tunnel loss. An uncertain mutation is reconciled from native history, never retried.
pub struct Client {
    runner: bool,
    host: Host,
    root: String,
    /// Only the connection whose Connected notice the desktop has observed can accept commands.
    link: Option<Link>,
    terminal: Option<crate::remote::native::terminal::Launch>,
    rx: mpsc::Receiver<Message>,
    retry: mpsc::Sender<()>,
    stop: watch::Sender<bool>,
    wake: Arc<dyn Fn() + Send + Sync>,
    ssh: Option<std::thread::JoinHandle<()>>,
}

impl Client {
    /// Worktree lanes never replace the saved VM root. Verify the original
    /// checkout and its link to this worktree on every SSH connection.
    pub fn start_boat(
        target: NativeTarget,
        binding: &super::Binding,
        parent_store: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let Some(root) = super::worktree_root(&binding.project) else {
            return Self::start(
                target,
                super::runner_project(&binding.project),
                parent_store,
                wake,
            );
        };
        if target.machine.host != Host::Boat {
            return Err("Expected a Boat worktree.".into());
        }
        target.root()?;
        Self::with_tunnel(root.clone(), true, wake, async move || {
            let mut tunnel = ssh::open(&target, &parent_store).await?;
            tunnel.bind_worktree(&root).await?;
            Ok(tunnel)
        })
    }

    pub fn start(
        target: NativeTarget,
        runner: bool,
        parent_store: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        if target.machine.host != Host::Boat {
            return Err("Use the personal SSH connection for this machine.".into());
        }
        let root = target.root()?;
        Self::with_tunnel(root, runner, wake, async move || {
            ssh::open(&target, &parent_store).await
        })
    }

    /// Attach to a personal machine through the user's own OpenSSH config,
    /// agent and known_hosts. Boat credentials and runner setup are never used.
    pub fn start_ssh(
        target: NativeTarget,
        runner: bool,
        parent_store: PathBuf,
        machine: SshMachine,
        source: Option<ssh::SshCheckoutSource>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        if target.machine.host != Host::Ssh {
            return Err("Use Boat to connect to this machine.".into());
        }
        let root = target.root()?;
        machine.validate()?;
        let mut client = Self::with_tunnel(root, runner, wake, async move || {
            ssh::personal(&target, &machine, &parent_store, source.as_ref()).await
        })?;
        client.host = Host::Ssh;
        Ok(client)
    }

    pub(super) fn with_tunnel(
        root: String,
        runner: bool,
        wake: impl Fn() + Send + Sync + 'static,
        mut open: impl AsyncFnMut() -> Result<ssh::Tunnel, String> + Send + 'static,
    ) -> Result<Self, String> {
        let mut client = Self::with_connection(root, wake, async move |attempt, out| {
            let mut tunnel = match open().await {
                Ok(tunnel) => tunnel,
                Err(e) => return e,
            };
            Arc::get_mut(&mut tunnel.access)
                .expect("new VM attachment")
                .runner = runner;
            tokio::select! {
                _=tunnel.child.wait()=>"SSH disconnected. Reconnect to verify the machine’s address and host key.".to_owned(),
                e=session(tunnel.access.clone(),attempt,out)=>e,
            }
        })?;
        client.runner = runner;
        Ok(client)
    }

    fn with_connection(
        root: String,
        wake: impl Fn() + Send + Sync + 'static,
        connect: impl AsyncFnMut(&mut Attempt, &Output) -> String + Send + 'static,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel(512);
        let (retry, again) = mpsc::channel(1);
        let (stop, mut closing) = watch::channel(false);
        let wake = Arc::new(wake);
        let out = Output {
            tx,
            wake: wake.clone(),
        };
        let ssh = std::thread::Builder::new()
            .name("native-workspace-ssh".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match rt {
                    Ok(rt) => rt.block_on(async {
                        tokio::select! {
                            _ = closing.changed()=>{},
                            _ = supervise(connect,again,&out)=>{},
                        }
                    }),
                    Err(e) => {
                        let _ = out.tx.blocking_send(Message::Disconnected(e.to_string()));
                        (out.wake)();
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            runner: false,
            host: Host::Boat,
            root,
            link: None,
            terminal: None,
            rx,
            retry,
            stop,
            wake,
            ssh: Some(ssh),
        })
    }

    /// Return the PTY launch spec for the live, verified checkout. The spec reuses
    /// this connection's SSH master; close the terminal when the tab closes.
    pub fn terminal(&self) -> Result<crate::remote::native::terminal::Launch, String> {
        if self.link.is_none() {
            return Err("SSH is disconnected. Reconnect before opening a terminal.".into());
        }
        self.terminal
            .clone()
            .ok_or_else(|| "The SSH terminal is unavailable. Reconnect and try again.".into())
    }

    pub fn submit(&self, id: u64, command: Command) -> Result<(), String> {
        if !commands::admitted(&command, &self.root, self.runner, self.host) {
            return Err("This action is not available on this remote checkout.".into());
        }
        let offline = "SSH is disconnected. Reconnect before trying again.";
        let writer = self.link.as_ref().ok_or(offline)?;
        writer
            .try_send((id, command))
            .map_err(|_| "The SSH connection is busy or closed. Try again.".into())
    }
    pub fn reconnect(&self) {
        let _ = self.retry.try_send(());
    }
    pub fn drain(&mut self) -> Vec<Notice> {
        let notices: Vec<_> = std::iter::from_fn(|| self.rx.try_recv().ok())
            .take(256)
            .map(|m| match m {
                Message::Connected(link, terminal) => {
                    self.link = Some(link);
                    self.terminal = terminal;
                    Notice::Status(Status::Connected)
                }
                Message::Connecting => {
                    self.link = None;
                    self.terminal = None;
                    Notice::Status(Status::Connecting)
                }
                Message::Disconnected(error) => {
                    self.link = None;
                    self.terminal = None;
                    Notice::Status(Status::Disconnected(error))
                }
                Message::Event(event) => Notice::Event(event),
            })
            .collect();
        if notices.len() == 256 {
            (self.wake)();
        }
        notices
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.rx.close();
        self.stop.send_replace(true);
        if let Some(ssh) = self.ssh.take() {
            let _ = ssh.join();
        }
    }
}

async fn supervise(
    mut connect: impl AsyncFnMut(&mut Attempt, &Output) -> String,
    mut again: mpsc::Receiver<()>,
    out: &Output,
) {
    loop {
        out.publish(Message::Connecting).await;
        let mut attempt = Attempt::Connecting;
        let problem = connect(&mut attempt, out).await;
        let retired = attempt.retire();
        out.publish(Message::Disconnected(problem)).await;
        if let Some(pending) = retired {
            for id in pending {
                let error = "SSH connection lost. Delivery is unconfirmed; check the session history before retrying.";
                out.event(Event::Completed(id, Err(error.into()))).await;
            }
            // Try a fresh, independently authenticated connection once; a stopped VM or revoked
            // credential then waits for the user's Reconnect action rather than polling Boat.
            tokio::select! { _=tokio::time::sleep(Duration::from_secs(1))=>{}, _=again.recv()=>{} }
        } else if again.recv().await.is_none() {
            return;
        }
    }
}

// Runtime shutdown joins blocking provider workers; a dropped SSH attempt must
// release its master immediately, including while a read is still in progress.
struct Workers(Option<Runtime>, Arc<super::Access>);
impl Drop for Workers {
    fn drop(&mut self) {
        self.1.close();
        if let Some(runtime) = self.0.take() {
            std::thread::spawn(move || drop(runtime));
        }
    }
}
async fn deliver(pending: &mut BTreeSet<u64>, out: &Output, event: Event) {
    let completion = if let Event::Completed(id, _) = &event {
        if !pending.contains(id) {
            return;
        }
        Some(*id)
    } else {
        None
    };
    out.event(event).await;
    if let Some(id) = completion {
        pending.remove(&id);
    }
}
async fn session(access: Arc<super::Access>, attempt: &mut Attempt, out: &Output) -> String {
    let wake = Arc::new(Notify::new());
    let notify = wake.clone();
    let providers = ProviderRuntime::forwarded(access.clone());
    let mut workers = Workers(
        Some(Runtime::with_providers(providers.clone(), move || {
            notify.notify_one()
        })),
        access.clone(),
    );
    let rt = workers.0.as_mut().unwrap();
    let mut brokers = BrokerSync::Pending;
    let terminal = access.terminal_launch().ok();
    let (active, writer) = attempt.activate();
    out.publish(Message::Connected(writer, terminal)).await;
    loop {
        tokio::select! {
            _ = wake.notified() => for event in rt.drain() {
                // An empty, newly constructed broker isn't a snapshot of the VM.
                // Keep visible questions and answer drafts until the provider has resubscribed.
                if matches!(brokers, BrokerSync::Pending)
                    && (access.codex_used.load(std::sync::atomic::Ordering::Acquire) || access.opencode_used.load(std::sync::atomic::Ordering::Acquire))
                {
                    brokers = BrokerSync::Attached;
                    deliver(&mut active.pending, out, Event::Approvals(providers.approvals.pending())).await;
                    deliver(&mut active.pending, out, Event::Questions(providers.questions.pending())).await;
                }
                let event = match event {
                    Event::OpenCode(ref e) if access.runner && e.event_type=="server.disconnected" => {
                        return "The OpenCode runner disconnected.".into()
                    }
                    Event::Codex(ref e) if e.method == "codex/processExited" => {
                        return "VM Codex WebSocket disconnected.".into()
                    }
                    Event::Approvals(_) | Event::Questions(_) if matches!(brokers, BrokerSync::Pending) => continue,
                    Event::Approvals(_) => Event::Approvals(providers.approvals.pending()),
                    Event::Questions(_) => Event::Questions(providers.questions.pending()),
                    e => e,
                };
                deliver(&mut active.pending, out, event).await;
            },
            req = active.requests.recv() => match req {
                Some((id, cmd)) => {
                    if active.pending.len() >= 512 || !active.pending.insert(id) {
                        out.event(Event::Completed(
                            id,
                            Err("Too many pending native workspace requests.".into()),
                        ))
                        .await;
                    } else if let Err(e) = rt.submit(id, cmd) {
                        deliver(&mut active.pending, out, Event::Completed(id, Err(e))).await;
                    }
                }
                None => return "VM workspace closed.".into(),
            }
        }
    }
}

#[cfg(test)]
mod tests;
